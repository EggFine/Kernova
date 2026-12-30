//! What is asked before a document is saved, driven as a person drives it.

use super::Workspace;
use super::ribbon::tests::{open, press, settle};
use crate::state::StateStore;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kernova_document::Document;
use kernova_format::Format;
use std::path::{Path, PathBuf};

fn folder(tag: &str, cx: &mut TestAppContext) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-saving-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let store = StateStore::at(Some(dir.join("state.json")));
    cx.update(|cx| cx.set_global(store));
    dir
}

/// A Word file with macros.
fn write_with_macros(path: &Path) {
    kernova_format::save(path, Format::Docx, &Document::new()).expect("write it");
    let bytes = std::fs::read(path).expect("read it");
    let mut editor = kernova_ooxml::edit::Editor::open(&bytes).expect("open the package");
    let content_type = "application/vnd.ms-office.vbaProject";
    let part = editor
        .add("word/vbaProject.bin", content_type, b"macros".to_vec())
        .expect("add it");
    let kind = "http://schemas.microsoft.com/office/2006/relationships/vbaProject";
    editor
        .relate("word/document.xml", kind, &part, false)
        .expect("relate it");
    let edited = editor.finish().expect("write the package");
    std::fs::write(path, edited.bytes).expect("write the file");
}

fn load(
    window: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    path: &Path,
    cx: &mut TestAppContext,
) {
    let path = path.to_owned();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_path(path, window, cx));
    })
    .expect("window is open");
    settle(window, cx);
}

fn write_text(window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .expect("window is open");
    settle(window, cx);
}

/// Presses a button of the question the window asks.
fn answer(window: AnyWindowHandle, index: u64, cx: &mut TestAppContext) {
    let button = gpui_kit::ElementId::NamedInteger("question-answer".into(), index);
    cx.update_window(window, |_, window, cx| window.click(button, cx))
        .expect("window is open");
    settle(window, cx);
}

fn is_modified(workspace: &Entity<Workspace>, cx: &TestAppContext) -> bool {
    cx.read(|cx| workspace.read(cx).editor.read(cx).is_modified())
}

fn kept(path: &Path) -> Vec<String> {
    kernova_format::open(path).expect("read it").1.kept
}

#[gpui_kit::test]
async fn binary_word_saves_in_place_and_can_be_saved_as_docx(cx: &mut TestAppContext) {
    let dir = folder("doc", cx);
    let source = dir.join("会议纪要.DOC");
    let original = include_bytes!("../../crates/kernova-format/tests/fixtures/word97.doc");
    std::fs::write(&source, original).unwrap();
    let (window, workspace) = open(1100., cx).await;
    load(window, &workspace, &source, cx);
    assert_eq!(
        cx.read(|cx| workspace.read(cx).file_name()),
        Some("会议纪要.DOC".into())
    );
    write_text(window, "已修改", cx);
    press(window, "ctrl-s", cx);
    assert!(!cx.did_prompt_for_new_path());
    assert!(!is_modified(&workspace, cx));
    let saved = std::fs::read(&source).unwrap();
    assert_ne!(saved, original);
    assert_eq!(Format::sniff(&saved), Some(Format::Doc));
    let doc = kernova_format::open(&source).unwrap().1.document;
    assert!(doc.plain_text().contains("已修改"));
    assert!(doc.plain_text().contains("文末。"));
    assert_eq!(doc.tables().len(), 1);
    press(window, "f12", cx);
    assert!(cx.did_prompt_for_new_path());
    let copy = source.with_extension("docx");
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    settle(window, cx);
    assert!(!is_modified(&workspace, cx));
    assert_eq!(std::fs::read(&source).unwrap(), saved);
    let (format, opened) = kernova_format::open(&copy).unwrap();
    assert_eq!(format, Format::Docx);
    assert!(opened.document.plain_text().contains("已修改"));
    assert!(opened.document.plain_text().contains("文末。"));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn macros_go_only_when_the_user_says_so(cx: &mut TestAppContext) {
    let dir = folder("macros", cx);
    let source = dir.join("报告.docm");
    write_with_macros(&source);
    let (window, workspace) = open(1100., cx).await;
    load(window, &workspace, &source, cx);
    write_text(window, "改过", cx);
    // The file's own kind takes them.
    press(window, "ctrl-s", cx);
    assert!(!is_modified(&workspace, cx));
    assert_eq!(kept(&source), ["宏（不会运行）"]);
    // Another kind does not, and the question offers one that does.
    let plain = dir.join("报告.docx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(plain.clone()));
    settle(window, cx);
    assert!(!plain.exists(), "not before the answer");
    answer(window, 1, cx);
    assert!(plain.exists() && kept(&plain).is_empty());
    // Asked once for a file.
    write_text(window, "又改", cx);
    press(window, "ctrl-s", cx);
    assert!(!is_modified(&workspace, cx));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn changes_another_program_made_are_not_saved_over_unasked(cx: &mut TestAppContext) {
    let dir = folder("elsewhere", cx);
    let path = dir.join("报告.docx");
    kernova_format::save(&path, Format::Docx, &Document::new()).expect("write it");
    let (window, workspace) = open(1100., cx).await;
    load(window, &workspace, &path, cx);
    // Saving here is no change made elsewhere.
    for text in ["一", "二"] {
        write_text(window, text, cx);
        press(window, "ctrl-s", cx);
        assert!(!is_modified(&workspace, cx));
    }
    std::fs::write(&path, b"from elsewhere").expect("write over it");
    write_text(window, "三", cx);
    press(window, "ctrl-s", cx);
    assert!(is_modified(&workspace, cx), "not saved yet");
    assert_eq!(std::fs::read(&path).unwrap(), b"from elsewhere");
    answer(window, 1, cx);
    assert!(!is_modified(&workspace, cx));
    let (_, again) = kernova_format::open(&path).expect("a document again");
    assert_eq!(again.document.plain_text(), "一二三");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn recovered_copy_never_overwrites_a_changed_source(cx: &mut TestAppContext) {
    use crate::recovery::{CopyKind, abandoned_copy};
    let dir = folder("restore-external", cx);
    for kind in [CopyKind::Document, CopyKind::Markdown] {
        let path = dir.join(if kind == CopyKind::Markdown {
            "doc.md"
        } else {
            "doc.docx"
        });
        let orphan = abandoned_copy(&path, kind);
        if kind == CopyKind::Document {
            let mut b = Document::builder();
            b.push(kernova_document::Paragraph::with_text("external"));
            kernova_format::save(&path, Format::Docx, &b.build()).unwrap();
        } else {
            std::fs::write(&path, "# external\n").unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let (window, view) = open(1100., cx).await;
        cx.update_window(window, |_, w, cx| {
            view.update(cx, |s, cx| s.recover_one(orphan, w, cx))
        })
        .unwrap();
        settle(window, cx);
        press(window, "ctrl-s", cx);
        cx.simulate_new_path_selection(|_| None);
        settle(window, cx);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // Choosing the source path in Save As still requires consent.
        press(window, "ctrl-s", cx);
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        settle(window, cx);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        press(window, "escape", cx);
        assert!(cx.read(|cx| view.read(cx).modified(cx)));
        press(window, "ctrl-s", cx);
        let recovered = path.with_file_name(format!(
            "copy.{}",
            path.extension().unwrap().to_str().unwrap()
        ));
        cx.simulate_new_path_selection(|_| Some(recovered.clone()));
        settle(window, cx);
        assert!(recovered.is_file());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[gpui_kit::test]
async fn completed_output_names_require_overwrite_consent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (w, v) = open(1100., cx).await;
    write_text(w, "new document", cx);
    let dest = dir.path().join("budget.v2.knd");
    let noext = dir.path().join("budget.v2");
    std::fs::write(&dest, b"existing-data").unwrap();
    let existing = dir.path().join("budget.knd");
    std::fs::write(&existing, b"existing-data").unwrap();
    press(w, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(noext.clone()));
    settle(w, cx);
    assert_eq!(std::fs::read(&existing).unwrap(), b"existing-data");
    assert_eq!(std::fs::read(&dest).unwrap(), b"existing-data");
    assert!(!noext.exists());
    press(w, "escape", cx);
    let pdf = dir.path().join("other.pdf");
    std::fs::write(&pdf, b"existing-pdf").unwrap();
    cx.update_window(w, |_, win, cx| {
        v.update(cx, |s, cx| s.export_pdf_with(Default::default(), win, cx))
    })
    .unwrap();
    cx.simulate_new_path_selection(|_| Some(dir.path().join("other")));
    settle(w, cx);
    assert_eq!(std::fs::read(&pdf).unwrap(), b"existing-pdf");
    press(w, "escape", cx);
    assert_eq!(std::fs::read(&pdf).unwrap(), b"existing-pdf");
}

#[gpui_kit::test]
async fn private_markdown_exports_the_current_revision(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (w, v) = open(1100., cx).await;
    let src = dir.path().join("secret-notes.md");
    std::fs::write(&src, "# OLD_TITLE\n").unwrap();
    load(w, &v, &src, cx);
    cx.update_window(w, |_, win, cx| {
        v.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            let end = md.input.read(cx).text().len();
            md.input.update(cx, |e, cx| {
                e.replace_ranges([(0..end, "# NEW_TITLE\n".to_owned())], win, cx)
            });
        })
    })
    .unwrap();
    settle(w, cx);
    press(w, "f12", cx);
    let copy = dir.path().join("out.knd");
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    settle(w, cx);
    let saved = kernova_format::open(&copy).unwrap().1.document.plain_text();
    let (current, private) = cx.read(|cx| {
        let view = v.read(cx);
        (
            view.markdown
                .as_ref()
                .unwrap()
                .input
                .read(cx)
                .value()
                .to_string(),
            view.private_text(),
        )
    });
    assert!(private && current.contains("NEW_TITLE"));
    assert!(saved.contains("NEW_TITLE") && !saved.contains("OLD_TITLE"));
    press(w, "f12", cx);
    let docx = dir.path().join("current.docx");
    cx.simulate_new_path_selection(|_| Some(docx.clone()));
    settle(w, cx);
    let text = kernova_format::open(&docx).unwrap().1.document.plain_text();
    assert!(
        text.contains("NEW_TITLE") && !text.contains("OLD_TITLE"),
        "{text}"
    );
    let pdf = dir.path().join("result.pdf");
    cx.update_window(w, |_, win, cx| {
        v.update(cx, |s, cx| s.export_pdf_with(Default::default(), win, cx))
    })
    .unwrap();
    cx.simulate_new_path_selection(|_| Some(pdf.clone()));
    settle(w, cx);
    let text = kernova_format::import_pdf(&std::fs::read(&pdf).unwrap())
        .unwrap()
        .document
        .plain_text();
    assert!(
        text.contains("NEW_TITLE") && !text.contains("OLD_TITLE"),
        "{text}"
    );
}
