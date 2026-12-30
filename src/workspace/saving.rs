//! Capture an immutable save request on the UI thread. Commit only the
//! revision actually written, even when the user keeps typing meanwhile.

use super::{AfterSave, FileInfo, Workspace, format_label, markdown, text};
use crate::versions::{self, Written};
use gpui_kit::*;
use kernova_document::{Document, Revision};
use kernova_format::{FileStamp, Format, FormatError, Saved};
use kernova_markdown::writing::Source;
use neo_ui::Toast;
use std::path::Path;

pub(super) enum Snapshot {
    Markdown(markdown::Snapshot),
    Text(text::Snapshot),
    Document(Box<Document>, Revision),
    ConvertedCopy(Box<Document>),
}

enum SavedRevision {
    Markdown(Source),
    Text(text::Baseline),
    Document(Revision),
    ConvertedCopy,
}

impl Snapshot {
    fn write(
        self,
        path: &Path,
        format: Format,
        known: Option<&FileStamp>,
    ) -> Result<(Saved, SavedRevision), FormatError> {
        match self {
            Self::Text(source) => {
                let (saved, base) = source.write(path, known)?;
                Ok((saved, SavedRevision::Text(base)))
            }
            Self::Markdown(source) => {
                let text = source.encode();
                let saved =
                    kernova_format::save_source_bytes_checked(path, text.as_bytes(), known)?;
                Ok((saved, SavedRevision::Markdown(Source::new(&text))))
            }
            Self::Document(doc, revision) => Ok((
                kernova_format::save_checked(path, format, &doc, known)?,
                SavedRevision::Document(revision),
            )),
            Self::ConvertedCopy(doc) => Ok((
                kernova_format::save_checked(path, format, &doc, known)?,
                SavedRevision::ConvertedCopy,
            )),
        }
    }
}

impl Workspace {
    /// A regular save and a recovery copy use the same authoritative buffer.
    pub(super) fn save_snapshot(&self, cx: &App) -> Snapshot {
        if let Some(md) = &self.markdown {
            if let Some(t) = &self.text {
                return Snapshot::Text(t.snapshot(md, cx));
            }
            return Snapshot::Markdown(md.snapshot(cx));
        }
        let editor = self.editor.read(cx);
        Snapshot::Document(Box::new(editor.document().clone()), editor.revision())
    }

    /// Saves without asking unless the file has changed since `known`.
    pub(super) fn write_now(
        &mut self,
        mut file: FileInfo,
        known: Option<FileStamp>,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        file.dropped.clear();
        if self.text.as_ref().is_some_and(|t| t.readonly()) {
            self.notify(Toast::warning("只读预览不能写入，请先确认编码"), window, cx);
            return;
        }
        let snapshot =
            if self.text.is_none() && self.markdown.is_some() && file.format != Format::Markdown {
                self.project_markdown(cx);
                Snapshot::ConvertedCopy(Box::new(self.editor.read(cx).document().clone()))
            } else {
                self.save_snapshot(cx)
            };
        self.busy = true;
        cx.notify();
        let path = file.path.clone();
        let task = cx.background_spawn(async move {
            versions::save(&path, known.as_ref(), || {
                snapshot.write(&path, file.format, known.as_ref())
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(None) => this.ask_about_other_changes(file, next, window, cx),
                    Ok(Some(written)) => this.finish_write(file, written, next, window, cx),
                    Err(error) => {
                        this.notify(
                            Toast::error(error.to_string()).title("保存失败"),
                            window,
                            cx,
                        );
                        this.unsaved_edits = true;
                        this.autosave(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_write(
        &mut self,
        mut file: FileInfo,
        written: Written<(Saved, SavedRevision)>,
        next: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = written.warning {
            self.notify(Toast::warning(message), window, cx);
        }
        self.remember_recent(&file.path, cx);
        let (saved, revision) = written.value;
        let format = file.format;
        file.stamp = written.stamp;
        let lossy = match revision {
            SavedRevision::ConvertedCopy => {
                // The source path, saved contents and dirty flag still
                // describe the Markdown buffer, never its projection.
                let message = format!("已导出 {} 副本，Markdown 源文件仍在编辑。", format.name());
                self.notify(Toast::info(message), window, cx);
                return;
            }
            SavedRevision::Text(base) => {
                self.file = Some(file.clone());
                self.text_saved(base, cx);
                false
            }
            SavedRevision::Markdown(source) => {
                let moved = self
                    .file
                    .as_ref()
                    .is_none_or(|old| old.path.parent() != file.path.parent());
                self.file = Some(file.clone());
                if let Some(md) = &mut self.markdown {
                    md.mark_saved(source, cx);
                    self.unsaved_edits = true;
                    if moved {
                        self.markdown_moved(cx);
                    }
                }
                false
            }
            SavedRevision::Document(revision) => {
                self.file = Some(file.clone());
                self.editor
                    .update(cx, |editor, cx| editor.mark_saved(revision, cx));
                !format.is_lossless()
            }
        };
        self.update_title(window, cx);
        // Changed meanwhile, as by the assistant: that is to
        // be saved too before the document goes.
        if next.is_some() && self.modified(cx) {
            let known = file.stamp.clone();
            return self.write_now(file, known, next, window, cx);
        }
        if lossy {
            let message = format!(
                "已保存为“{}”格式。该格式无法保留 Kernova 文档的全部格式，如需完整保留，请另存为 .knd 文件。",
                format_label(format)
            );
            self.notify(Toast::info(message), window, cx);
        }
        if saved.signature_removed {
            self.notify(
                Toast::info(
                    "这个文件有过数字签名。签名是给改动以前的内容签的，改了就不再有效，已经去掉。",
                ),
                window,
                cx,
            );
        }
        // The document stays open for them to decide.
        if let Some(message) = saved.look_message("knd") {
            self.notify(Toast::warning(message), window, cx);
        } else if let Some(next) = next {
            self.carry_on(next, window, cx);
        }
    }
}
