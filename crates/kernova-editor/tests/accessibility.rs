//! What a screen reader connected to the editor's window gets.

use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};
use kernova_document::{Document, Paragraph};
use kernova_editor::Editor;
use serde_json::Value;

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

/// The nodes of the last frame's tree by their names in it, and the name of
/// the one with the keyboard focus.
fn tree(cx: &mut VisualTestContext) -> (Value, String) {
    let json = cx.update(|window, _| window.debug_a11y_tree_json());
    let mut tree: Value = serde_json::from_str(&json.unwrap_or_default()).unwrap_or_default();
    let focus = tree["gpui_focus"].as_str().unwrap_or_default().to_owned();
    (tree["nodes"].take(), focus)
}

#[gpui_kit::test]
fn the_focused_node_holds_the_text(cx: &mut TestAppContext) {
    let mut builder = Document::builder();
    builder.push(Paragraph::with_text("读出来"));
    let (editor, cx) = open(cx, builder.build());
    assert_eq!(tree(cx).0, Value::Null, "nothing is described for no one");

    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let (nodes, focus) = tree(cx);
    let child = |node: &Value| node["children"][0].as_str().map(|name| nodes[name].clone());
    let input = &nodes[&focus];
    assert_eq!(input["aria"]["role"], "MultilineTextInput");
    let paragraph = child(input).unwrap();
    assert_eq!(paragraph["aria"]["role"], "Paragraph");
    let line = child(&paragraph).unwrap();
    assert_eq!(line["aria"]["value"], "读出来\n");

    cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert("全文", window, cx)));
    cx.run_until_parked();
    let (nodes, _) = tree(cx);
    let lines = nodes.as_object().unwrap().values();
    let values: Vec<&Value> = lines.map(|node| &node["aria"]["value"]).collect();
    assert!(values.contains(&&Value::from("全文读出来\n")), "{values:?}");
}
