//! Exporting the document as PDF, and printing it by way of a PDF opened in
//! the system's PDF viewer: with the comments and tracked changes that show
//! here, or as the backstage's pages for it are told.

use super::revisions::describe;
use super::{ExportPdf, Workspace, default_directory};
use gpui_kit::*;
use kernova_editor::Editor;
use kernova_editor::layout::Markup;
use kernova_editor::pdf::{PdfError, PdfFile, PdfOptions, PrintedComments};
use kernova_mcp::tools::PdfMarks;
use neo_ui::Toast;
use std::path::{Path, PathBuf};

/// How the tracked changes show in a PDF, if they show as `shown` in the
/// window.
pub(super) fn printed_markup(marks: PdfMarks, shown: Markup) -> Markup {
    match marks.changes {
        None => shown,
        Some(true) if shown.shows_bars() => shown,
        Some(true) => Markup::All,
        Some(false) => Markup::None,
    }
}

/// The document as PDF, with its comments and changes or without them.
pub(super) fn document_pdf(
    editor: &mut Editor,
    marks: PdfMarks,
    window: &mut Window,
) -> Result<PdfFile, PdfError> {
    let comments = marks.comments.unwrap_or(editor.shows_comments());
    let mut look = editor.tracked_look().clone();
    look.markup = printed_markup(marks, look.markup);
    let options = PdfOptions {
        comments: comments.then_some(PrintedComments {
            say_when: crate::author::written_on_paper,
        }),
        look: Some(look),
        say_change: editor.shows_formatting_changes().then_some(describe),
    };
    editor.export_pdf(options, window)
}

impl Workspace {
    /// The document's file name without its extension, for the PDF's.
    pub(super) fn pdf_stem(&self) -> String {
        self.file
            .as_ref()
            .and_then(|file| file.path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名文档".to_owned())
    }

    pub(super) fn export_pdf(
        &mut self,
        _: &ExportPdf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_pdf_with(PdfMarks::default(), window, cx);
    }

    /// Asks where to, and writes the PDF there, with the comments and
    /// changes or without; see [`document_pdf`].
    pub(super) fn export_pdf_with(
        &mut self,
        marks: PdfMarks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self
            .file
            .as_ref()
            .and_then(|file| file.path.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(default_directory);
        let name = format!("{}.pdf", self.pdf_stem());
        let path = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let suffix = crate::output::pdf_suffix(&path);
            let _ = this.update_in(cx, |this, window, cx| {
                crate::output::destination(
                    this,
                    path,
                    suffix,
                    window,
                    cx,
                    move |this, path, window, cx| this.write_pdf(path, marks, false, window, cx),
                )
            });
        })
        .detach();
    }

    /// Prints by writing a PDF to the temporary directory and opening it in
    /// the system's PDF viewer, whose print dialog chooses the printer.
    pub(super) fn print(&mut self, marks: PdfMarks, window: &mut Window, cx: &mut Context<Self>) {
        let path = match crate::output::print_path(&self.pdf_stem()) {
            Ok(path) => path,
            Err(e) => {
                self.notify(Toast::error(format!("无法创建打印文件。{e}")), window, cx);
                return;
            }
        };
        self.write_pdf(path, marks, true, window, cx);
    }

    /// Lays the document out as PDF here, writes it in the background, and
    /// says how it went; `open` opens it once written.
    fn write_pdf(
        &mut self,
        path: PathBuf,
        marks: PdfMarks,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_markdown(cx);
        let bytes = self
            .editor
            .update(cx, |editor, _| document_pdf(editor, marks, window));
        let bytes = match bytes {
            Ok(pdf) => pdf.bytes,
            Err(error) => {
                self.notify(Toast::error(error.to_string()), window, cx);
                return;
            }
        };
        let task = cx.background_spawn({
            let path = path.clone();
            async move {
                if let Some(directory) = path.parent() {
                    std::fs::create_dir_all(directory)?;
                }
                kernova_format::save_pdf(&path, bytes)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let toast = match result {
                    Ok(()) if open => {
                        cx.open_with_system(&path);
                        Toast::info("已在 PDF 阅读器中打开，请在那里选择打印机并打印。")
                    }
                    Ok(()) => Toast::success(format!("已导出“{name}”。")),
                    Err(error) => Toast::error(format!("无法写入“{name}”：{error}")),
                };
                this.notify(toast, window, cx);
            });
        })
        .detach();
    }
}
