//! What editing a cell starts from, and what Enter makes of it.

use super::*;

/// The text being typed; `None` while nothing is.
pub(super) fn typing(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| {
        let edit = book.read(cx).grid.read(cx).edit();
        let edit = edit.read(cx);
        edit.is_editing().then(|| edit.text(cx).to_string())
    })
}

pub(super) fn value_at(book: &Entity<WorkbookWindow>, a1: &str, cx: &mut TestAppContext) -> Value {
    cx.update(|cx| {
        let book = book.read(cx).sheet_grid(cx);
        book.workbook.value(book.sheet, a1.parse().unwrap())
    })
}

/// Types into a cell that has a number format, and presses Enter.
fn fill(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    (a1, code, text): (&str, &'static str, &str),
    cx: &mut TestAppContext,
) {
    go_to(window, book, a1, cx);
    if code != "General" {
        act_book(window, book, cx, |book, window, cx| {
            book.restyle(window, cx, move |style| {
                style.number_format = Some(code.to_owned())
            })
        });
    }
    type_cell(window, text, cx);
}

#[gpui_kit::test]
async fn enter_on_a_cell_left_as_it_is_changes_nothing(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    let text = |text: &str| Value::Text(text.to_owned());
    let cells = [
        (
            "A1",
            "General",
            "1.23456789012345",
            "1.23456789012345",
            Value::Number(1.23456789012345),
        ),
        (
            "A2",
            "General",
            "123456789012",
            "123456789012",
            Value::Number(123456789012.0),
        ),
        ("A3", "General", "'007", "'007", text("007")),
        (
            "A4",
            "@",
            "110101199003070012",
            "110101199003070012",
            text("110101199003070012"),
        ),
        ("A5", "@", "=1+1", "=1+1", text("=1+1")),
        (
            "A6",
            "General",
            "2026/12/22",
            "2026/12/22",
            Value::Number(46378.0),
        ),
        ("A7", "0%", "15", "15%", Value::Number(0.15)),
        (
            "A8",
            "General",
            "8:30",
            "8:30:00",
            Value::Number(8.5 / 24.0),
        ),
    ];
    for (a1, code, typed, _, value) in &cells {
        fill(window, &book, (a1, code, typed), cx);
        assert_eq!(value_at(&book, a1, cx), *value, "{typed}");
    }
    for (a1, _, _, edited, value) in &cells {
        go_to(window, &book, a1, cx);
        press(window, "f2", cx);
        assert_eq!(typing(&book, cx).as_deref(), Some(*edited));
        press(window, "enter", cx);
        assert_eq!(value_at(&book, a1, cx), *value, "{a1}");
    }
    // Replacing in text that is no number leaves it text.
    go_to(window, &book, "A3", cx);
    press(window, "ctrl-h", cx);
    type_text(window, "07", cx);
    press(window, "tab", cx);
    act_book(window, &book, cx, |book, window, cx| {
        book.find
            .replacement
            .update(cx, |input, cx| input.set_value("08", window, cx));
        book.replace_one(window, cx);
    });
    assert_eq!(value_at(&book, "A3", cx), text("008"));
}
