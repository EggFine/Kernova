//! Exporting the document as PDF, and printing it by way of a PDF opened in
//! the system's PDF viewer.

use super::{ExportPdf, Print, Workspace, default_directory};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use std::path::{Path, PathBuf};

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
                this.write_pdf(path, false, window, cx)
            });
        })
        .detach();
    }

    /// Prints by writing a PDF to the temporary directory and opening it in
    /// the system's PDF viewer, whose print dialog chooses the printer.
    pub(super) fn print(&mut self, _: &Print, window: &mut Window, cx: &mut Context<Self>) {
        let path = std::env::temp_dir()
            .join("Kernova")
            .join(format!("{}（打印）.pdf", self.pdf_stem()));
        self.write_pdf(path, true, window, cx);
    }

    /// Lays the document out as PDF here, writes it in the background, and
    /// says how it went; `open` opens it once written.
    fn write_pdf(
        &mut self,
        path: PathBuf,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bytes = self
            .editor
            .update(cx, |editor, _| editor.export_pdf(window));
        let bytes = match bytes {
            Ok(pdf) => pdf.bytes,
            Err(error) => {
                self.notify(Notification::error(error.to_string()), window, cx);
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
                let notification = match result {
                    Ok(()) if open => {
                        cx.open_with_system(&path);
                        Notification::info("已在 PDF 阅读器中打开，请在那里选择打印机并打印。")
                    }
                    Ok(()) => Notification::success(format!("已导出“{name}”。")),
                    Err(error) => Notification::error(format!("无法写入“{name}”：{error}")),
                };
                this.notify(notification, window, cx);
            });
        })
        .detach();
    }
}
