use super::Workspace;
use crate::{
    state::StateStore,
    workspace::ribbon::tests::{open, press, settle},
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, TestAppContext, px, size};
use std::fs;

const NOTE: &str = "\u{feff}---\r\ntitle: 原文\r\n---\r\n# 标题\r\n\r\n中文\r\n\r\n## 清单\r\n\r\n- [ ] 核对\r\n\r\n~~~rs\r\nlet ok = true;\r\n~~~\r\n\r\n<!-- 保留 -->";

async fn note(
    width: f32,
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<Workspace>) {
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(StateStore::at(Some(dir.path().join("state.json")))));
    let path = dir.path().join("原稿.MD");
    fs::write(&path, NOTE).unwrap();
    let (window, workspace) = open(width, cx).await;
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| this.open_path(path, w, cx))
    })
    .unwrap();
    settle(window, cx);
    (dir, window, workspace)
}

fn preview_id(wide: bool) -> ElementId {
    (ElementId::from("md-mode"), if wide { "2" } else { "1" }).into()
}

fn click(id: impl Into<ElementId>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, w, cx| w.click(id.into(), cx))
        .unwrap();
    settle(window, cx);
}

#[gpui_kit::test]
async fn markdown_source_undo_save_and_converted_copy(cx: &mut TestAppContext) {
    let (dir, w, workspace) = note(1120., cx).await;
    let path = dir.path().join("原稿.MD");
    press(w, "ctrl-s", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), NOTE);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    input.update(cx, |e, cx| {
        let start = e.value().find("中文").unwrap();
        e.set_selected_range(start..start + "中文".len(), cx);
    });
    settle(w, cx);
    click("md-bold", w, cx);
    assert!(cx.read(|cx| workspace.read(cx).modified(cx)));
    assert!(cx.read(|cx| input.read(cx).value().contains("**中文**")));
    press(w, "ctrl-z", cx);
    assert!(!cx.read(|cx| workspace.read(cx).modified(cx)));
    press(w, "ctrl-b", cx);
    assert!(cx.read(|cx| input.read(cx).value().contains("**")));
    let expected = cx.read(|cx| {
        workspace
            .read(cx)
            .markdown
            .as_ref()
            .unwrap()
            .snapshot(cx)
            .encode()
    });
    press(w, "ctrl-s", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(expected.starts_with("\u{feff}---\r\ntitle: 原文\r\n"));
    assert!(expected.ends_with("~~~\r\n\r\n<!-- 保留 -->"));
    assert!(!cx.read(|cx| workspace.read(cx).modified(cx)));
    press(w, "f12", cx);
    let copy = dir.path().join("导出的文档.docx");
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    settle(w, cx);
    assert!(
        kernova_format::open(&copy)
            .unwrap()
            .1
            .document
            .plain_text()
            .contains("清单")
    );
    assert_eq!(
        cx.read(|cx| workspace.read(cx).file_name()).as_deref(),
        Some("原稿.MD")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
}

#[gpui_kit::test]
async fn edits_during_a_markdown_write_and_conversion_stay_dirty(cx: &mut TestAppContext) {
    let (dir, w, workspace) = note(1120., cx).await;
    let path = dir.path().join("原稿.MD");
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.save(None, w, cx);
            assert!(this.busy);
            let md = this.markdown.as_ref().unwrap();
            let end = md.input.read(cx).text().len();
            md.input.update(cx, |e, cx| {
                e.replace_ranges([(end..end, "\n后写入".to_owned())], w, cx)
            });
        });
    })
    .unwrap();
    settle(w, cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), NOTE);
    assert!(cx.read(|cx| workspace.read(cx).modified(cx)));
    press(w, "f12", cx);
    let copy = dir.path().join("副本.knd");
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    settle(w, cx);
    assert!(
        kernova_format::open(&copy)
            .unwrap()
            .1
            .document
            .plain_text()
            .contains("后写入")
    );
    assert!(cx.read(|cx| workspace.read(cx).modified(cx)));
    assert_eq!(fs::read_to_string(&path).unwrap(), NOTE);
    press(w, "ctrl-s", cx);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{NOTE}\r\n后写入")
    );
    assert!(!cx.read(|cx| workspace.read(cx).modified(cx)));
}

#[gpui_kit::test]
async fn markdown_outline_split_preview_and_narrow_writing(cx: &mut TestAppContext) {
    let (_dir, window, workspace) = note(1330., cx).await;
    cx.update_window(window, |_, w, _| {
        assert!(w.try_find("ribbon-tab-home").is_none());
        assert!(w.find("markdown-source-pane").bounds().size.width > px(400.));
        assert!(w.find("markdown-preview-pane").bounds().size.width > px(400.));
        assert!(w.try_find("md-outline-pane").is_some());
    })
    .unwrap();
    click(("md-heading-row", 1usize), window, cx);
    cx.read(|cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        let editor = md.input.read(cx);
        assert_eq!(editor.cursor(), editor.value().find("## 清单").unwrap());
        assert!(
            md.preview
                .read(cx)
                .rendered_text()
                .source()
                .starts_with("# 标题")
        );
    });
    for width in [480., 640., 800., 970., 1360.] {
        cx.simulate_window_resize(window, size(px(width), px(570.)));
        settle(window, cx);
        cx.update_window(window, |_, w, _| {
            let right = w.find(preview_id(width >= 800.)).bounds().right();
            assert!(
                right <= px(width),
                "preview action overflows at {width}, right {right:?}"
            );
            assert!(w.try_find("markdown-source-pane").is_some());
            assert_eq!(w.try_find("markdown-preview-pane").is_some(), width >= 800.);
        })
        .unwrap();
    }
    click(preview_id(true), window, cx);
    cx.update_window(window, |_, w, _| {
        assert!(w.try_find("markdown-source-pane").is_none());
        assert!(w.try_find("markdown-preview-pane").is_some());
    })
    .unwrap();
    press(window, "ctrl-1", cx);
    cx.update_window(window, |_, w, _| {
        assert!(w.try_find("markdown-source-pane").is_some());
        assert!(w.try_find("markdown-preview-pane").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
async fn markdown_tasks_and_enter_change_the_source(cx: &mut TestAppContext) {
    let (dir, window, workspace) = note(1000., cx).await;
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            let start = md
                .preview
                .read(cx)
                .rendered_text()
                .source()
                .find("[ ]")
                .unwrap();
            let revision = md.indexed;
            this.toggle_task(revision, start..start + 3, true, w, cx);
        })
    })
    .unwrap();
    settle(window, cx);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    input.update(cx, |e, cx| {
        let at = e.value().find("- [x] 核对").unwrap() + "- [x] 核对".len();
        e.set_selected_range(at..at, cx);
    });
    settle(window, cx);
    press(window, "enter", cx);
    assert!(cx.read(|cx| input.read(cx).value().contains("核对\n- [ ] ")));
    press(window, "enter", cx);
    assert!(cx.read(|cx| !input.read(cx).value().contains("核对\n- [ ] ")));
    press(window, "ctrl-s", cx);
    let raw = fs::read_to_string(dir.path().join("原稿.MD")).unwrap();
    assert!(raw.contains("- [x] 核对\r\n\r\n"));
}

#[gpui_kit::test]
async fn preview_undo_and_search_are_routed_to_markdown(cx: &mut TestAppContext) {
    let (_dir, w, workspace) = note(1020., cx).await;
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let initial = cx.read(|cx| input.read(cx).value());
    click("md-bold", w, cx);
    click(preview_id(true), w, cx);
    assert!(cx.read(|cx| workspace.read(cx).modified(cx)));
    click("undo", w, cx);
    assert_eq!(cx.read(|cx| input.read(cx).value()), initial);
    click("redo", w, cx);
    assert_ne!(cx.read(|cx| input.read(cx).value()), initial);
    click(preview_id(true), w, cx);
    press(w, "ctrl-z", cx);
    assert_eq!(cx.read(|cx| input.read(cx).value()), initial);
    click(preview_id(true), w, cx);
    let before = cx.read(|cx| input.read(cx).search_activation_revision());
    press(w, "ctrl-h", cx);
    assert!(cx.read(|cx| input.read(cx).search_activation_revision()) > before);
    cx.update_window(w, |_, w, _| {
        assert!(w.try_find("markdown-source-pane").is_some())
    })
    .unwrap();
}

#[gpui_kit::test]
async fn markdown_navigation_keeps_the_original_note_open(cx: &mut TestAppContext) {
    let (dir, w, workspace) = note(1120., cx).await;
    fs::write(dir.path().join("第二 章.md"), "# 入口\n\n## 里面\n\n正文").unwrap();
    click("md-italic", w, cx);
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.markdown_link("第二%20章.md#里面", w, cx)
        })
    })
    .unwrap();
    settle(w, cx);
    let other = cx
        .windows()
        .into_iter()
        .find(|window| *window != w)
        .unwrap();
    settle(other, cx);
    let root = other
        .downcast::<gpui_kit::base::Root>()
        .unwrap()
        .root(cx)
        .unwrap();
    let target = cx
        .update(|cx| root.read(cx).view().clone())
        .downcast::<Workspace>()
        .unwrap();
    cx.read(|cx| {
        let orig = workspace.read(cx);
        assert!(orig.modified(cx));
        assert_eq!(orig.file_name().as_deref(), Some("原稿.MD"));
        let note = target.read(cx);
        assert_eq!(note.file_name().as_deref(), Some("第二 章.md"));
        let e = note.markdown.as_ref().unwrap().input.read(cx);
        assert_eq!(e.cursor(), e.value().find("## 里面").unwrap());
    });
}

#[gpui_kit::test]
async fn markdown_image_drop_and_stale_preview_are_safe(cx: &mut TestAppContext) {
    let (dir, w, workspace) = note(1060., cx).await;
    let image = dir.path().join("示例 (2)#.png");
    fs::write(&image, b"not a valid PNG").unwrap();
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| this.picture_links(&[image], w, cx))
    })
    .unwrap();
    settle(w, cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(180));
    settle(w, cx);
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            let raw = md.input.read(cx).value();
            assert!(raw.contains("![示例 (2)#](示例%20%282%29%23.png)"));
            assert_eq!(md.indexed, md.revision);
            assert_eq!(md.images.len(), 1);
            let check = raw.find("[ ]").unwrap() - md.index.body;
            this.toggle_task(md.revision - 1, check..check + 3, true, w, cx);
        })
    })
    .unwrap();
    settle(w, cx);
    assert!(cx.read(|cx| {
        workspace
            .read(cx)
            .markdown
            .as_ref()
            .unwrap()
            .input
            .read(cx)
            .value()
            .contains("- [ ] 核对")
    }));
}

#[gpui_kit::test]
async fn a_long_markdown_outline_follows_the_active_section(cx: &mut TestAppContext) {
    let (w, workspace) = open(1340., cx).await;
    let text = (1..=240)
        .map(|n| format!("## 第{n}节\n\n正文\n\n"))
        .collect::<String>();
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.start_markdown(super::Source::new(&text), false, w, cx)
        })
    })
    .unwrap();
    settle(w, cx);
    let first = ElementId::from(("md-heading-row", 0usize));
    let last = ElementId::from(("md-heading-row", 239usize));
    cx.update_window(w, |_, w, cx| {
        assert!(w.try_find(first.clone()).is_some());
        assert!(w.try_find(last.clone()).is_none());
        workspace.update(cx, |this, cx| this.markdown_link("#第240节", w, cx));
    })
    .unwrap();
    settle(w, cx);
    cx.update_window(w, |_, w, _| {
        assert!(w.try_find(first).is_none());
        assert!(w.find(last).bounds().bottom() <= w.find("md-outline-pane").bounds().bottom());
    })
    .unwrap();
}
