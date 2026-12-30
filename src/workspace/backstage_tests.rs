//! 文件's backstage, driven as a person drives it: opening and leaving it,
//! its pages, and the list of the documents used lately.

use super::ribbon::tests::{open, press, settle};
use crate::state::{AppState, StateStore};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext as _, MouseButton, TestAppContext, Window};
use std::path::{Path, PathBuf};

/// A store of its own in a temporary folder, as the user's would be, with
/// these documents listed, the first first.
fn store_with(tag: &str, recent: &[&Path], cx: &mut TestAppContext) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-backstage-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let file = dir.join("state.json");
    let mut store = StateStore::at(Some(file));
    store.update(|state| {
        for path in recent.iter().rev() {
            state.recent.add(path);
        }
    });
    cx.update(|cx| cx.set_global(store));
    dir
}

fn state(cx: &mut TestAppContext) -> AppState {
    cx.update(|cx| crate::state::current(cx))
}

fn names(state: &AppState) -> Vec<String> {
    state
        .recent
        .paths()
        .iter()
        .map(|path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

/// A button of the question the window asks.
fn answer(index: u64) -> gpui_kit::ElementId {
    gpui_kit::ElementId::NamedInteger("question-answer".into(), index)
}

fn click_label(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find_by_label(label).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

#[gpui_kit::test]
async fn the_file_tab_opens_the_backstage_and_escape_goes_back(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| window.click("ribbon-tab-file", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find("backstage").is_some(),
            "the backstage shows"
        );
        assert_eq!(window.find("backstage-open").selected(), Some(true));
        // It covers the ribbon, the document and the status bar.
        assert!(window.try_find("ribbon-group-clipboard").is_none());
        assert!(window.try_find("document-area").is_none());
        for item in [
            "backstage-new",
            "backstage-open",
            "backstage-save",
            "backstage-save-as",
            "backstage-print",
            "backstage-export",
            "backstage-close",
        ] {
            assert!(window.try_find(item).is_some(), "no {item}");
        }
    })
    .expect("window is open");
    press(window, "escape", cx);
    cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("backstage").is_none());
        assert!(window.try_find("document-area").is_some());
        let editor = workspace.read(cx).editor.clone();
        assert!(
            gpui_kit::Focusable::focus_handle(editor.read(cx), cx).is_focused(window),
            "the document has the focus back"
        );
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn ctrl_o_and_ctrl_p_open_their_pages_and_ctrl_f12_a_folder(cx: &mut TestAppContext) {
    let (window, _) = open(1100., cx).await;
    press(window, "ctrl-o", cx);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("backstage-open").selected(), Some(true));
        assert!(window.try_find("browse").is_some());
    })
    .expect("window is open");
    press(window, "ctrl-p", cx);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("backstage-print").selected(), Some(true));
        assert!(window.try_find("print-now").is_some());
    })
    .expect("window is open");
    // The back arrow goes back too.
    cx.update_window(window, |_, window, cx| window.click("backstage-back", cx))
        .expect("window is open");
    settle(window, cx);
    assert!(!cx.did_prompt_for_paths());
    press(window, "ctrl-f12", cx);
    assert!(
        cx.did_prompt_for_paths(),
        "Ctrl+F12 asks for a document at once"
    );
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("backstage").is_none());
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn the_pages_show_what_they_are_for(cx: &mut TestAppContext) {
    let (window, _) = open(1100., cx).await;
    press(window, "ctrl-o", cx);
    for (item, inside) in [
        ("backstage-new", "new-blank"),
        ("backstage-export", "export-pdf"),
        ("backstage-print", "print-now"),
        ("backstage-open", "browse"),
    ] {
        cx.update_window(window, |_, window, cx| window.click(item, cx))
            .expect("window is open");
        settle(window, cx);
        cx.update_window(window, |_, window, _| {
            assert_eq!(window.find(item).selected(), Some(true));
            assert!(window.try_find(inside).is_some(), "no {inside} on {item}");
        })
        .expect("window is open");
    }
    // 空白文档 goes back to a new document.
    cx.update_window(window, |_, window, cx| window.click("backstage-new", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("new-blank", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("backstage").is_none());
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn a_document_opened_is_listed_first_and_opens_again_from_the_list(cx: &mut TestAppContext) {
    let dir = store_with("open", &[], cx);
    let first = dir.join("第一份.knd");
    let second = dir.join("第二份.md");
    std::fs::write(&second, "# 第二份\n").expect("write");
    let doc = kernova_document::Document::new();
    kernova_format::save(&first, kernova_format::Format::Native, &doc).expect("save");
    let (window, workspace) = open(1100., cx).await;
    for path in [&first, &second] {
        let path = path.clone();
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |this, cx| this.open_path(path, window, cx))
        })
        .expect("window is open");
        settle(window, cx);
    }
    assert_eq!(names(&state(cx)), ["第二份.md", "第一份.knd"]);
    press(window, "ctrl-o", cx);
    cx.update_window(window, |_, window, _| {
        // Each with its folder and when it was changed.
        let row = window.find_by_label(&format!("第一份.knd，{}", dir.display()));
        assert!(row.bounds().size.width > gpui_kit::px(200.));
        assert!(window.try_find("recent-empty").is_none());
    })
    .expect("window is open");
    click_label(window, &format!("第一份.knd，{}", dir.display()), cx);
    cx.update(|cx| {
        let this = workspace.read(cx);
        assert_eq!(this.file_name().as_deref(), Some("第一份.knd"));
        assert!(this.backstage.is_none(), "back at the document");
    });
    assert_eq!(
        names(&state(cx)),
        ["第一份.knd", "第二份.md"],
        "first again"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_document_no_longer_there_says_so_and_can_leave_the_list(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("kernova-backstage-{}-gone", std::process::id()));
    let gone = dir.join("已删除.docx");
    let kept = dir.join("还在.md");
    let dir = store_with("gone", &[&gone, &kept], cx);
    std::fs::write(&kept, "还在\n").expect("write");
    let (window, _) = open(1100., cx).await;
    press(window, "ctrl-o", cx);
    let gone_label = format!("已删除.docx，{}，找不到文件", dir.display());
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find_by_label(&gone_label).is_some(),
            "it shows it cannot be found"
        );
    })
    .expect("window is open");
    // Clicking it says it is gone; 保留 keeps it listed.
    click_label(window, &gone_label, cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find(answer(0)).is_some(), "the question shows");
        assert_eq!(
            window.find_by_label("保留").bounds(),
            window.find(answer(1)).bounds()
        );
    })
    .expect("window is open");
    click_label(window, "保留", cx);
    assert_eq!(names(&state(cx)), ["已删除.docx", "还在.md"]);
    // Again, and this time out of the list.
    click_label(window, &gone_label, cx);
    cx.update_window(window, |_, window, cx| {
        // The question's 从列表中删除, not a row's.
        let at = window.find(answer(0)).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(names(&state(cx)), ["还在.md"]);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find_by_label(&gone_label).is_none());
        assert!(
            window.try_find("backstage").is_some(),
            "still in the backstage"
        );
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_rows_own_button_takes_it_out_of_the_list(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("kernova-backstage-{}-remove", std::process::id()));
    let one = dir.join("一.knd");
    let two = dir.join("二.knd");
    let dir = store_with("remove", &[&one, &two], cx);
    let (window, _) = open(1100., cx).await;
    press(window, "ctrl-o", cx);
    cx.update_window(window, |_, window, cx| {
        let first = window
            .find_all_by_label("从列表中删除")
            .into_iter()
            .next()
            .expect("a row's button");
        let at = first.bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(names(&state(cx)), ["二.knd"]);
    // With nothing left, the page says how to open one.
    cx.update_window(window, |_, window, cx| {
        let at = window
            .find_all_by_label("从列表中删除")
            .into_iter()
            .next()
            .expect("a row's button")
            .bounds()
            .center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("recent-empty").is_some());
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn closing_the_window_remembers_where_it_was(cx: &mut TestAppContext) {
    let dir = store_with("window", &[], cx);
    let (window, _) = open(1100., cx).await;
    assert_eq!(state(cx).window, None);
    cx.update_window(window, |_, window, cx| window.press("ctrl-w", cx))
        .expect("window is open");
    cx.run_until_parked();
    assert!(cx.update_window(window, |_, _, _| ()).is_err(), "it closed");
    let saved = state(cx).window.expect("the window is remembered");
    assert_eq!(saved.width, 1100.);
    assert_eq!(saved.height, 820.);
    // And the next start reads it from the file.
    let again = StateStore::at(Some(dir.join("state.json")));
    assert_eq!(again.state().window, Some(saved));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn preview_uses_print_pages_and_dark_paper_is_display_only(cx: &mut TestAppContext) {
    use crate::file_window::FileWindow;
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let revision = this.file_revision(cx);
            let dirty = this.editor.read(cx).is_modified();
            this.editor.update(cx, |editor, cx| editor.toggle_paper(cx));
            assert!(this.editor.read(cx).dark_paper());
            assert_eq!(this.file_revision(cx), revision);
            assert_eq!(this.editor.read(cx).is_modified(), dirty);
            let file = this.pdf(w, cx).unwrap();
            let blob = std::sync::Arc::new(file.bytes);
            let png = crate::preview::raster(blob.clone(), 0, 512).unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
            assert!((511..=513).contains(&h));
            assert!(crate::preview::raster(blob, file.pages, 512).is_err());
        });
    })
    .unwrap();
    settle(window, cx);
}

#[gpui_kit::test]
async fn two_windows_share_tabs_and_local_search_but_not_edits(cx: &mut TestAppContext) {
    use super::Workspace;
    use crate::file_window::FileWindow;
    let (window, first) = open(1080., cx).await;
    let (other, second) = cx
        .update(|cx| {
            gpui_kit::open_window(Default::default(), cx, |w, cx| {
                cx.new(|cx| Workspace::detached(w, cx))
            })
        })
        .await
        .unwrap();
    let rev = cx.update(|cx| {
        let mut b = kernova_document::Document::builder();
        b.push(kernova_document::Paragraph::with_text("项目里程碑"));
        let doc = b.build();
        second
            .read(cx)
            .editor
            .clone()
            .update(cx, |e, cx| e.set_document(doc, cx));
        let hits = crate::desk::search("里程碑", cx);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].1.contains("第 1 段") && hits[0].1.contains("项目里程碑"));
        (
            first.read(cx).file_revision(cx),
            second.read(cx).file_revision(cx),
        )
    });
    settle(other, cx);
    settle(window, cx);
    for term in ["里程碑", "未找到的名称"] {
        cx.update_window(window, |_, w, cx| w.click("find-in-files", cx))
            .unwrap();
        settle(window, cx);
        cx.update_window(window, |_, w, cx| w.input(term, cx))
            .unwrap();
        settle(window, cx);
        cx.update_window(window, |_, w, cx| w.click("entry-apply", cx))
            .unwrap();
        settle(window, cx);
        cx.update_window(window, |_, w, cx| {
            if term == "里程碑" {
                w.click(("open-hit", 0usize), cx);
            } else {
                assert!(w.try_find(("open-hit", 0usize)).is_none());
            }
        })
        .unwrap();
        settle(window, cx);
        settle(other, cx);
        cx.read(|cx| {
            assert_eq!(
                second.read(cx).editor.read(cx).selection().head.offset,
                "项目".len()
            )
        });
    }
    cx.update_window(window, |_, w, cx| {
        assert!(w.try_find("file-tabs").is_some());
        w.click(("split", 1usize), cx);
    })
    .unwrap();
    settle(window, cx);
    cx.update_window(window, |_, w, cx| {
        w.click("refresh-split", cx);
        w.click("close-split", cx);
    })
    .unwrap();
    settle(window, cx);
    cx.update(|cx| {
        assert_eq!(
            rev,
            (
                first.read(cx).file_revision(cx),
                second.read(cx).file_revision(cx)
            )
        );
    });
}

#[gpui_kit::test]
async fn typing_in_find_respects_a_closed_navigation_pane(cx: &mut TestAppContext) {
    let (win, view) = open(1080., cx).await;
    cx.update_window(win, |_, w, cx| w.input("one two three", cx))
        .unwrap();
    settle(win, cx);
    press(win, "ctrl-f", cx);
    let before = view.update(cx, |s, cx| {
        assert!(s.navigation.is_some());
        s.navigation = None;
        cx.notify();
        s.editor.read(cx).selection()
    });
    settle(win, cx);
    cx.update_window(win, |_, w, cx| w.input("one", cx))
        .unwrap();
    settle(win, cx);
    cx.read(|cx| {
        let s = view.read(cx);
        assert!(s.navigation.is_none());
        assert_eq!(s.editor.read(cx).selection().head, before.head);
        assert_eq!(s.editor.read(cx).search_results().len(), 1);
    });
}
