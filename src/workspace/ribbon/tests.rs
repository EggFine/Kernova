//! The ribbon, the title bar's quick commands and the status bar, driven as
//! a person drives them, and the rules behind their menus.

use super::RibbonTabId;
use super::layout::MARGIN_PRESETS;
use crate::workspace::{EditPageSetup, Workspace, zoom_asked};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, Focusable as _, MouseButton, Role,
    SharedString, TestAppContext, Window, WindowBounds, WindowOptions, px, size,
};
use kernova_document::{Alignment, Color, PageEdge, PageKind, PageSetup, ThemeColor, ThemeSlot};
use neo_look::{Look, Motion};

// ----- The rules ------------------------------------------------------------

#[::core::prelude::v1::test]
fn margin_presets_are_words_and_keep_the_header_distances() {
    let names: Vec<&str> = MARGIN_PRESETS.iter().map(|preset| preset.name).collect();
    assert_eq!(names, ["常规", "窄", "中等", "宽"]);
    let page = PageSetup::a4();
    let narrow = MARGIN_PRESETS[1].apply(page);
    assert!(
        (narrow.margins.left - 36.0).abs() < 0.01,
        "1.27 cm is half an inch"
    );
    assert_eq!(narrow.margins.header, page.margins.header);
    assert_eq!(narrow.margins.footer, page.margins.footer);
    assert_eq!((narrow.width, narrow.height), (page.width, page.height));
    assert!(MARGIN_PRESETS[1].matches(&narrow));
    assert!(!MARGIN_PRESETS[0].matches(&narrow));
    // A new document has Word's 常规, as a new Word document does.
    assert!(MARGIN_PRESETS[0].matches(&page));
    assert!(
        MARGIN_PRESETS[1..]
            .iter()
            .all(|preset| !preset.matches(&page))
    );
    // Stored in points, whole inches and their halves and quarters.
    let points: Vec<[f32; 4]> = MARGIN_PRESETS
        .iter()
        .map(|preset| [preset.top, preset.bottom, preset.left, preset.right])
        .collect();
    assert_eq!(
        points,
        [
            [72.0, 72.0, 90.0, 90.0],
            [36.0, 36.0, 36.0, 36.0],
            [72.0, 72.0, 54.0, 54.0],
            [72.0, 72.0, 144.0, 144.0],
        ]
    );
}

#[::core::prelude::v1::test]
fn centimetres_show_and_read_as_words_page_setup_has_them() {
    use crate::workspace::page_setup::{cm_text, points_from_cm};
    // What the local Word's page setup showed for these, read over COM.
    for (points, shown) in [
        (72.0, "2.54"),
        (90.0, "3.17"),
        (89.85, "3.17"),
        (36.0, "1.27"),
        (54.0, "1.9"),
        (144.0, "5.08"),
        (70.9, "2.5"),
        (85.05, "3"),
        (42.55, "1.5"),
        (49.6, "1.75"),
        (595.3, "21"),
        (841.9, "29.7"),
    ] {
        assert_eq!(cm_text(points), shown, "{points} points");
    }
    // Typed, centimetres go to the nearest twip, as in Word: 3.17 cm is
    // the 89.85 points Word stores, 1.5 cm its 42.55.
    assert_eq!(points_from_cm(3.17), 89.85);
    assert_eq!(points_from_cm(2.54), 72.0);
    assert_eq!(points_from_cm(1.5), 42.55);
    assert_eq!(points_from_cm(1.75), 49.6);
}

#[::core::prelude::v1::test]
fn the_zoom_slider_has_100_per_cent_in_the_middle() {
    use neo_ui::{fraction_to_zoom, zoom_to_fraction};
    let (least, most) = (
        kernova_editor::MIN_ZOOM * 100.,
        kernova_editor::MAX_ZOOM * 100.,
    );
    let at = |percent| zoom_to_fraction(percent, least, 100., most);
    assert_eq!(at(100.), 0.5);
    assert_eq!(at(least), 0.);
    assert_eq!(at(most), 1.);
    for percent in [25., 50., 75., 100., 150., 300., 500.] {
        let back = fraction_to_zoom(at(percent), least, 100., most);
        assert!(
            (back - percent).abs() < 0.01,
            "{percent} came back as {back}"
        );
    }
    assert!(at(60.) < at(90.));
}

#[::core::prelude::v1::test]
fn a_key_on_the_zoom_slider_moves_to_the_next_zoom_the_editor_keeps() {
    // The slider's arrow keys move by 1%; the editor keeps steps of 5%.
    assert_eq!(zoom_asked(100., 101., true), 105.);
    assert_eq!(zoom_asked(100., 99., true), 95.);
    assert_eq!(zoom_asked(105., 106., true), 110.);
    // Page Up, Home and End already move far enough.
    assert_eq!(zoom_asked(100., 110., true), 110.);
    assert_eq!(zoom_asked(100., 10., true), 10.);
    // A drag lands where it was let go, and the editor rounds it.
    assert_eq!(zoom_asked(100., 101., false), 101.);
    assert_eq!(zoom_asked(100., 100., true), 100.);
}

// ----- In a window ----------------------------------------------------------

/// A part of the status bar's zoom: neo-ui's zoom control names its parts
/// after its own id.
fn zoom_part(part: &'static str) -> ElementId {
    (ElementId::from("zoom"), part).into()
}

pub(in crate::workspace) async fn open(
    width: f32,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Workspace>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        neo_i18n::set_locale("zh-CN");
        neo_look::choose(Look::default().with_motion(Motion::Off), cx);
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
    });
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(width), px(820.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Workspace::detached(window, cx)),
            )
        })
        .await
        .expect("open test window");
    settle(window, cx);
    (window, workspace)
}

/// Draws until the ribbon has measured its groups and folded what it must.
pub(in crate::workspace) fn settle(window: AnyWindowHandle, cx: &mut TestAppContext) {
    for _ in 0..6 {
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("window is open");
        cx.run_until_parked();
    }
}

fn resize(window: AnyWindowHandle, width: f32, cx: &mut TestAppContext) {
    cx.simulate_window_resize(window, size(px(width), px(820.)));
    settle(window, cx);
}

const HOME_GROUPS: [&str; 5] = ["clipboard", "font", "paragraph", "styles", "editing"];

/// Each of 开始's groups, open or folded, and that it sits wholly inside
/// the window.
fn home_layout(window: &Window) -> Vec<(&'static str, bool)> {
    let width = window.viewport_size().width;
    HOME_GROUPS
        .into_iter()
        .map(|id| {
            let open = window.try_find(format!("ribbon-group-{id}"));
            let folded = window.try_find(format!("ribbon-group-{id}-fold"));
            let (shown, is_folded) = match (open, folded) {
                (Some(open), None) => (open, false),
                (None, Some(folded)) => (folded, true),
                other => panic!("{id} is neither open nor folded: {other:?}"),
            };
            let bounds = shown.bounds();
            assert!(
                bounds.left() >= px(0.) && bounds.right() <= width,
                "{id} is cut off: {bounds:?}"
            );
            assert!(bounds.size.width > px(0.));
            (id, is_folded)
        })
        .collect()
}

#[gpui_kit::test]
async fn home_shows_every_group_at_the_default_width(cx: &mut TestAppContext) {
    let (window, _) = open(1100., cx).await;
    cx.update_window(window, |_, window, _| {
        let layout = home_layout(window);
        assert!(layout.iter().all(|(_, folded)| !folded), "{layout:?}");
        let bold = window.find("bold").bounds();
        for id in ["advanced-size", "east-asian-layout"] {
            let bounds = window.find(id).bounds();
            assert!(
                bounds.top() + px(0.5) >= bold.bottom(),
                "{id} overlaps the font row"
            );
            assert!(bounds.right() <= window.viewport_size().width);
        }
        // One row of tabs, in Word's order, with 开始 selected.
        let tabs = ["file", "home", "insert", "layout", "view"]
            .map(|id| window.find(format!("ribbon-tab-{id}")).bounds());
        assert!(
            tabs.windows(2)
                .all(|pair| pair[0].right() <= pair[1].left())
        );
        let middle = tabs[1].center().y;
        assert!(
            tabs.iter()
                .all(|tab| (tab.center().y - middle).abs() <= px(1.)),
            "{tabs:?}"
        );
        assert_eq!(window.find("ribbon-tab-home").selected(), Some(true));
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn groups_fold_from_the_right_as_the_window_narrows_and_still_work(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    for width in [800., 480.] {
        resize(window, width, cx);
        if width < 680. {
            // Pin the compact ribbon, then exercise the same commands.
            cx.update_window(window, |_, w, cx| {
                assert!(w.try_find("ribbon-panel").is_none());
                w.press("ctrl-f1", cx);
            })
            .unwrap();
            settle(window, cx);
        }
        cx.update_window(window, |_, window, _| {
            let layout = home_layout(window);
            assert!(
                layout.iter().any(|(_, folded)| *folded),
                "at {width}: {layout:?}"
            );
            // 编辑 folds first, 剪贴板 last.
            assert!(layout[4].1, "at {width}: {layout:?}");
        })
        .expect("window is open");
    }
    // At the narrowest the folded 段落 still opens and its commands work.
    cx.update_window(window, |_, window, cx| {
        window.click("ribbon-group-paragraph-fold", cx)
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("align-center", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let alignment = workspace.read(cx).editor.read(cx).formatting().alignment;
        assert_eq!(alignment, Alignment::Center);
    });
    // And the window's other commands are all there to click.
    cx.update_window(window, |_, window, _| {
        let width = window.viewport_size().width;
        for id in [
            ElementId::from("quick-save"),
            ElementId::from("undo"),
            ElementId::from("redo"),
            ElementId::from("find"),
            zoom_part("zoom-out"),
            zoom_part("zoom-in"),
            zoom_part("zoom-level"),
            ElementId::from("assistant-toggle"),
        ] {
            let bounds = window.find(id.clone()).bounds();
            assert!(
                bounds.right() <= width && bounds.size.width > px(0.),
                "{id} at {bounds:?}"
            );
        }
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn picture_tab_keeps_the_selection_and_applies_dimensions_in_cm(cx: &mut TestAppContext) {
    let (window, workspace) = open(1200., cx).await;
    let editor = cx.update(|cx| workspace.read(cx).editor.clone());
    cx.update_window(window, |_,window,cx| {
        assert!(window.try_find("ribbon-tab-picture-format").is_none());
        editor.update(cx,|editor,cx| {
            let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";
            let bytes = kernova_document::base64::decode(png).unwrap();
            editor.insert_picture(kernova_document::ImageData::from_bytes(bytes).unwrap(),window,cx);
            editor.select_previous_picture(window,cx);
            editor.resize_picture(144.,72.,window,cx);
        });
    }).unwrap();
    settle(window, cx);
    let width = cx.update(|cx| workspace.read(cx).ribbon.picture.fields[0].clone());
    let enter = |value: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            assert_eq!(
                window.find("ribbon-tab-picture-format").selected(),
                Some(true)
            );
            width.update(cx, |input, cx| {
                input.set_value(value.to_owned(), window, cx);
                input.focus(window, cx);
            });
            window.press("enter", cx);
        })
        .unwrap();
        settle(window, cx);
        cx.update(|cx| {
            let picture = editor.read(cx).selected_picture().unwrap();
            (
                picture.width,
                picture.height,
                width.read(cx).value().to_string(),
            )
        })
    };
    assert_eq!(enter("2.54", cx), (72., 36., "2.54".into()));
    assert_eq!(enter("0", cx), (72., 36., "2.54".into()));
    click("picture-lock", window, cx);
    assert_eq!(enter("5.08", cx), (144., 36., "5.08".into()));
    click("picture-crop", window, cx);
    cx.update(|cx| assert!(editor.read(cx).cropping()));
    press(window, "escape", cx);
    cx.update(|cx| assert!(!editor.read(cx).cropping()));
    click("picture-wrap", window, cx);
    click_label("四周型", window, cx);
    let wrap = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            editor
                .read(cx)
                .selected_picture()
                .unwrap()
                .placement
                .map(|pos| pos.wrap)
        })
    };
    assert_eq!(wrap(cx), Some(kernova_document::PictureWrap::Square));
    click("picture-quick-layout", window, cx);
    click_label("紧密型", window, cx);
    assert_eq!(wrap(cx), Some(kernova_document::PictureWrap::Tight));
    click("picture-quick-layout", window, cx);
    click_label("穿越型", window, cx);
    assert_eq!(wrap(cx), Some(kernova_document::PictureWrap::Through));
    let gap = cx.update(|cx| workspace.read(cx).ribbon.picture.fields[4].clone());
    cx.update_window(window, |_, window, cx| {
        gap.update(cx, |input, cx| {
            input.set_value("1.27".to_owned(), window, cx);
            input.focus(window, cx);
        });
        window.press("enter", cx);
    })
    .unwrap();
    settle(window, cx);
    cx.update(|cx| {
        let p = editor.read(cx).selected_picture().unwrap();
        assert_eq!(p.placement.unwrap().distances, [36., 0., 9., 0.]);
    });
    click("picture-place", window, cx);
    click_label("页面居中", window, cx);
    let pos = |cx: &mut TestAppContext| cx.update(|cx| editor.read(cx).picture_position().unwrap());
    let before = pos(cx);
    press(window, "right", cx);
    assert!((pos(cx).0 - before.0 - 1.).abs() < 0.001);
    press(window, "ctrl-z", cx);
    assert_eq!(pos(cx), before);
    for (label, follows) in [("随文字移动", true), ("固定在页面上", false)] {
        click("picture-wrap", window, cx);
        click_label(label, window, cx);
        cx.update(|cx| {
            let selected = editor.read(cx).selected_picture().unwrap();
            assert_eq!(selected.placement.unwrap().moves_with_text(), follows);
        });
        let (x, y) = pos(cx);
        assert!((x - before.0).abs() < 0.001 && (y - before.1).abs() < 0.001);
    }
    click("picture-wrap", window, cx);
    click_label("嵌入型", window, cx);
    assert_eq!(wrap(cx), None);
    press(window, "right", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("ribbon-tab-picture-format").is_none());
        assert_eq!(window.find("ribbon-tab-home").selected(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn the_table_tab_comes_with_the_cursor_and_does_not_take_the_selection(
    cx: &mut TestAppContext,
) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("ribbon-tab-table-layout").is_none());
        workspace.update(cx, |this, cx| {
            this.editor
                .update(cx, |editor, cx| editor.insert_table(2, 3, window, cx))
        });
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        let tab = window.find("ribbon-tab-table-layout");
        assert_eq!(tab.label(), Some("表布局"));
        assert_eq!(tab.selected(), Some(false));
        assert_eq!(window.find("ribbon-tab-home").selected(), Some(true));
        window.click("ribbon-tab-table-layout", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        window.click("insert-row-below", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let place = workspace
            .read(cx)
            .editor
            .read(cx)
            .formatting()
            .table
            .expect("in the table");
        assert_eq!(place.rows, 3);
    });
    // Out of the table, the tab goes, and 开始 shows again.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| {
            this.editor
                .update(cx, |editor, cx| editor.select_all_action(window, cx));
        });
        window.press("ctrl-end", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("ribbon-tab-table-layout").is_none());
        assert_eq!(window.find("ribbon-tab-home").selected(), Some(true));
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn ctrl_f1_and_a_double_click_fold_the_ribbon(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| window.press("ctrl-f1", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("ribbon-panel").is_none());
        assert!(window.try_find("ribbon-tab-insert").is_some());
        window.press("ctrl-f1", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("ribbon-panel").is_some());
        window.double_click("ribbon-tab-home", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| assert!(workspace.read(cx).ribbon.collapsed.wide));
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("ribbon-panel").is_none());
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn every_button_on_every_tab_is_named(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    // In a table, so that 表布局 shows too.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| {
            this.editor
                .update(cx, |editor, cx| editor.insert_table(2, 2, window, cx))
        });
    })
    .expect("window is open");
    settle(window, cx);
    let tabs = [
        "home",
        "insert",
        "layout",
        "view",
        "table-layout",
        "page-text",
    ];
    for tab in tabs {
        if tab == "page-text" {
            edit_header(&workspace, window, cx);
        }
        cx.update_window(window, |_, window, cx| {
            window.click(format!("ribbon-tab-{tab}"), cx)
        })
        .expect("window is open");
        settle(window, cx);
        cx.update_window(window, |_, window, _| {
            assert_eq!(
                window.find(format!("ribbon-tab-{tab}")).selected(),
                Some(true)
            );
            for button in window.find_all_by_role(Role::Button) {
                let label = button.label().unwrap_or_default();
                assert!(
                    !label.trim().is_empty(),
                    "a button on {tab} has no name: {button:?}"
                );
            }
            for group in window.find_all_by_role(Role::Group) {
                assert!(
                    group.label().is_some_and(|label| !label.is_empty()),
                    "{group:?}"
                );
            }
        })
        .expect("window is open");
    }
}

#[gpui_kit::test]
async fn the_quick_commands_and_the_status_bar_zoom(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        assert_eq!(window.find("undo").disabled(), Some(true));
        window.input("你好", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("undo", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        assert_eq!(workspace.read(cx).editor.read(cx).word_count(), 0);
    });
    cx.update_window(window, |_, window, cx| {
        assert_eq!(
            window.find(zoom_part("zoom-level")).label(),
            Some("缩放级别")
        );
        window.click(zoom_part("zoom-in"), cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        let zoom = workspace.read(cx).editor.read(cx).zoom();
        assert!((zoom - 1.1).abs() < 0.001, "{zoom}");
        let slider = window.find(zoom_part("zoom-slider"));
        assert_eq!(slider.value(), Some("110%"));
        assert_eq!(slider.numeric_value(), Some(110.));
        // A click leaves the caret in the document.
        let editor = workspace.read(cx).editor.read(cx).focus_handle(cx);
        assert!(editor.is_focused(window));
    })
    .expect("window is open");
    // The level goes back to 100%.
    cx.update_window(window, |_, window, cx| {
        window.click(zoom_part("zoom-level"), cx)
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| assert_eq!(workspace.read(cx).editor.read(cx).zoom(), 1.0));
    // 视图's 页宽 fits the page to the window, 100% goes back.
    cx.update_window(window, |_, window, cx| window.click("ribbon-tab-view", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("zoom-page-width", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let zoom = workspace.read(cx).editor.read(cx).zoom();
        assert!(zoom > 1.0 && zoom < 1.5, "page width at 1100 px: {zoom}");
    });
    cx.update_window(window, |_, window, cx| window.click("zoom-100", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update(|cx| assert_eq!(workspace.read(cx).editor.read(cx).zoom(), 1.0));
}

fn edit_header(workspace: &Entity<Workspace>, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| {
            this.edit_page_text(PageEdge::Header, window, cx)
        });
    })
    .expect("window is open");
    settle(window, cx);
}

fn click(id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .expect("window is open");
    settle(window, cx);
}

/// Clicks what is called `label`, such as an item of a menu.
fn click_label(label: &str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        let found = window.find_all_by_label(label).into_iter().next();
        let at = found.expect("it shows").bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

#[gpui_kit::test]
async fn the_header_tab_comes_and_goes_with_the_header(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    click("ribbon-tab-layout", window, cx);
    let tab = |cx: &mut TestAppContext| cx.update(|cx| workspace.read(cx).ribbon.tab);
    edit_header(&workspace, window, cx);
    assert_eq!(tab(cx), RibbonTabId::PageText);
    // What its buttons do is done to the header.
    click("field-page", window, cx);
    click("different-first-page", window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        let place = editor.page_text_place().expect("a header is edited");
        assert_eq!(
            (place.edge, place.kind),
            (PageEdge::Header, PageKind::First)
        );
        assert!(editor.section().headers.usual.is_some());
    });
    click("different-first-page", window, cx);
    cx.update(|cx| assert!(workspace.read(cx).editor.read(cx).has_page_numbers()));
    click("go-to-footer", window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        let edge = editor.page_text_place().map(|place| place.edge);
        assert_eq!(edge, Some(PageEdge::Footer));
    });
    // Another tab stays while the header is edited on, and closing it goes
    // back to the one before.
    click("ribbon-tab-home", window, cx);
    click("bold", window, cx);
    assert_eq!(tab(cx), RibbonTabId::Home);
    click("ribbon-tab-page-text", window, cx);
    click("close-page-text", window, cx);
    assert_eq!(tab(cx), RibbonTabId::Layout);
    cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("ribbon-tab-page-text").is_none());
        let editor = workspace.read(cx).editor.read(cx).focus_handle(cx);
        assert!(editor.is_focused(window));
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn a_header_is_as_far_from_the_edge_as_typed(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    edit_header(&workspace, window, cx);
    let header = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let position = &workspace.read(cx).ribbon.position;
            (position.header.clone(), workspace.read(cx).editor.clone())
        })
    };
    let (input, editor) = header(cx);
    cx.update(|cx| assert_eq!(input.read(cx).value(), "1.5"));
    let type_distance = |typed: &str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            input.update(cx, |input, cx| {
                input.set_value(typed.to_owned(), window, cx);
                input.focus(window, cx);
            });
            window.press("enter", cx);
        })
        .expect("window is open");
        settle(window, cx);
        cx.update(|cx| {
            let margins = editor.read(cx).page_settings().page.margins;
            (margins.header, input.read(cx).value().to_string())
        })
    };
    assert_eq!(type_distance("2", cx), (56.7, "2".into()));
    // What is no distance goes back.
    assert_eq!(type_distance("很远", cx), (56.7, "2".into()));
    cx.update_window(window, |_, window, cx| {
        assert!(editor.read(cx).focus_handle(cx).is_focused(window));
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn breaks_and_page_numbers_come_from_their_menus(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "封面", window, cx);
    })
    .expect("window is open");
    click("ribbon-tab-layout", window, cx);
    click("breaks", window, cx);
    cx.update_window(window, |_, window, _| {
        let labels = menu_labels(window);
        let shown = ["分页符", "下一页", "连续", "偶数页", "奇数页"];
        let mut found = shown
            .iter()
            .map(|s| labels.iter().any(|l| l.starts_with(s)));
        assert!(found.all(|found| found), "{labels:?}");
    })
    .expect("window is open");
    let next_page = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            let mut labels = menu_labels(window).into_iter();
            labels.find(|label| label.starts_with("下一页"))
        })
        .expect("window is open")
        .expect("the menu has it")
    };
    let label = next_page(cx);
    click_label(&label, window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        assert_eq!(editor.document().section_spans().len(), 2);
        assert_eq!(editor.current_page(), 2);
    });

    // 页面设置 is for the section the cursor is in.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| {
            this.edit_page_setup(&EditPageSetup, window, cx)
        });
    })
    .expect("window is open");
    settle(window, cx);
    click_label("横向", window, cx);
    click("apply-page-setup", window, cx);
    cx.update(|cx| {
        let doc = workspace.read(cx).editor.read(cx).document();
        let sections = doc.section_spans().into_iter();
        let turned = sections.map(|span| doc.section(span.id).unwrap().page.is_landscape());
        assert_eq!(turned.collect::<Vec<_>>(), [false, true]);
    });

    // 页码格式 is, too.
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| this.format_page_numbers(window, cx));
    })
    .expect("window is open");
    settle(window, cx);
    click_label("起始页码", window, cx);
    click("apply-page-numbers", window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        assert_eq!(editor.section().first_page_number, Some(1));
        let first = editor.document().section_spans()[0].id;
        let first = editor.document().section(first).unwrap();
        assert_eq!(first.first_page_number, None);
    });
}

#[gpui_kit::test]
async fn the_margins_menu_applies_words_presets(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        window.click("ribbon-tab-layout", cx)
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("margins", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        let narrow = window
            .find_all_by_label("窄　上: 1.27 厘米 下: 1.27 厘米 左: 1.27 厘米 右: 1.27 厘米")
            .into_iter()
            .next()
            .expect("the menu shows 窄");
        let at = narrow.bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let page = *workspace.read(cx).editor.read(cx).document().page();
        assert!(MARGIN_PRESETS[1].matches(&page), "{page:?}");
    });
}

pub(in crate::workspace) fn type_in(
    workspace: &Entity<Workspace>,
    text: &str,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    workspace.update(cx, |this, cx| {
        this.editor
            .update(cx, |editor, cx| editor.insert(text, window, cx))
    });
}

#[gpui_kit::test]
async fn the_font_dialog_applies_only_what_changed(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "H2O", window, cx);
        window.press("shift-left", cx);
        window.press("shift-left", cx);
        window.press("ctrl-d", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        assert!(
            window.try_find("apply-font").is_some(),
            "the dialog is open"
        );
        window.click("font-subscript", cx);
        window.click("apply-font", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        let runs = &editor.document().blocks()[0]
            .as_paragraph()
            .expect("a paragraph")
            .runs;
        let lowered: Vec<(&str, bool)> = runs
            .iter()
            .map(|run| {
                (
                    run.text.as_str(),
                    run.props.vertical_align == Some(kernova_document::VerticalAlign::Subscript),
                )
            })
            .collect();
        assert_eq!(lowered, [("H", false), ("2O", true)]);
        // Nothing else was touched.
        assert!(
            runs.iter()
                .all(|run| run.props.bold.is_none() && run.props.font_size.is_none())
        );
    });
}

/// Opens the ribbon's list `list` and picks its choice at `at`.
fn pick_from(list: &'static str, at: usize, window: AnyWindowHandle, cx: &mut TestAppContext) {
    let face: ElementId = (ElementId::from(list), "select-face").into();
    cx.update_window(window, |_, window, cx| window.click(face, cx))
        .expect("window is open");
    settle(window, cx);
    let rows: ElementId = (ElementId::from(list), "select-list").into();
    let row: ElementId = (rows, SharedString::from(format!("option-{at}"))).into();
    cx.update_window(window, |_, window, cx| window.click(row, cx))
        .expect("window is open");
    settle(window, cx);
}

#[gpui_kit::test]
async fn the_font_list_finds_a_chinese_font_by_its_english_name(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    // Fonts of Chinese Windows, which this machine may not have.
    let names = ["Arial", "SimHei", "SimSun", "Microsoft YaHei"].map(String::from);
    workspace.update(cx, |this, cx| {
        this.format
            .use_fonts(kernova_editor::fonts::FontBook::new(names));
        cx.notify();
    });
    settle(window, cx);
    let face: ElementId = (ElementId::from("font-family"), "select-face").into();
    cx.update_window(window, |_, window, cx| window.click(face, cx))
        .expect("window is open");
    settle(window, cx);
    let shown = |window: AnyWindowHandle, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window
                .find_all_by_role(Role::ListBoxOption)
                .into_iter()
                .map(|option| option.label().unwrap_or_default().to_string())
                .collect::<Vec<_>>()
        })
        .expect("window is open")
    };
    // "simsun" finds 宋体, shown and read by its Chinese name alone.
    cx.update_window(window, |_, window, cx| window.input("simsun", cx))
        .expect("window is open");
    settle(window, cx);
    assert_eq!(shown(window, cx), ["宋体"]);
    // "sim" is in SimSun and SimHei; "yahei" finds 微软雅黑.
    cx.update_window(window, |_, window, cx| {
        for _ in 0..3 {
            window.press("backspace", cx);
        }
    })
    .expect("window is open");
    settle(window, cx);
    let mut found = shown(window, cx);
    found.sort();
    assert_eq!(found, ["宋体", "黑体"]);
    cx.update_window(window, |_, window, cx| {
        window.press("ctrl-a", cx);
        window.press("backspace", cx);
        window.input("yahei", cx);
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(shown(window, cx), ["微软雅黑"]);
    // The Chinese name still finds it, and Enter applies it.
    cx.update_window(window, |_, window, cx| {
        window.press("ctrl-a", cx);
        window.press("backspace", cx);
        window.input("宋", cx);
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(shown(window, cx), ["宋体"]);
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("font-family").value(), Some("宋体"));
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn picking_the_size_shown_applies_it_to_a_selection_in_two_sizes(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "标题文字", window, cx);
        // The first character in 一号, the rest in 正文's 五号.
        window.press("home", cx);
        window.press("shift-right", cx);
        workspace.update(cx, |this, cx| {
            this.editor.update(cx, |editor, cx| {
                editor.format_selection(window, cx, |props| props.font_size = Some(26.))
            })
        });
        window.press("ctrl-a", cx);
    })
    .expect("window is open");
    settle(window, cx);
    // The list shows the size where the selection starts, 一号.
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("font-size").value(), Some("一号"));
    })
    .expect("window is open");
    // Picking 一号, the size shown, still makes the whole selection 一号.
    pick_from("font-size", 2, window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        let doc = editor.document();
        let sizes: Vec<Option<f32>> = doc
            .paragraphs()
            .flat_map(|(_, paragraph)| paragraph.runs.iter().map(|run| run.props.font_size))
            .collect();
        assert!(
            sizes.iter().all(|size| *size == Some(26.)),
            "every run is 一号: {sizes:?}"
        );
    });
}

#[gpui_kit::test]
async fn the_size_list_applies_a_size_and_follows_the_cursor(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "标题", window, cx);
        window.press("ctrl-a", cx);
        let size = window.find("font-size");
        assert_eq!(size.label(), Some("字号"));
        assert_eq!(size.value(), Some("五号"), "正文 is 10.5 points");
        assert_eq!(window.find("font-family").label(), Some("字体"));
    })
    .expect("window is open");
    // 一号, the third of the named sizes.
    pick_from("font-size", 2, window, cx);
    cx.update_window(window, |_, window, cx| {
        let editor = workspace.read(cx).editor.read(cx);
        assert_eq!(editor.formatting().font_size, 26.);
        assert!(
            editor.focus_handle(cx).is_focused(window),
            "back to the text"
        );
        assert_eq!(window.find("font-size").value(), Some("一号"));
    })
    .expect("window is open");
    // 12 by its number, which is 小四 too, with the keys: it stays shown as
    // 12. The list draws only the rows in sight.
    let from_end = super::home::POINT_SIZES
        .iter()
        .rev()
        .position(|points| *points == 12.)
        .expect("12 is listed");
    let face: ElementId = (ElementId::from("font-size"), "select-face").into();
    cx.update_window(window, |_, window, cx| {
        window.click(face, cx);
        window.press("end", cx);
        for _ in 0..from_end {
            window.press("up", cx);
        }
        window.press("enter", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("font-size").value(), Some("12"));
    })
    .expect("window is open");
    cx.update(|cx| {
        assert_eq!(
            workspace.read(cx).editor.read(cx).formatting().font_size,
            12.
        );
    });
    // The list follows the formatting at the cursor.
    cx.update_window(window, |_, window, cx| {
        window.press("home", cx);
        window.press("shift-right", cx);
        workspace.update(cx, |this, cx| {
            this.editor.update(cx, |editor, cx| {
                editor.format_selection(window, cx, |props| props.font_size = Some(16.))
            })
        });
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("font-size").value(), Some("三号"));
    })
    .expect("window is open");
    cx.update_window(window, |_, window, cx| window.press("end", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("font-size").value(), Some("小四"));
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn the_colour_buttons_apply_the_colour_used_last(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "红字", window, cx);
        window.press("ctrl-a", cx);
        // The body: Word's red, to begin with.
        window.click("text-color", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let color = workspace.read(cx).editor.read(cx).formatting().color;
        assert_eq!(color, Some(kernova_document::Color::rgb(0xFF, 0, 0)));
    });
    cx.update_window(window, |_, window, cx| {
        assert!(
            window
                .find("text-color-arrow")
                .label()
                .is_some_and(|name| name.contains("字体颜色"))
        );
        // The arrow opens the palette, and does not apply anything.
        window.click("text-color-arrow", cx);
    })
    .expect("window is open");
    settle(window, cx);
    // The first accent 40% lighter is kept as the theme's.
    cx.update_window(window, |_, window, cx| {
        window.click(swatch("text-color-menu", "theme", 34), cx);
    })
    .expect("window is open");
    settle(window, cx);
    let lighter = Color::theme(ThemeColor::lighter(ThemeSlot::Accent1, 0.4));
    cx.update(|cx| {
        let color = workspace.read(cx).editor.read(cx).formatting().color;
        assert_eq!(color, Some(lighter));
        assert_eq!(
            color.map(crate::colours::name),
            Some("着色 1，淡色 40%".into())
        );
    });
    // The menu closed, and the body now applies that one.
    cx.update_window(window, |_, window, cx| {
        assert!(
            window
                .try_find(swatch("text-color-menu", "theme", 0))
                .is_none()
        );
        window.press("ctrl-z", cx);
        window.click("text-color", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let color = workspace.read(cx).editor.read(cx).formatting().color;
        assert_eq!(color, Some(lighter));
    });
}

#[gpui_kit::test]
async fn a_standard_colour_stays_when_the_theme_changes(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "橙色", window, cx);
        window.press("ctrl-a", cx);
    })
    .expect("window is open");
    let color = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).editor.read(cx).formatting().color)
            .expect("a colour")
    };
    let pick = |part: &'static str, place: usize, cx: &mut TestAppContext| {
        click("text-color-arrow", window, cx);
        cx.update_window(window, |_, window, cx| {
            window.click(swatch("text-color-menu", part, place), cx);
        })
        .expect("window is open");
        settle(window, cx);
    };
    let accent = |accent: Color, cx: &mut TestAppContext| {
        let editor = cx.update(|cx| workspace.read(cx).editor.clone());
        cx.update_window(window, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                let mut theme = editor.document().theme().clone();
                theme.colors.accents[3] = accent;
                let edit = |tx: &mut kernova_document::Tx<'_>| tx.set_theme(theme);
                editor.edit_document(kernova_document::Origin::User, window, cx, edit)
            })
        })
        .expect("window is open")
        .expect("the theme changes");
        settle(window, cx);
    };
    let (orange, green) = (Color::rgb(0xFF, 0xC0, 0), Color::rgb(0x1F, 0x8A, 0x70));

    // The standard orange looks like the theme's fourth accent.
    pick("standard", 2, cx);
    assert_eq!(color(cx), orange);
    click("text-color-arrow", window, cx);
    cx.update_window(window, |_, window, _| {
        let ringed = |part, place| {
            window
                .find(swatch("text-color-menu", part, place))
                .selected()
        };
        assert_eq!(ringed("standard", 2), Some(true));
        assert_eq!(ringed("theme", 7), Some(false));
    })
    .expect("window is open");
    click("text-color-arrow", window, cx);
    accent(green, cx);
    assert_eq!(color(cx), orange);

    accent(orange, cx);
    pick("theme", 7, cx);
    assert_eq!(color(cx).to_hex(), orange.to_hex());
    accent(green, cx);
    assert_eq!(color(cx).to_hex(), green.to_hex());
}

/// The id of a swatch in a part of a colour menu.
fn swatch(menu: &'static str, part: &'static str, place: usize) -> ElementId {
    let grid = ElementId::from((ElementId::from(menu), part));
    (grid, SharedString::from(format!("swatch-{place}"))).into()
}

#[gpui_kit::test]
async fn text_is_highlighted_in_words_fifteen_colours(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    let highlight = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).editor.read(cx).formatting().highlight)
    };
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "重点", window, cx);
        window.press("ctrl-a", cx);
        window.click("highlight-arrow", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        let place = |place: usize| {
            let grid = ElementId::from("highlight-colors");
            ElementId::from((grid, SharedString::from(format!("swatch-{place}"))))
        };
        assert!(window.try_find(place(15)).is_none());
        assert_eq!(window.find(place(2)).label(), Some("青绿"));
        window.click(place(2), cx);
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(highlight(cx), Some(Color::rgb(0, 0xFF, 0xFF)));
    cx.update_window(window, |_, window, cx| window.click("highlight-arrow", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("highlight-clear", cx))
        .expect("window is open");
    settle(window, cx);
    assert_eq!(highlight(cx), None);
}

#[gpui_kit::test]
async fn the_font_dialog_has_the_themes_colours(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    let step = |act: &dyn Fn(&mut Window, &mut gpui_kit::App), cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| act(window, cx))
            .expect("window is open");
        settle(window, cx);
    };
    step(
        &|window, cx| {
            type_in(&workspace, "标题", window, cx);
            window.press("ctrl-a", cx);
            window.press("ctrl-d", cx);
        },
        cx,
    );
    step(
        &|window, cx| {
            assert_eq!(window.find("font-color").label(), Some("字体颜色，自动"));
            window.click("font-color", cx);
        },
        cx,
    );
    step(
        &|window, cx| window.click(swatch("font-dialog-color-menu", "theme", 5), cx),
        cx,
    );
    step(
        &|window, cx| {
            assert_eq!(window.find("font-color").label(), Some("字体颜色，着色 2"));
            window.click("apply-font", cx);
        },
        cx,
    );
    cx.update(|cx| {
        let workspace = workspace.read(cx);
        let color = workspace.editor.read(cx).formatting().color;
        assert_eq!(color, Some(Color::theme(ThemeSlot::Accent2)));
        // Already under 主题颜色, it is not put among those used lately.
        assert!(workspace.format.recent_colors.is_empty());
    });
}

#[gpui_kit::test]
async fn the_format_painter_and_the_marks_button_show_their_state(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "文字", window, cx);
        window.click("format-painter", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        assert_eq!(
            workspace.read(cx).editor.read(cx).format_painter(),
            Some(false)
        );
    });
    cx.update_window(window, |_, window, cx| {
        assert_eq!(window.find("format-painter").label(), Some("格式刷"));
        // A second click puts it down again.
        window.click("format-painter", cx);
        window.click("formatting-marks", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        assert_eq!(editor.format_painter(), None);
        assert!(editor.shows_formatting_marks());
    });
}

#[gpui_kit::test]
async fn home_stacks_three_rows_and_the_ribbon_grows_little(cx: &mut TestAppContext) {
    let (window, _) = open(1100., cx).await;
    cx.update_window(window, |_, window, _| {
        let rem = window.rem_size();
        let rows = ["cut", "copy", "format-painter"].map(|id| window.find(id).bounds());
        assert!(rows[0].bottom() <= rows[1].top() + px(0.5));
        assert!(rows[1].bottom() <= rows[2].top() + px(0.5));
        let editing =
            ["find-command", "replace-command", "select-menu"].map(|id| window.find(id).bounds());
        assert!(editing[0].bottom() <= editing[1].top() + px(0.5));
        assert!(editing[1].bottom() <= editing[2].top() + px(0.5));
        // The panel is three rows of compact controls over the group names:
        // 0.75rem more than two rows of `xsmall` ones were.
        let panel = window.find("ribbon-panel").bounds();
        let before = rem * (0.5 + 3.75 + 1.25);
        assert!(
            panel.size.height - before <= rem * 0.75 + px(1.),
            "{panel:?}"
        );
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn a_folded_ribbons_panel_closes_after_a_command(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "文字", window, cx);
        window.press("ctrl-a", cx);
        window.press("ctrl-f1", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("ribbon-tab-home", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        assert!(
            window.try_find("ribbon-panel").is_some(),
            "shown for the moment"
        );
        window.click("bold", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find("ribbon-panel").is_none(),
            "closed after the command"
        );
    })
    .expect("window is open");
    cx.update(|cx| {
        let this = workspace.read(cx);
        assert!(this.editor.read(cx).formatting().bold);
        assert!(this.ribbon.collapsed.wide);
    });
}

/// The labels of the menu items showing.
fn menu_labels(window: &Window) -> Vec<String> {
    window
        .find_all_by_role(Role::MenuItem)
        .into_iter()
        .filter_map(|item| item.label().map(str::to_owned))
        .collect()
}

/// A right-click on the document's first line, as a person makes it.
fn right_click_text(window: &mut Window, cx: &mut gpui_kit::App) {
    let area = window.find("document-area").bounds();
    let page = px(210.0 * 96.0 / 25.4);
    let left = area.left() + ((area.size.width - page) / 2.).max(px(24.)) + px(90.0 * 96.0 / 72.0);
    let at = gpui_kit::point(left + px(4.), area.top() + px(24.) + px(96.) + px(8.));
    window.pointer_down(at, MouseButton::Right, cx);
    window.pointer_up(at, MouseButton::Right, cx);
}

#[gpui_kit::test]
async fn the_right_click_menu_has_words_items_in_words_order(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "一段文字", window, cx);
        right_click_text(window, cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        let labels = menu_labels(window);
        let expected = [
            "剪切 (Ctrl+X)",
            "复制 (Ctrl+C)",
            "保留源格式 (Ctrl+V)",
            "只保留文本 (Ctrl+Shift+V)",
            "字体… (Ctrl+D)",
            "段落…",
            "链接… (Ctrl+K)",
        ];
        let shown: Vec<&str> = labels
            .iter()
            .map(String::as_str)
            .filter(|l| expected.contains(l))
            .collect();
        assert_eq!(shown, expected, "{labels:?}");
        window.press("escape", cx);
    })
    .expect("window is open");
    settle(window, cx);
    // Shift+F10 opens it from the keyboard, at the cursor.
    cx.update_window(window, |_, window, cx| {
        assert!(menu_labels(window).is_empty());
        window.press("shift-f10", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        assert!(
            menu_labels(window)
                .iter()
                .any(|label| label.starts_with("段落"))
        );
        window.press("escape", cx);
    })
    .expect("window is open");
    settle(window, cx);
    // So does the menu key.
    cx.update_window(window, |_, window, cx| {
        assert!(menu_labels(window).is_empty());
        window.press("menu", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(
            menu_labels(window)
                .iter()
                .any(|label| label.starts_with("字体"))
        );
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn in_a_table_the_menu_inserts_deletes_merges_and_splits(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| {
            this.editor
                .update(cx, |editor, cx| editor.insert_table(2, 2, window, cx))
        });
        window.press("shift-f10", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        let labels = menu_labels(window);
        for label in ["插入", "删除", "合并单元格", "拆分单元格"] {
            assert!(
                labels.iter().any(|shown| shown == label),
                "no {label} in {labels:?}"
            );
        }
        // As in Word, 字体… and 段落… are not in a table's menu.
        assert!(
            !labels.iter().any(|shown| shown.starts_with("字体")),
            "{labels:?}"
        );
    })
    .expect("window is open");
}

#[gpui_kit::test]
async fn on_a_link_the_menu_edits_opens_and_removes_it(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| {
            this.editor.update(cx, |editor, cx| {
                editor.set_link(
                    Some("链接".into()),
                    Some("https://example.com".into()),
                    window,
                    cx,
                );
            })
        });
        window.press("left", cx);
        window.press("shift-f10", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        let labels = menu_labels(window);
        let items: Vec<&str> = labels
            .iter()
            .map(String::as_str)
            .filter(|l| l.contains("超链接"))
            .collect();
        assert_eq!(
            items,
            [
                "编辑超链接… (Ctrl+K)",
                "打开超链接",
                "复制超链接",
                "取消超链接"
            ],
            "Word's order: {labels:?}"
        );
        let remove = window
            .find_all_by_label("取消超链接")
            .into_iter()
            .next()
            .expect("the item");
        let at = remove.bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        let paragraph = editor.document().blocks()[0]
            .as_paragraph()
            .expect("a paragraph");
        assert!(paragraph.runs.iter().all(|run| run.props.link.is_none()));
    });
}

#[gpui_kit::test]
async fn the_link_menu_copies_the_address(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |this, cx| {
            this.editor.update(cx, |editor, cx| {
                editor.set_link(
                    Some("链接".into()),
                    Some("https://example.com/路径".into()),
                    window,
                    cx,
                );
            })
        });
        window.press("left", cx);
        window.press("shift-f10", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| {
        let copy = window
            .find_all_by_label("复制超链接")
            .into_iter()
            .next()
            .expect("the item");
        let at = copy.bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("text on the clipboard");
    assert_eq!(copied, "https://example.com/路径");
}

/// The page the cursor is on, and whether it is a cursor, not a selection.
fn cursor_page(workspace: &Entity<Workspace>, cx: &mut TestAppContext) -> (usize, bool) {
    cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        (editor.current_page(), editor.selection().is_collapsed())
    })
}

/// Presses keys one after another, letting the window draw after each.
pub(in crate::workspace) fn press(window: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.press(keys, cx))
        .expect("window is open");
    settle(window, cx);
}

#[gpui_kit::test]
async fn ctrl_pagedown_and_pageup_go_from_page_to_page_with_no_search(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "第一页", window, cx);
        window.press("ctrl-enter", cx);
        type_in(&workspace, "第二页", window, cx);
        window.press("ctrl-enter", cx);
        type_in(&workspace, "第三页的文字", window, cx);
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(cursor_page(&workspace, cx), (3, true));
    // As the local Word does: to the start of the page before, not of the
    // page the cursor is on, and no further back than the document's start.
    press(window, "ctrl-pageup", cx);
    assert_eq!(cursor_page(&workspace, cx), (2, true));
    press(window, "ctrl-pageup", cx);
    press(window, "ctrl-pageup", cx);
    assert_eq!(cursor_page(&workspace, cx), (1, true));
    // Forward, a selection goes too, and the last page's start is as far
    // as it goes.
    press(window, "shift-right", cx);
    press(window, "ctrl-pagedown", cx);
    assert_eq!(cursor_page(&workspace, cx), (2, true));
    press(window, "ctrl-pagedown", cx);
    press(window, "ctrl-pagedown", cx);
    assert_eq!(cursor_page(&workspace, cx), (3, true));
    press(window, "ctrl-pageup", cx);
    cx.update_window(window, |_, window, cx| type_in(&workspace, "▲", window, cx))
        .expect("window is open");
    let text = cx.update(|cx| {
        let editor = workspace.read(cx).editor.read(cx);
        editor.document().blocks()[0]
            .as_paragraph()
            .expect("a paragraph")
            .text()
    });
    assert!(
        text.contains("\u{c}▲第二页"),
        "at the page's start: {text:?}"
    );
}

#[gpui_kit::test]
async fn ctrl_pagedown_and_pageup_step_through_a_search(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "第一页", window, cx);
        window.press("ctrl-enter", cx);
        type_in(&workspace, "第二页", window, cx);
        // Searching for the selected 页 opens the bar with it.
        window.press("ctrl-home", cx);
        window.press("right", cx);
        window.press("right", cx);
        window.press("shift-right", cx);
        window.press("ctrl-f", cx);
    })
    .expect("window is open");
    settle(window, cx);
    press(window, "ctrl-pagedown", cx);
    assert_eq!(
        cursor_page(&workspace, cx),
        (2, false),
        "the 页 on page 2, selected"
    );
    press(window, "ctrl-pageup", cx);
    assert_eq!(cursor_page(&workspace, cx), (1, false));
    // With the bar closed there is no search going, and the keys page.
    press(window, "escape", cx);
    press(window, "ctrl-pagedown", cx);
    assert_eq!(cursor_page(&workspace, cx), (2, true));
    // F3 is Word's AutoText, not find next: nothing happens.
    press(window, "f3", cx);
    assert_eq!(cursor_page(&workspace, cx), (2, true));
    // Shift+F4 repeats the search, from the cursor on.
    press(window, "shift-f4", cx);
    assert_eq!(cursor_page(&workspace, cx), (2, false));
}

#[gpui_kit::test]
async fn f12_saves_as_and_ctrl_shift_s_no_longer_does(cx: &mut TestAppContext) {
    let (window, _) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| window.press("ctrl-shift-s", cx))
        .expect("window is open");
    cx.run_until_parked();
    assert!(
        !cx.did_prompt_for_new_path(),
        "Ctrl+Shift+S is Word's 应用样式, not save as"
    );
    cx.update_window(window, |_, window, cx| window.press("f12", cx))
        .expect("window is open");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path(), "F12 asks where to save");
}

#[gpui_kit::test]
async fn shift_f12_saves(cx: &mut TestAppContext) {
    let (window, _) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| window.press("shift-f12", cx))
        .expect("window is open");
    cx.run_until_parked();
    assert!(
        cx.did_prompt_for_new_path(),
        "saving a new document asks where"
    );
}

#[gpui_kit::test]
async fn ctrl_w_closes_the_window_and_asks_first_about_changes(cx: &mut TestAppContext) {
    let (window, workspace) = open(1100., cx).await;
    cx.update_window(window, |_, window, cx| {
        type_in(&workspace, "未保存", window, cx);
        window.press("ctrl-w", cx);
    })
    .expect("window is open");
    settle(window, cx);
    // Unsaved: it asks, and stays open.
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find_by_label("不保存").is_some(),
            "the question shows"
        );
    })
    .expect("window is still open");
    let (fresh, _) = open(1100., cx).await;
    cx.update_window(fresh, |_, window, cx| window.press("ctrl-w", cx))
        .expect("window is open");
    cx.run_until_parked();
    assert!(
        cx.update_window(fresh, |_, _, _| ()).is_err(),
        "an unchanged window closes"
    );
    let (other, _) = open(1100., cx).await;
    cx.update_window(other, |_, window, cx| window.press("ctrl-f4", cx))
        .expect("window is open");
    cx.run_until_parked();
    assert!(
        cx.update_window(other, |_, _, _| ()).is_err(),
        "Ctrl+F4 closes it too"
    );
}

#[gpui_kit::test]
async fn a_small_window_can_pin_its_ribbon(cx: &mut TestAppContext) {
    let (window, _) = open(580., cx).await;
    cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("ribbon-panel").is_none());
        window.press("ctrl-f1", cx);
    })
    .unwrap();
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("ribbon-panel").is_some())
    })
    .unwrap();
}
