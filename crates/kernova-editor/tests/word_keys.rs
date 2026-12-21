//! Word's keys that are not character formatting: line spacing, hanging
//! indents and zoom, and where a right-click puts the cursor.

use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext, point, px};
use kernova_document::{Document, LineSpacing, Paragraph, ParagraphProps};
use kernova_editor::Editor;

fn open(cx: &mut TestAppContext, doc: Document) -> (Entity<Editor>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        kernova_editor::init(cx);
    });
    let (editor, cx) = cx.add_window_view(|_, cx| Editor::new(doc, cx));
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    cx.run_until_parked();
    (editor, cx)
}

fn doc_of(texts: &[&str]) -> Document {
    let mut builder = Document::builder();
    for text in texts {
        builder.push(Paragraph::with_text(*text));
    }
    builder.build()
}

fn props(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> ParagraphProps {
    editor.read_with(cx, |editor, _| editor.paragraph_format())
}

#[gpui_kit::test]
fn ctrl_1_2_and_5_set_the_line_spacing(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(&["一段文字"]));
    let spacing =
        |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.formatting().line_spacing);
    cx.simulate_keystrokes("ctrl-2");
    assert_eq!(spacing(cx), LineSpacing::Multiple(2.0));
    cx.simulate_keystrokes("ctrl-5");
    assert_eq!(spacing(cx), LineSpacing::Multiple(1.5));
    cx.simulate_keystrokes("ctrl-1");
    assert_eq!(spacing(cx), LineSpacing::Multiple(1.0));
}

#[gpui_kit::test]
fn ctrl_t_hangs_the_lines_after_the_first_a_tab_stop_at_a_time(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(&["一段文字"]));
    // As the local Word does: two characters of 10.5 points, the first line
    // staying where it was.
    cx.simulate_keystrokes("ctrl-t");
    let first = props(&editor, cx);
    assert_eq!(
        (first.indent_left, first.first_line_indent),
        (Some(21.0), Some(-21.0))
    );
    cx.simulate_keystrokes("ctrl-t");
    let second = props(&editor, cx);
    assert_eq!(
        (second.indent_left, second.first_line_indent),
        (Some(42.0), Some(-42.0))
    );
    cx.simulate_keystrokes("ctrl-shift-t");
    let back = props(&editor, cx);
    assert_eq!(
        (back.indent_left, back.first_line_indent),
        (Some(21.0), Some(-21.0))
    );
    cx.simulate_keystrokes("ctrl-shift-t ctrl-shift-t");
    let out = props(&editor, cx);
    assert_eq!(
        (out.indent_left, out.first_line_indent),
        (Some(0.0), Some(0.0))
    );
}

#[gpui_kit::test]
fn ctrl_t_keeps_an_indented_first_line_where_it_is(cx: &mut TestAppContext) {
    // The local Word, from a first-line indent of 21 points: the left
    // indent passes it going in and goes back past it to the margin.
    let mut paragraph = Paragraph::with_text("首行缩进的段落");
    paragraph.props.first_line_indent = Some(21.0);
    let mut builder = Document::builder();
    builder.push(paragraph);
    let (editor, cx) = open(cx, builder.build());
    let indents = |cx: &mut VisualTestContext| {
        let props = props(&editor, cx);
        (props.indent_left, props.first_line_indent)
    };
    cx.simulate_keystrokes("ctrl-t");
    assert_eq!(indents(cx), (Some(21.0), Some(0.0)));
    cx.simulate_keystrokes("ctrl-t");
    assert_eq!(indents(cx), (Some(42.0), Some(-21.0)));
    cx.simulate_keystrokes("ctrl-shift-t ctrl-shift-t");
    assert_eq!(indents(cx), (Some(0.0), Some(21.0)));
    // At the margin there is nothing more to take back.
    cx.simulate_keystrokes("ctrl-shift-t");
    assert_eq!(indents(cx), (Some(0.0), Some(21.0)));
}

#[gpui_kit::test]
fn ctrl_t_moves_in_under_a_deep_first_line(cx: &mut TestAppContext) {
    // The local Word, from a first-line indent of 63 points: 21 and 42.
    let mut paragraph = Paragraph::with_text("一段文字");
    paragraph.props.first_line_indent = Some(63.0);
    let mut builder = Document::builder();
    builder.push(paragraph);
    let (editor, cx) = open(cx, builder.build());
    cx.simulate_keystrokes("ctrl-t");
    let props = props(&editor, cx);
    assert_eq!(
        (props.indent_left, props.first_line_indent),
        (Some(21.0), Some(42.0))
    );
}

#[gpui_kit::test]
fn zoom_keys_are_words_and_zoom_reaches_ten_per_cent(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(&["文字"]));
    let zoom = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.zoom());
    cx.simulate_keystrokes("ctrl-=");
    assert!((zoom(cx) - 1.1).abs() < 0.001);
    cx.simulate_keystrokes("ctrl-0");
    assert_eq!(zoom(cx), 1.0);
    for _ in 0..12 {
        cx.simulate_keystrokes("ctrl--");
    }
    assert!((zoom(cx) - 0.1).abs() < 0.001, "{}", zoom(cx));
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_zoom(9.0, cx)));
    assert_eq!(zoom(cx), 5.0);
}

#[gpui_kit::test]
fn a_right_click_off_the_selection_moves_the_cursor_and_on_it_keeps_it(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, doc_of(&["First paragraph", "Second paragraph"]));
    // The second paragraph's first line: below the first, at the left margin.
    let at = cx.update(|window, _| {
        let width = window.viewport_size().width;
        let page = px(210.0 * 96.0 / 25.4);
        let left = ((width - page) / 2.).max(px(24.)) + px(89.85 * 96.0 / 72.0);
        point(left + px(4.), px(24.) + px(96.) + px(30.))
    });
    cx.simulate_keystrokes("ctrl-home shift-end");
    let selected = editor.read_with(cx, |e, _| e.selection());
    assert!(!selected.is_collapsed());
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.context_click(at, window, cx)));
    let moved = editor.read_with(cx, |e, _| e.selection());
    assert!(moved.is_collapsed(), "the click was off the selection");
    assert_ne!(
        moved.head.block, selected.head.block,
        "the cursor went to the second paragraph"
    );

    cx.simulate_keystrokes("ctrl-a");
    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.context_click(at, window, cx)));
    assert!(
        !editor.read_with(cx, |e, _| e.selection()).is_collapsed(),
        "on it, it stays"
    );
}
