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
            this.toggle_task(md.location(), start..start + 3, true, w, cx);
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
    let old = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().location());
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
            this.toggle_task(old, check..check + 3, true, w, cx);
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

fn type_in(w: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    cx.update_window(w, |_, w, cx| w.input(text, cx)).unwrap();
    settle(w, cx);
}

#[gpui_kit::test]
async fn right_hand_heading_ime_undo_and_immediate_save(cx: &mut TestAppContext) {
    use gpui_kit::{EntityInputHandler as _, component::text::CaretAffinity, point};
    let (dir, w, workspace) = note(1200., cx).await;
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    cx.update_window(w, |_, w, cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        let state = md.preview.read(cx);
        let end = state.rendered_text().source().find("标题").unwrap() + "标题".len();
        let b = state
            .bounds_for_source_offset(end, CaretAffinity::Upstream)
            .expect("painted heading");
        let pos = point(b.left() - px(1.), b.center().y);
        let origin = w.find("markdown-preview-pane").bounds().origin;
        w.click_at("markdown-preview-pane", pos - origin, cx);
    })
    .unwrap();
    settle(w, cx);
    let original = cx.read(|cx| input.read(cx).value());
    let at = original.find("标题").unwrap() + "标题".len();
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            assert!(md.preview_focus.is_focused(w));
            assert_eq!(input.read(cx).cursor(), at);
            let start = original[..at].encode_utf16().count();
            this.replace_and_mark_text_in_range(None, "shi", None, w, cx);
            this.replace_and_mark_text_in_range(None, "实验", Some(2..2), w, cx);
            assert_eq!(this.marked_text_range(w, cx), Some(start..start + 2));
            assert_eq!(
                this.selected_text_range(false, w, cx).unwrap().range,
                start + 2..start + 2
            );
            assert_eq!(
                this.text_for_range(start..start + 2, &mut None, w, cx)
                    .unwrap(),
                "实验"
            );
            assert_eq!(input.read(cx).value(), original);
            this.unmark_text(w, cx);
            assert!(!this.modified(cx));
            this.replace_and_mark_text_in_range(None, "shi", None, w, cx);
            this.replace_text_in_range(None, "实验", w, cx);
            assert!(input.read(cx).value().contains("# 标题实验\n"));
        })
    })
    .unwrap();
    settle(w, cx);
    press(w, "ctrl-z", cx);
    assert_eq!(cx.read(|cx| input.read(cx).value()), original);
    press(w, "ctrl-y", cx);
    assert!(cx.read(|cx| input.read(cx).value().contains("# 标题实验\n")));
    cx.update_window(w, |_, w, cx| {
        assert!(
            workspace
                .read(cx)
                .markdown
                .as_ref()
                .unwrap()
                .preview_focus
                .is_focused(w)
        );
        w.input("甲", cx);
        w.press("ctrl-s", cx);
    })
    .unwrap();
    settle(w, cx);
    assert_eq!(
        fs::read_to_string(dir.path().join("原稿.MD")).unwrap(),
        NOTE.replace("标题", "标题实验甲")
    );
}

#[gpui_kit::test]
async fn writing_is_one_editor_with_graphemes_lists_and_history(cx: &mut TestAppContext) {
    let (_dir, w, workspace) = note(1130., cx).await;
    press(w, "ctrl-4", cx);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    press(w, "ctrl-a", cx);
    type_in(w, "- [ ] 一", cx);
    press(w, "enter", cx);
    type_in(w, "二", cx);
    assert!(cx.read(|cx| input.read(cx).value().ends_with("- [ ] 一\n- [ ] 二")));
    press(w, "tab", cx);
    assert!(
        cx.read(|cx| input.read(cx).value().ends_with("\n  - [ ] 二")),
        "{}",
        cx.read(|cx| input.read(cx).value())
    );
    press(w, "shift-tab", cx);
    press(w, "enter", cx);
    press(w, "enter", cx);
    type_in(w, "e\u{301}👩‍🔧", cx);
    press(w, "backspace", cx);
    assert!(cx.read(|cx| input.read(cx).value().ends_with("e\u{301}")));
    press(w, "backspace", cx);
    press(w, "ctrl-z", cx);
    assert!(cx.read(|cx| input.read(cx).value().ends_with("e\u{301}")));
    press(w, "ctrl-2", cx);
    cx.simulate_window_resize(w, size(px(560.), px(810.)));
    settle(w, cx);
    cx.update_window(w, |_, w, _| {
        assert!(w.try_find("markdown-source-pane").is_none());
        assert!(w.try_find("markdown-preview-pane").is_some());
    })
    .unwrap();
    type_in(w, "三", cx);
    assert!(cx.read(|cx| input.read(cx).value().ends_with("三")));
    assert!(cx.read(|cx| {
        input
            .read(cx)
            .value()
            .starts_with("---\ntitle: 原文\n---\n")
    }));
}

#[gpui_kit::test]
async fn continuous_input_does_not_wait_for_a_quiet_period(cx: &mut TestAppContext) {
    let (_dir, w, workspace) = note(1000., cx).await;
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let body = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().index.body);
    input.update(cx, |e, cx| e.set_selected_range(body + 2..body + 2, cx));
    for _ in 0..100 {
        cx.update_window(w, |_, w, cx| w.input("a", cx)).unwrap();
        cx.run_until_parked();
        cx.update_window(w, |_, w, cx| w.render_frame(cx)).unwrap();
        cx.read(|cx| {
            let md = workspace.read(cx).markdown.as_ref().unwrap();
            assert_eq!(
                md.preview.read(cx).rendered_text().source(),
                &input.read(cx).value()[body..]
            );
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
}

#[gpui_kit::test]
async fn visible_search_ignores_yaml_and_links_and_preserves_unrelated_source(
    cx: &mut TestAppContext,
) {
    let (dir, w, workspace) = note(1030., cx).await;
    press(w, "ctrl-4", cx);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let original = cx.read(|cx| input.read(cx).value().to_string());
    let at = original.find("中文").unwrap();
    input.update(cx, |e, cx| e.set_selected_range(at..at + 6, cx));
    settle(w, cx);
    press(w, "ctrl-b", cx);
    assert!(cx.read(|cx| input.read(cx).value().contains("**中文**")));
    press(w, "ctrl-h", cx);
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let Some(super::panel::Panel::Find {
                query,
                replace: Some(replace),
            }) = &this.markdown.as_ref().unwrap().panel
            else {
                panic!("expected rendered search");
            };
            assert_eq!(query.read(cx).value().as_ref(), "中文");
            replace.update(cx, |e, cx| e.set_value("新内容", w, cx));
            this.markdown_find_next(true, w, cx);
            this.dismiss_panel(w, cx);
        })
    })
    .unwrap();
    settle(w, cx);
    assert_eq!(
        cx.read(|cx| input.read(cx).value().to_string()),
        original.replace("中文", "**新内容**")
    );
    press(w, "ctrl-s", cx);
    assert_eq!(
        fs::read_to_string(dir.path().join("原稿.MD")).unwrap(),
        NOTE.replace("中文", "**新内容**")
    );
    press(w, "ctrl-z", cx);
    assert!(cx.read(|cx| input.read(cx).value().contains("**中文**")));
}

#[gpui_kit::test]
async fn fragment_and_language_are_local_transactions(cx: &mut TestAppContext) {
    let (_dir, w, workspace) = note(1000., cx).await;
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let original = cx.read(|cx| input.read(cx).value().to_string());
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            let text = md.preview.read(cx).rendered_text();
            let start = text.source().find("~~~rs").unwrap();
            let end = text.source().rfind("~~~").unwrap() + 3;
            this.fenced_action(md.location(), start..end, Some("rust"), w, cx);
        })
    })
    .unwrap();
    settle(w, cx);
    let updated = original.replace("~~~rs", "~~~rust");
    assert_eq!(cx.read(|cx| input.read(cx).value().to_string()), updated);
    let end = updated.len();
    input.update(cx, |e, cx| e.set_selected_range(end..end, cx));
    press(w, "ctrl-shift-e", cx);
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let Some(super::panel::Panel::Source { text, .. }) =
                &this.markdown.as_ref().unwrap().panel
            else {
                panic!("expected fragment");
            };
            assert_eq!(text.read(cx).value().as_ref(), "<!-- 保留 -->");
            text.update(cx, |e, cx| e.set_value("<!-- 修改 -->", w, cx));
            this.apply_panel(w, cx);
        })
    })
    .unwrap();
    settle(w, cx);
    assert_eq!(
        cx.read(|cx| input.read(cx).value().to_string()),
        updated.replace("保留", "修改")
    );
    press(w, "ctrl-z", cx);
    assert_eq!(cx.read(|cx| input.read(cx).value().to_string()), updated);
}

#[gpui_kit::test]
async fn clipboard_picture_survives_save_and_relative_path_replacement(cx: &mut TestAppContext) {
    use gpui_kit::{ClipboardItem, Image, ImageFormat};
    let (dir, w, workspace) = note(1030., cx).await;
    press(w, "ctrl-4", cx);
    press(w, "ctrl-end", cx);
    let bytes = include_bytes!("../../../docs/images/markdown-narrow.png");
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
            ImageFormat::Png,
            bytes.to_vec(),
        )))
    });
    press(w, "ctrl-v", cx);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let written = cx.read(|cx| input.read(cx).value().to_string());
    let start = written.find("![图片](").expect("Markdown image link");
    let path = &written[start + "![图片](".len()..written.len() - 1];
    assert!(path.starts_with("assets/"));
    assert_eq!(fs::read(dir.path().join(path)).unwrap(), bytes);
    input.update(cx, |e, cx| e.set_selected_range(start..written.len(), cx));
    settle(w, cx);
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.link_form(true, w, cx);
            let Some(super::panel::Panel::Link { title, url, .. }) =
                &this.markdown.as_ref().unwrap().panel
            else {
                panic!()
            };
            assert_eq!(url.read(cx).value().as_ref(), path);
            title.update(cx, |f, cx| f.set_value("电路图", w, cx));
            this.apply_panel(w, cx);
        })
    })
    .unwrap();
    settle(w, cx);
    press(w, "ctrl-s", cx);
    assert!(
        fs::read_to_string(dir.path().join("原稿.MD"))
            .unwrap()
            .ends_with(&format!("![电路图]({path})"))
    );
}

/// Exercise real editor changes, GPUI's async parser, final reconciliation
/// and byte-exact reopening. Run separately to avoid contention for memory.
#[ignore = "large Markdown window and latency samples"]
#[gpui_kit::test]
async fn markdown_latency_samples(cx: &mut TestAppContext) {
    use gpui_kit::component::input::RopeExt as _;
    use kernova_markdown::writing::Source;
    use std::time::Duration;
    let (window, workspace) = open(1260., cx).await;
    let line = "文档包含中文和 English text 以及一些 emoji 📚。".repeat(10);
    let section =
        format!("## 阅读手记\n\n{line}\n\n- [ ] 检查内容\n\n~~~rs\nfn main() {{}}\n~~~\n\n");
    for kib in [10, 1024, 10240] {
        eprintln!("md sample {kib}");
        let raw = format!(
            "\u{feff}---\r\ntitle: sample\r\n---\r\n# 标题\r\n\r\n{}",
            section.repeat(kib * 1024 / section.len())
        );
        cx.update_window(window, |_, w, cx| {
            workspace.update(cx, |this, cx| {
                this.start_markdown(Source::new(&raw), false, w, cx);
                this.change_mode(super::Mode::Split, w, cx);
            })
        })
        .unwrap();
        settle(window, cx);
        let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
        let at = cx.read(|cx| {
            let text = input.read(cx).text();
            let row = text.offset_to_point(text.len() / 2).row;
            text.line_start_offset(row)
        });
        input.update(cx, |e, cx| e.set_selected_range(at..at, cx));
        settle(window, cx);
        for _ in 0..20 {
            cx.update_window(window, |_, w, cx| w.input("字", cx))
                .unwrap();
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(30));
        }
        cx.executor().advance_clock(Duration::from_millis(400));
        settle(window, cx);
        cx.executor().advance_clock(Duration::from_millis(400));
        settle(window, cx);
        cx.read(|cx| {
            let md = workspace.read(cx).markdown.as_ref().unwrap();
            let source = input.read(cx).value();
            assert_eq!(md.indexed, md.revision);
            let rendered = md.preview.read(cx).rendered_text();
            assert!(md.complete_layout());
            assert!(rendered.source() == &source[md.index.body..]);
            assert_eq!(
                rendered.as_str().matches("阅读手记").count(),
                source.matches("阅读手记").count()
            );
            assert_eq!(
                rendered.as_str().matches("检查内容").count(),
                source.matches("检查内容").count()
            );
            let mut expected = Source::new(&raw).text.to_string();
            expected.insert_str(at, &"字".repeat(20));
            let saved = md.snapshot(cx).encode();
            assert!(Source::new(&saved).text.as_ref() == expected);
        });
    }
}

#[gpui_kit::test]
async fn writer_table_tabs_and_code_examples_are_one_undo_chain(cx: &mut TestAppContext) {
    let (_dir, window, workspace) = note(1050., cx).await;
    press(window, "ctrl-4", cx);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let table = "| 名称 | 参数 |\n| --- | --- |\n| a\\|b | 值 |";
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            let at = md.index.body..md.input.read(cx).text().len();
            md.replace(super::Change::wrap(at, "", table, ""), w, cx);
        })
    })
    .unwrap();
    settle(window, cx);
    let at = cx.read(|cx| input.read(cx).value().find("值").unwrap());
    input.update(cx, |e, cx| e.set_selected_range(at..at, cx));
    press(window, "shift-tab", cx);
    cx.read(|cx| {
        let e = input.read(cx);
        assert_eq!(e.text().slice(e.selected_range()).to_string(), "a\\|b");
    });
    press(window, "tab", cx);
    type_in(window, "新", cx);
    press(window, "tab", cx);
    type_in(window, "乙", cx);
    let new = cx.read(|cx| input.read(cx).value().to_string());
    assert!(new.contains("a\\|b | 新 |"));
    assert!(new.lines().last().unwrap().contains("乙"));
    press(window, "ctrl-z", cx);
    press(window, "ctrl-z", cx);
    assert!(cx.read(|cx| input.read(cx).value().ends_with("a\\|b | 新 |")));
    press(window, "ctrl-y", cx);
    press(window, "ctrl-y", cx);
    assert_eq!(cx.read(|cx| input.read(cx).value().to_string()), new);
    press(window, "ctrl-1", cx);
    let version = cx.read(|cx| {
        workspace
            .read(cx)
            .markdown
            .as_ref()
            .unwrap()
            .frame
            .painted
            .get()
    });
    type_in(window, "一", cx);
    cx.read(|cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        assert_eq!(md.frame.painted.get(), version);
        assert!(!md.frame.current(md.revision));
    });
    press(window, "ctrl-2", cx);
    cx.read(|cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        assert!(md.frame.current(md.revision));
    });
}

#[gpui_kit::test]
async fn file_switch_ignores_pending_index_and_a_click_on_old_geometry(cx: &mut TestAppContext) {
    use gpui_kit::{EntityInputHandler as _, MouseDownEvent, point};
    use kernova_markdown::writing::Source;
    let (_dir, window, workspace) = note(950., cx).await;
    press(window, "ctrl-4", cx);
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.replace_text_in_range(None, "正在修改", w, cx);
        })
    })
    .unwrap();
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            let cursor = md.input.read(cx).cursor();
            md.frame.painted.set(0);
            this.writer_down(
                &MouseDownEvent {
                    position: point(px(620.), px(333.)),
                    ..Default::default()
                },
                w,
                cx,
            );
            assert_eq!(
                this.markdown.as_ref().unwrap().input.read(cx).cursor(),
                cursor
            );
            this.start_markdown(
                Source::new("# 另一份文档\n\n~~~\n- 示例\n~~~"),
                false,
                w,
                cx,
            );
        })
    })
    .unwrap();
    settle(window, cx);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let at = cx.read(|cx| input.read(cx).value().rfind("\n~~~").unwrap());
    input.update(cx, |e, cx| e.set_selected_range(at..at, cx));
    press(window, "enter", cx);
    assert_eq!(
        cx.read(|cx| input.read(cx).value().to_string()),
        "# 另一份文档\n\n~~~\n- 示例\n\n~~~"
    );
    cx.read(|cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        assert_eq!(md.index.headings.len(), 1);
        assert_eq!(md.index.headings[0].title, "另一份文档");
        assert_eq!(md.indexed, md.revision);
    });
}

#[gpui_kit::test]
async fn split_divider_and_writing_preference_survive_reopening(cx: &mut TestAppContext) {
    use gpui_kit::point;
    use kernova_markdown::writing::Source;
    let (_dir, w, workspace) = note(1100., cx).await;
    let before = cx
        .update_window(w, |_, w, cx| {
            let b = w.find("md-divider").bounds().center();
            let width = w.find("markdown-source-pane").bounds().size.width;
            w.drag(b, b + point(px(98.), px(0.)), cx);
            width
        })
        .unwrap();
    settle(w, cx);
    cx.update_window(w, |_, w, _| {
        assert!(w.find("markdown-source-pane").bounds().size.width > before + px(60.))
    })
    .unwrap();
    press(w, "ctrl-4", cx);
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.start_markdown(Source::new("# 标题"), false, w, cx);
        })
    })
    .unwrap();
    settle(w, cx);
    cx.update_window(w, |_, w, cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        assert!(md.writing(w));
        assert_eq!(md.input.read(cx).cursor(), 2);
        assert!(md.ratio > 550);
    })
    .unwrap();
    type_in(w, "新", cx);
    cx.read(|cx| {
        assert_eq!(
            workspace
                .read(cx)
                .markdown
                .as_ref()
                .unwrap()
                .input
                .read(cx)
                .value()
                .as_ref(),
            "# 新标题"
        )
    });
}

#[gpui_kit::test]
async fn both_sides_of_a_soft_wrap_target_the_same_source_offset(cx: &mut TestAppContext) {
    use gpui_kit::{component::text::CaretAffinity, point};
    let (_dir, window, workspace) = note(980., cx).await;
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    let body = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().index.body);
    let heading = format!("# {}", "无空格软换行".repeat(15));
    input.update(cx, |e, cx| e.set_selected_range(body..e.text().len(), cx));
    type_in(window, &heading, cx);
    let (at, upper, lower) = cx.read(|cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        let view = md.preview.read(cx);
        heading
            .char_indices()
            .skip(3)
            .find_map(|(at, _)| {
                let upper = view.bounds_for_source_offset(at, CaretAffinity::Upstream)?;
                let lower = view.bounds_for_source_offset(at, CaretAffinity::Downstream)?;
                (lower.top() > upper.top()).then_some((at, upper, lower))
            })
            .expect("a heading wide enough to wrap")
    });
    for (bounds, dx, side) in [
        (upper, -1., CaretAffinity::Upstream),
        (lower, 1., CaretAffinity::Downstream),
    ] {
        cx.update_window(window, |_, w, cx| {
            let origin = w.find("markdown-preview-pane").bounds().origin;
            let pos = point(bounds.left() + px(dx), bounds.center().y);
            w.click_at("markdown-preview-pane", pos - origin, cx);
        })
        .unwrap();
        settle(window, cx);
        cx.read(|cx| {
            let md = workspace.read(cx).markdown.as_ref().unwrap();
            assert_eq!(input.read(cx).cursor(), body + at);
            assert_eq!(md.writer.affinity, side);
        });
    }
    type_in(window, "甲", cx);
    let mut expected = heading;
    expected.insert(at, '甲');
    assert!(cx.read(|cx| input.read(cx).value().ends_with(&expected)));
}

#[gpui_kit::test]
async fn plain_and_markdown_clipboards_keep_their_own_syntax(cx: &mut TestAppContext) {
    let (_dir, window, workspace) = note(1010., cx).await;
    press(window, "ctrl-4", cx);
    press(window, "ctrl-a", cx);
    type_in(window, "**要点** 和 [链接](target.md)", cx);
    let input = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().input.clone());
    for (label, source) in [("要点", "**要点**"), ("链接", "[链接](target.md)")] {
        let at = cx.read(|cx| input.read(cx).value().find(label).unwrap());
        input.update(cx, |e, cx| e.set_selected_range(at..at + label.len(), cx));
        settle(window, cx);
        for (key, expected) in [("ctrl-c", label), ("ctrl-shift-c", source)] {
            press(window, key, cx);
            assert_eq!(
                cx.update(|cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                expected
            );
        }
    }
    press(window, "ctrl-end", cx);
    cx.update(|cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("\r\n中文".to_string()))
    });
    press(window, "ctrl-shift-v", cx);
    assert!(cx.read(|cx| input.read(cx).value().ends_with("(target.md)\n中文")));
}

#[gpui_kit::test]
async fn a_menu_from_another_file_at_the_same_revision_cannot_change_code(cx: &mut TestAppContext) {
    use kernova_markdown::writing::Source;
    let (_dir, window, workspace) = note(990., cx).await;
    let old = cx.read(|cx| workspace.read(cx).markdown.as_ref().unwrap().location());
    let other = "~~~rs\nexample\n~~~";
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.start_markdown(Source::new(other), false, w, cx);
        })
    })
    .unwrap();
    settle(window, cx);
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            let md = this.markdown.as_ref().unwrap();
            assert!(md.accepts(md.location()));
            this.fenced_action(old, 0..other.len(), Some("go"), w, cx);
            assert_eq!(
                this.markdown
                    .as_ref()
                    .unwrap()
                    .input
                    .read(cx)
                    .value()
                    .as_ref(),
                other
            );
        })
    })
    .unwrap();
}

#[gpui_kit::test]
async fn medium_notes_paint_the_active_paragraph_before_the_full_parse(cx: &mut TestAppContext) {
    use kernova_markdown::writing::Source;
    use std::time::Duration;
    let (window, workspace) = open(1120., cx).await;
    let source = format!("{}## 末段", "正文 mixed language 📚\n\n".repeat(430));
    cx.update_window(window, |_, w, cx| {
        workspace.update(cx, |this, cx| {
            this.start_markdown(Source::new(&source), false, w, cx);
            this.change_mode(super::Mode::Split, w, cx);
        })
    })
    .unwrap();
    settle(window, cx);
    press(window, "ctrl-end", cx);
    for next in ["甲", "乙", "丙"] {
        type_in(window, next, cx);
        cx.read(|cx| {
            let md = workspace.read(cx).markdown.as_ref().unwrap();
            let visible = md.preview.read(cx).rendered_text();
            assert!(visible.source().ends_with(next));
            assert!(visible.source().len() <= 4096);
            assert_eq!(md.frame.painted.get(), md.revision);
        });
        cx.executor().advance_clock(Duration::from_millis(50));
    }
    cx.executor().advance_clock(Duration::from_millis(400));
    settle(window, cx);
    cx.read(|cx| {
        let md = workspace.read(cx).markdown.as_ref().unwrap();
        assert!(md.complete_layout());
        assert_eq!(
            md.preview.read(cx).rendered_text().source(),
            format!("{source}甲乙丙")
        );
    });
}
