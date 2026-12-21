//! The ribbon, the title bar's quick commands and the status bar, driven as
//! a person drives them, and the rules behind their menus.

use super::insert::{PageNumberAt, with_page_number, without_page_numbers};
use super::layout::MARGIN_PRESETS;
use crate::workspace::{Workspace, fraction_to_zoom, zoom_to_fraction};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, MouseButton, Role, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size,
};
use kernova_document::{Alignment, HeaderFooter, PagePart, PageSetup, PageText};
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
fn page_numbers_go_in_the_header_or_footer_and_come_out_again() {
    let titled = HeaderFooter {
        header: Some(PageText::from_template("年度报告", Alignment::Left)),
        footer: Some(PageText::from_template(
            "第 {page} 页，共 {pages} 页",
            Alignment::Center,
        )),
        different_first_page: false,
    };
    let top = with_page_number(titled.clone(), PageNumberAt::Top);
    assert_eq!(
        top.header.as_ref().map(|text| text.parts.clone()),
        Some(vec![PagePart::PageNumber])
    );
    assert_eq!(
        top.header.as_ref().map(|text| text.alignment),
        Some(Alignment::Center)
    );
    assert_eq!(top.footer, titled.footer, "the footer is left alone");

    let bottom = with_page_number(HeaderFooter::default(), PageNumberAt::Bottom);
    assert!(bottom.header.is_none());
    assert_eq!(
        bottom.footer.as_ref().map(|text| text.render(3, 9)),
        Some("3".into())
    );

    // 删除页码 takes the numbers out and keeps the rest of the text.
    let removed = without_page_numbers(titled);
    assert_eq!(
        removed.header.as_ref().map(|text| text.render(1, 1)),
        Some("年度报告".into())
    );
    assert_eq!(
        removed.footer.as_ref().map(|text| text.render(2, 5)),
        Some("第  页，共 5 页".into())
    );
    // A header that showed only the number goes.
    assert!(without_page_numbers(bottom).is_empty());
}

#[::core::prelude::v1::test]
fn the_zoom_slider_has_100_per_cent_in_the_middle() {
    assert_eq!(zoom_to_fraction(100.), 0.5);
    assert_eq!(zoom_to_fraction(kernova_editor::MIN_ZOOM * 100.), 0.);
    assert_eq!(zoom_to_fraction(kernova_editor::MAX_ZOOM * 100.), 1.);
    for percent in [25., 50., 75., 100., 150., 300., 500.] {
        let back = fraction_to_zoom(zoom_to_fraction(percent));
        assert!(
            (back - percent).abs() < 0.01,
            "{percent} came back as {back}"
        );
    }
    assert!(zoom_to_fraction(60.) < zoom_to_fraction(90.));
}

// ----- In a window ----------------------------------------------------------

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
            "quick-save",
            "undo",
            "redo",
            "find",
            "zoom-out",
            "zoom-in",
            "zoom-reset",
            "connect-agents",
        ] {
            let bounds = window.find(id).bounds();
            assert!(
                bounds.right() <= width && bounds.size.width > px(0.),
                "{id} at {bounds:?}"
            );
        }
    })
    .expect("window is open");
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
    cx.update(|cx| assert!(workspace.read(cx).ribbon.collapsed));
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
    for tab in ["home", "insert", "layout", "view", "table-layout"] {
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
        assert_eq!(window.find("zoom-reset").label(), Some("缩放级别"));
        window.click("zoom-in", cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update(|cx| {
        let zoom = workspace.read(cx).editor.read(cx).zoom();
        assert!((zoom - 1.1).abs() < 0.001, "{zoom}");
        let slider = workspace.read(cx).zoom_slider.read(cx).value().start();
        assert_eq!(slider, 110.);
    });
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
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("text-color-clear").is_some());
    })
    .expect("window is open");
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
        assert!(this.ribbon.collapsed);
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
