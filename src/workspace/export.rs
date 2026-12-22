//! Exporting the document as PDF, and printing it by way of a PDF opened in
//! the system's PDF viewer: with the comments beside its pages if they show
//! here, or as the backstage's pages for it are told.

use super::{ExportPdf, Workspace, default_directory};
use gpui_kit::*;
use kernova_editor::Editor;
use kernova_editor::pdf::{PdfError, PdfFile, PdfOptions};
use neo_ui::Toast;
use std::path::{Path, PathBuf};

/// The document as PDF, with its comments or without. `None` shows them if
/// they show in the window.
pub(super) fn document_pdf(
    editor: &mut Editor,
    comments: Option<bool>,
    window: &mut Window,
) -> Result<PdfFile, PdfError> {
    let comments = comments
        .unwrap_or(editor.shows_comments())
        .then(|| editor.printed_comments(crate::author::written_on_paper));
    editor.export_pdf(PdfOptions { comments }, window)
}

impl Workspace {
    /// The document's file name without its extension, for the PDF's.
    fn pdf_stem(&self) -> String {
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
        self.export_pdf_with(None, window, cx);
    }

    /// Asks where to, and writes the PDF there, with the comments or
    /// without; see [`document_pdf`].
    pub(super) fn export_pdf_with(
        &mut self,
        comments: Option<bool>,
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
            let Ok(Ok(Some(mut path))) = path.await else {
                return;
            };
            let is_pdf = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
            if !is_pdf {
                path.set_extension("pdf");
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.write_pdf(path, comments, false, window, cx)
            });
        })
        .detach();
    }

    /// Prints by writing a PDF to the temporary directory and opening it in
    /// the system's PDF viewer, whose print dialog chooses the printer.
    pub(super) fn print(
        &mut self,
        comments: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = std::env::temp_dir()
            .join("Kernova")
            .join(format!("{}（打印）.pdf", self.pdf_stem()));
        self.write_pdf(path, comments, true, window, cx);
    }

    /// Lays the document out as PDF here, writes it in the background, and
    /// says how it went; `open` opens it once written.
    fn write_pdf(
        &mut self,
        path: PathBuf,
        comments: Option<bool>,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bytes = self
            .editor
            .update(cx, |editor, _| document_pdf(editor, comments, window));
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
                std::fs::write(&path, bytes)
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
