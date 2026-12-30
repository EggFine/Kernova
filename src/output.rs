//! Output names are shared by all three file windows.
use gpui_kit::{App, AppContext as _, Context, Window};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// The system dialog can confirm only the name it returned. Never strip
/// a suffix such as ".v2" or overwrite a different file without asking.
pub fn destination<T: 'static>(
    this: &mut T,
    mut path: PathBuf,
    suffix: Option<&str>,
    window: &mut Window,
    cx: &mut Context<T>,
    write: impl Fn(&mut T, PathBuf, &mut Window, &mut Context<T>) + 'static,
) {
    if let Some(ext) = suffix {
        path.add_extension(ext);
        if path.try_exists().unwrap_or(true) || path.is_symlink() {
            let editor = cx.weak_entity();
            neo_ui::Question::new("是否覆盖已有文件？")
                .detail(format!(
                    "补全扩展名后的文件已存在。覆盖将替换其中的内容。\n{}",
                    path.display()
                ))
                .primary("取消")
                .danger("覆盖")
                .escape(0)
                .ask(window, cx, move |i, w, cx| {
                    if i == 1 {
                        let _ = editor.update(cx, |s, cx| write(s, path.clone(), w, cx));
                    }
                });
            return;
        }
    }
    write(this, path, window, cx)
}

pub fn import_warning(path: &Path, dropped: &[String]) -> neo_ui::Question {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut question = neo_ui::Question::new(format!("覆盖“{name}”会丢失其中未能导入的内容"))
        .detail("打开这个文件时，以下内容没有导入 Kernova：");
    for item in dropped {
        question = question.detail(item.clone());
    }
    question
        .detail("保存到原文件后，这些内容将永久丢失。建议另存为新文件，保留原文件。")
        .primary("另存为…")
        .danger("仍然覆盖")
}

pub fn conflict(path: &Path, recovered: bool) -> neo_ui::Question {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if matches!(path.try_exists(), Ok(false)) {
        neo_ui::Question::new(format!("找不到原文件“{name}”"))
            .detail("原文件可能已移走或删除。可以另存为新文件，也可以在原位置重新创建。")
            .primary("另存为…")
            .danger("重新创建")
    } else if recovered {
        neo_ui::Question::new(format!("要用恢复稿覆盖“{name}”吗？"))
            .detail("无法核对恢复稿与原文件的版本。建议另存为新文件，保留两份内容。")
            .primary("另存为…")
            .danger("仍然覆盖")
    } else {
        neo_ui::Question::new(format!("“{name}”在别处改过了"))
            .detail("在这里打开以后，别的程序又改了这个文件。现在保存会盖掉那边的改动。")
            .primary("另存为…")
            .danger("仍然覆盖")
    }
}

/// Only continue this particular save. Cancelling a later warning or failing
/// to write must leave the current file's import warnings intact.
pub fn ask_replace<T: 'static>(
    question: neo_ui::Question,
    window: &mut Window,
    cx: &mut Context<T>,
    answered: impl Fn(&mut T, bool, &mut Window, &mut Context<T>) + 'static,
) {
    let editor = cx.weak_entity();
    question
        .answer("取消")
        .escape(2)
        .w(gpui_kit::px(440.))
        .ask(window, cx, move |i, w, cx| {
            if i < 2 {
                let _ = editor.update(cx, |s, cx| answered(s, i == 1, w, cx));
            }
        });
}

pub fn recovered_name(path: &Path) -> String {
    let mut copy = PathBuf::from(path.file_stem().unwrap_or_default());
    copy.as_mut_os_string().push("（已恢复）");
    if let Some(ext) = path.extension() {
        copy.add_extension(ext);
    }
    copy.to_string_lossy().into_owned()
}

pub fn pdf_suffix(path: &Path) -> Option<&'static str> {
    (!path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
    .then_some("pdf")
}

pub fn validate_pdf(input: &Path, output: &Path) -> Result<(), &'static str> {
    if pdf_suffix(output).is_some() {
        return Err("输出文件请使用 .pdf 扩展名。");
    }
    if input == output || same_file::is_same_file(input, output).unwrap_or(false) {
        return Err("输出文件不能与输入文件相同。请另选一个 PDF 文件名。");
    }
    Ok(())
}

pub fn literal_document(text: &str) -> kernova_document::Document {
    use kernova_document::{Document, Paragraph, Run, RunProps};
    let mut doc = Document::builder();
    // A fixed advance keeps indentation and alignment when a reader
    // extracts plain text from the PDF.
    let style = RunProps {
        font_family: Some("Consolas".into()),
        ..Default::default()
    };
    for line in text.split('\n') {
        doc.push(Paragraph::new().with_run(Run::styled(line, style.clone())));
    }
    doc.build()
}

fn print_in(root: &Path, stem: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(root)?;
    let job = tempfile::Builder::new().prefix("job-").tempdir_in(root)?;
    // Keep each reader's copy available after Kernova exits.
    let mut name = PathBuf::from(stem);
    name.as_mut_os_string().push("（打印）.pdf");
    Ok(job.keep().join(name))
}

pub fn print_path(stem: &str) -> io::Result<PathBuf> {
    print_in(&std::env::temp_dir().join("Kernova").join("print"), stem)
}

pub fn cleanup_prints(cx: &App) {
    cx.background_spawn(async {
        let root = std::env::temp_dir().join("Kernova").join("print");
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with("job-")
                || !entry.file_type().is_ok_and(|ty| ty.is_dir())
            {
                continue;
            }
            if entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|d| d > Duration::from_secs(7 * 86400))
            {
                if let Ok(files) = fs::read_dir(entry.path()) {
                    for file in files.flatten() {
                        if file.file_name().to_string_lossy().ends_with("（打印）.pdf")
                            && file.file_type().is_ok_and(|ty| ty.is_file())
                        {
                            let _ = fs::remove_file(file.path());
                        }
                    }
                }
                let _ = fs::remove_dir(entry.path());
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    #[test]
    fn same_title_has_independent_print_jobs() {
        let temp = tempfile::tempdir().unwrap();
        let first = super::print_in(temp.path(), "预算").unwrap();
        std::fs::write(&first, "first").unwrap();
        let second = super::print_in(temp.path(), "预算").unwrap();
        std::fs::write(&second, "second").unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"first");
        assert_ne!(first, second);
    }
    #[test]
    fn input_aliases_are_never_pdf_destinations() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("a.pdf");
        std::fs::write(&p, "draft").unwrap();
        let alias = temp.path().join("copy.pdf");
        std::fs::hard_link(&p, &alias).unwrap();
        assert!(super::validate_pdf(&p, &p).is_err());
        assert!(super::validate_pdf(&p, &alias).is_err());
        assert!(super::validate_pdf(&p, &p.with_extension("xlsx")).is_err());
        assert!(super::validate_pdf(&p, &temp.path().join("new.PDF")).is_ok());
    }
}
