//! When the Excel file made of a workbook is not what it should be, the one
//! there is stays, and what was done here must not hang by the window
//! alone: a copy is kept as for a crash, and the way on is offered.

use super::{Answer, Asked, SheetFile, WorkbookWindow};
use gpui_kit::*;
use kernova_format::{FormatError, XlsxError, XlsxFault};
use neo_ui::Toast;

impl WorkbookWindow {
    /// Says that the workbook could not be saved, and why.
    pub(super) fn could_not_save(
        &mut self,
        error: FormatError,
        file: &SheetFile,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fault = match error {
            FormatError::Xlsx(XlsxError::Check(fault)) => fault,
            error => {
                let toast = Toast::error(error.to_string()).title("保存失败");
                return self.notify(toast, window, cx);
            }
        };
        log::error!(
            "the file made for a workbook is not right: {}",
            fault.detail
        );
        let name = file.path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let kept = self.keep_copy(cx);
        cx.spawn_in(window, async move |this, cx| {
            let kept = kept.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.say_what_is_wrong(&name, &fault, kept, then_close, window, cx)
            });
        })
        .detach();
    }

    fn say_what_is_wrong(
        &mut self,
        name: &str,
        fault: &XlsxFault,
        kept: bool,
        then_close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sheets = self.sheet_grid(cx).workbook.sheets();
        let sheet = fault.sheet.as_ref().and_then(|name| {
            let sheet = sheets.iter().find(|sheet| sheet.name() == name)?;
            Some(sheet.id())
        });
        let place = sheet.zip(fault.cell);
        let wrong = match (&fault.sheet, fault.cell) {
            (Some(sheet), Some(cell)) => {
                format!("写成 Excel 文件以后，工作表“{sheet}”的 {cell} 和这里的不一样。")
            }
            (Some(sheet), None) => {
                format!("写成 Excel 文件以后，工作表“{sheet}”和这里的不一样。")
            }
            _ => "写出来的 Excel 文件不完整，Excel 可能打不开。".to_owned(),
        };
        let safe = if kept {
            "改动都还在这个窗口里，也留了一份恢复文件：Kernova 意外关掉的话，下次打开能找回来。"
        } else {
            "改动都还在这个窗口里。先别关窗口。"
        };
        let on = match place {
            Some(_) => {
                "可以先存成 Kernova 表格（.kns），内容一样不少；也可以去改掉这一格，再存一次。"
            }
            None => "可以先存成 Kernova 表格（.kns），内容一样不少。",
        };
        const SAVE: (&str, Answer) = ("存成 .kns…", Answer::Primary);
        const LEAVE: (&str, Answer) = ("取消", Answer::Normal);
        let answers: &'static [(&str, Answer)] = match place {
            Some(_) => &[SAVE, ("去看这一格", Answer::Normal), LEAVE],
            None => &[SAVE, LEAVE],
        };
        let native = std::path::Path::new(name).with_extension("kns");
        let native = native.to_string_lossy().into_owned();
        self.ask(
            Asked {
                title: format!("“{name}”没有存上，原来的文件没有动"),
                detail: vec![wrong, safe.to_owned(), on.to_owned()],
                escape: answers.len() - 1,
                answers,
            },
            window,
            cx,
            move |this, answer, window, cx| match (answer, place) {
                (0, _) => this.choose_save_path_as(&native, then_close, window, cx),
                (1, Some((sheet, at))) => this.go_to_cell(sheet, at, window, cx),
                _ => {}
            },
        );
    }
}
