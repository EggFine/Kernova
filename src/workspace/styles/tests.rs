//! The pane and the dialog, driven as a person drives them, and what they
//! say and list.

use super::super::Workspace;
use super::super::ribbon::tests::{open, press, settle};
use super::describe::{describe, new_name, taken_by};
use super::list::{Listed, StylePaneLook, rows};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, Window};
use kernova_document::{
    Alignment, Color, Document, LineSpacing, Paragraph, Style, StyleId, StyleKind, StyleListing,
};
use kernova_editor::Editor;
use std::collections::BTreeSet;

fn act(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut Window, &mut gpui_kit::App),
) {
    cx.update_window(window, |_, window, cx| f(window, cx))
        .expect("window is open");
    settle(window, cx);
}

fn editor(workspace: &Entity<Workspace>, cx: &impl AppContext) -> Entity<Editor> {
    cx.read_entity(workspace, |workspace, _| workspace.editor.clone())
}

/// Two headings and the text under them, with the pane open.
async fn with_pane(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Workspace>) {
    let (window, workspace) = open(1300., cx).await;
    let mut builder = Document::builder();
    for (text, style) in [
        ("第一章", StyleId::heading(1)),
        ("正文一", StyleId::NORMAL),
        ("第二章", StyleId::heading(1)),
    ] {
        builder.push(Paragraph::with_text(text).with_style(style));
    }
    let doc = builder.build();
    editor(&workspace, cx).update(cx, |editor, cx| editor.set_document(doc, cx));
    settle(window, cx);
    act(window, cx, |window, cx| {
        workspace.update(cx, |workspace, cx| workspace.show_styles(true, window, cx))
    });
    (window, workspace)
}

/// The style of each paragraph.
fn styles(workspace: &Entity<Workspace>, cx: &TestAppContext) -> Vec<String> {
    let editor = editor(workspace, cx);
    cx.read(|cx| {
        let paragraphs = editor.read(cx).document().paragraphs();
        paragraphs
            .map(|(_, paragraph)| paragraph.style.as_str().to_owned())
            .collect()
    })
}

fn style(workspace: &Entity<Workspace>, id: &str, cx: &TestAppContext) -> Option<Style> {
    let editor = editor(workspace, cx);
    let id = StyleId::new(id);
    cx.read(|cx| editor.read(cx).document().styles().get(&id).cloned())
}

#[gpui_kit::test]
async fn the_pane_gives_the_selection_a_style_and_goes_with_its_keys(cx: &mut TestAppContext) {
    let (window, workspace) = with_pane(cx).await;
    press(window, "down", cx);
    act(window, cx, |window, cx| window.click("style-Quote", cx));
    assert_eq!(styles(&workspace, cx), ["Heading1", "Quote", "Heading1"]);
    // The focus is in the text again.
    press(window, "ctrl-z", cx);
    assert_eq!(styles(&workspace, cx), ["Heading1", "Normal", "Heading1"]);
    // Its keys go into it, and close it from there.
    press(window, "ctrl-alt-shift-s", cx);
    press(window, "ctrl-alt-shift-s", cx);
    act(window, cx, |window, _| {
        assert!(window.try_find("style-Quote").is_none());
    });
}

#[gpui_kit::test]
async fn the_arrow_keys_walk_the_list_and_enter_gives_the_style(cx: &mut TestAppContext) {
    let (window, workspace) = with_pane(cx).await;
    // From the row of the style at the cursor.
    press(window, "ctrl-alt-shift-s", cx);
    press(window, "down", cx);
    press(window, "enter", cx);
    assert_eq!(styles(&workspace, cx), ["Heading2", "Normal", "Heading1"]);
    // Escape leads back to the text without changing it.
    press(window, "ctrl-alt-shift-s", cx);
    press(window, "end", cx);
    press(window, "escape", cx);
    press(window, "down", cx);
    let formatting = cx.read(|cx| workspace.read(cx).editor.read(cx).formatting());
    assert_eq!(formatting.style, StyleId::NORMAL);
}

#[gpui_kit::test]
async fn a_style_that_is_changed_changes_all_its_text(cx: &mut TestAppContext) {
    let (window, workspace) = with_pane(cx).await;
    let id = StyleId::heading(1);
    act(window, cx, |window, cx| {
        workspace.update(cx, |workspace, cx| workspace.modify_style(&id, window, cx));
    });
    // Its name is Word's and stays.
    act(window, cx, |window, cx| {
        assert!(window.try_find("style-name").is_some());
        window.click("font-underline", cx);
    });
    act(window, cx, |window, cx| window.click("apply-style", cx));
    let heading = style(&workspace, "Heading1", cx).unwrap();
    assert_eq!(heading.run.underline, Some(true));
    // What it said before stays, and nothing else is said.
    let before = kernova_document::Styles::builtin();
    let mut expected = before.get(&id).unwrap().clone();
    expected.run.underline = Some(true);
    assert_eq!(heading, expected);
    press(window, "ctrl-z", cx);
    let heading = style(&workspace, "Heading1", cx).unwrap();
    assert_eq!(heading.run.underline, None);
}

#[gpui_kit::test]
async fn a_new_style_needs_a_name_that_is_free(cx: &mut TestAppContext) {
    let (window, workspace) = with_pane(cx).await;
    act(window, cx, |window, cx| window.click("new-style", cx));
    act(window, cx, |window, cx| {
        window.press("ctrl-a", cx);
        window.input("标题 2", cx);
    });
    act(window, cx, |window, cx| window.click("apply-style", cx));
    act(window, cx, |window, _| {
        assert!(
            window.try_find("style-error").is_some(),
            "the name is taken"
        );
    });
    act(window, cx, |window, cx| {
        window.press("ctrl-a", cx);
        window.input("章名", cx);
        window.click("font-strikethrough", cx);
    });
    act(window, cx, |window, cx| window.click("apply-style", cx));
    let made = style(&workspace, "Style1", cx).expect("the style is there");
    assert_eq!(made.name, "章名");
    assert_eq!(made.based_on, Some(StyleId::heading(1)));
    assert_eq!(made.run.strikethrough, Some(true));
    assert_eq!(made.run.bold, None, "that is the heading's");
    assert_eq!(styles(&workspace, cx), ["Style1", "Normal", "Heading1"]);
    // It is in the pane, marked as the one at the cursor.
    act(window, cx, |window, _| {
        assert!(window.try_find("style-Style1").is_some());
    });
}

fn doc() -> Document {
    Document::builder().build()
}

#[test]
fn styles_are_said_in_words() {
    let doc = doc();
    let mut style = Style::paragraph(StyleId::new("x"), "章名");
    assert_eq!(describe(&doc, &style), "和“正文”一样");
    style.run.font_family_east_asia = Some("黑体".into());
    style.run.font_size = Some(18.);
    style.run.bold = Some(true);
    style.run.italic = Some(false);
    style.run.color = Some(Color::rgb(0xC0, 0, 0));
    style.paragraph.alignment = Some(Alignment::Center);
    style.paragraph.first_line_indent = Some(36.);
    style.paragraph.space_before = Some(12.);
    style.paragraph.line_spacing = Some(LineSpacing::Multiple(1.5));
    style.paragraph.keep_with_next = Some(true);
    assert_eq!(
        describe(&doc, &style),
        "基于“正文”：中文 黑体，18 磅，加粗，不倾斜，字体颜色 深红，居中，首行缩进 2 字符，段前 12 磅，1.5 倍行距，与下段同页"
    );
    let normal = doc.styles().get(&StyleId::NORMAL).unwrap();
    assert!(describe(&doc, normal).starts_with("10.5 磅"));
}

#[test]
fn a_hanging_indent_is_said_as_the_dialog_shows_it() {
    let mut style = Style::paragraph(StyleId::new("x"), "x");
    style.run.font_size = Some(10.);
    style.paragraph.indent_left = Some(20.);
    style.paragraph.first_line_indent = Some(-20.);
    assert_eq!(
        describe(&doc(), &style),
        "基于“正文”：10 磅，左缩进 0 字符，悬挂缩进 2 字符"
    );
}

#[test]
fn names_are_taken_on_screen_and_in_the_file() {
    let doc = doc();
    let heading = StyleId::heading(1);
    for name in ["标题 1", "heading 1", " Heading 1 "] {
        assert_eq!(taken_by(&doc, name, None), Some(heading.clone()), "{name}");
        assert_eq!(taken_by(&doc, name, Some(&heading)), None);
    }
    assert_eq!(taken_by(&doc, "章名", None), None);
    assert_eq!(new_name(&doc), "样式 1");
}

#[test]
fn the_pane_lists_what_it_is_asked_for() {
    let mut builder = Document::builder();
    let mut add = |id: &str, listing: StyleListing| {
        let mut style = Style::paragraph(StyleId::new(id), id);
        style.listing = Some(listing);
        builder.styles.insert(style);
    };
    let hidden = StyleListing {
        priority: 99,
        hidden: true,
        ..StyleListing::default()
    };
    add("Hidden", hidden);
    add(
        "UntilUsed",
        StyleListing {
            until_used: true,
            ..hidden
        },
    );
    add(
        "First",
        StyleListing {
            quick: true,
            priority: 1,
            ..StyleListing::default()
        },
    );
    let doc = builder.build();
    let used: BTreeSet<StyleId> = [StyleId::new("UntilUsed"), StyleId::NORMAL].into();
    let list = |listed: Listed, by_name: bool, used: &BTreeSet<StyleId>, at: &[StyleId]| {
        let look = StylePaneLook {
            listed,
            by_name,
            ..StylePaneLook::default()
        };
        let rows = rows(&doc, look, used, at);
        rows.into_iter()
            .map(|row| row.id.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    let none = BTreeSet::new();
    let recommended = list(Listed::Recommended, false, &none, &[]);
    assert_eq!(recommended[..2], ["Normal", "First"]);
    assert!(
        !recommended
            .iter()
            .any(|id| id == "Hidden" || id == "UntilUsed")
    );
    let recommended = list(Listed::Recommended, false, &used, &[]);
    assert!(recommended.iter().any(|id| id == "UntilUsed"));
    // The style at the cursor is there whatever it is.
    let at = [StyleId::new("Hidden")];
    let in_use = list(Listed::InUse, false, &used, &at);
    assert_eq!(in_use, ["Normal", "Hidden", "UntilUsed"]);
    let all = list(Listed::All, true, &none, &[]);
    assert_eq!(all.len(), doc.styles().len());
    let headings: Vec<_> = all.iter().filter(|id| id.starts_with("Heading")).collect();
    assert_eq!(headings[..2], ["Heading1", "Heading2"]);
    let kinds: BTreeSet<_> = (doc.styles().iter())
        .map(|style| style.kind == StyleKind::Character)
        .collect();
    assert_eq!(kinds.len(), 2, "both kinds are listed");
}

#[gpui_kit::test]
async fn of_a_long_list_only_the_rows_in_sight_are_drawn(cx: &mut TestAppContext) {
    let (window, workspace) = open(1300., cx).await;
    let mut builder = Document::builder();
    for n in 0..200 {
        let id = StyleId::new(format!("S{n}"));
        builder
            .styles
            .insert(Style::paragraph(id.clone(), format!("样式 {n}")));
        builder.push(Paragraph::with_text("正文").with_style(id));
    }
    let doc = builder.build();
    editor(&workspace, cx).update(cx, |editor, cx| editor.set_document(doc, cx));
    act(window, cx, |window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.show_styles(true, window, cx);
        });
    });
    let pane = cx.read(|cx| workspace.read(cx).style_pane.clone()).unwrap();
    act(window, cx, |_, cx| {
        pane.update(cx, |pane, cx| {
            pane.change_look(|look| look.listed = Listed::InUse, cx)
        })
    });
    let shows = |name: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.try_find(name).is_some())
            .unwrap()
    };
    assert!(shows("style-S0", cx) && !shows("style-S199", cx));
    // The keys go through all of it.
    press(window, "ctrl-alt-shift-s", cx);
    press(window, "end", cx);
    let scrolled = |last: bool, cx: &mut TestAppContext| {
        (0..60).any(|_| {
            settle(window, cx);
            shows("style-S199", cx) == last && shows("style-S0", cx) != last
        })
    };
    assert!(scrolled(true, cx));
    // They still do once their row is scrolled out of sight.
    act(window, cx, |_, cx| {
        pane.update(cx, |pane, cx| {
            pane.scroll.scroll_to_top();
            cx.notify();
        })
    });
    assert!(scrolled(false, cx));
    press(window, "up", cx);
    press(window, "enter", cx);
    assert_eq!(styles(&workspace, cx)[0], "S198");
}
