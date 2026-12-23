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

#[gpui_kit::test]
async fn numbers_give_up_decimals_before_they_turn_to_hashes(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    let width = |book: &Entity<WorkbookWindow>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let sheet = book.read(cx).sheet_grid(cx).current_sheet();
            sheet.column_width(1)
        })
    };
    let usual = width(&book, cx);
    go_to(window, &book, "B1", cx);
    type_cell(window, "=1/3", cx);
    // A formula's value takes the room there is.
    assert_eq!(width(&book, cx), usual);
    let less = shown(&book, "B1", cx);
    assert!(less.starts_with("0.33") && less.len() < 11, "{less}");
    // A number typed in makes the column as wide as it needs.
    go_to(window, &book, "B2", cx);
    type_cell(window, "1234567.8912", cx);
    let wide = width(&book, cx);
    assert!(wide > usual);
    assert_eq!(shown(&book, "B2", cx), "1234567.891");
    assert_eq!(shown(&book, "B1", cx), "0.333333333");
    // And wider still, until someone sets its width.
    go_to(window, &book, "B3", cx);
    type_cell(window, "¥123,456,789.12", cx);
    assert!(width(&book, cx) > wide);
    act_book(window, &book, cx, |this, _, cx| {
        this.grid.update(cx, |grid, _| {
            let book = grid.delegate_mut();
            let sheet = book.sheet;
            book.edit(|tx| tx.set_column_width(sheet, 1, Some(5.0)))
                .unwrap();
        });
    });
    go_to(window, &book, "B4", cx);
    type_cell(window, "123456", cx);
    assert_eq!(width(&book, cx), 5.0);
}

#[gpui_kit::test]
async fn a_row_typed_under_a_table_goes_on_with_it(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    act_book(window, &book, cx, |book, _, cx| {
        let grid = book.grid.clone();
        let made = grid.update(cx, |grid, _| {
            grid.delegate_mut().edit(|tx| {
                let sheet = tx.workbook().active();
                for row in 2..=4 {
                    let cells = [
                        format!("2026/3/{row}"),
                        format!("¥{row}.50"),
                        "10".into(),
                        format!("=B{row}*C{row}"),
                    ];
                    for (col, text) in cells.iter().enumerate() {
                        tx.set_input(sheet, CellRef::new(row - 1, col as u32), text)?;
                    }
                }
                tx.update_style(sheet, "A2:D4".parse().unwrap(), |style| {
                    style.borders = kernova_sheet::Borders::all_thin();
                })
            })
        });
        made.unwrap();
    });
    assert_eq!(shown(&book, "D4", cx), "¥45.00");
    go_to(window, &book, "B5", cx);
    type_text(window, "5", cx);
    press(window, "tab", cx);
    assert_eq!(shown(&book, "B5", cx), "¥5.00");
    assert_eq!(shown(&book, "D5", cx), "");
    type_cell(window, "20", cx);
    assert_eq!(formula_at(&book, "D5", cx), "B5*C5");
    assert_eq!(shown(&book, "D5", cx), "¥100.00");
    assert_eq!(
        style_at(&book, "D5", cx).borders,
        kernova_sheet::Borders::all_thin()
    );
    // What came by itself goes with what was typed.
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "C5", cx), "");
    assert_eq!(shown(&book, "D5", cx), "");
    assert_eq!(style_at(&book, "D5", cx), CellStyle::default());

    // Switched off, a cell is only what is typed.
    cx.update(|cx| {
        cx.set_global(crate::state::StateStore::at(None));
        crate::state::update(cx, |state| state.typing.tables_go_on = false);
    });
    go_to(window, &book, "C5", cx);
    type_cell(window, "20", cx);
    assert_eq!(shown(&book, "D5", cx), "");
    assert_eq!(style_at(&book, "C5", cx), CellStyle::default());
}

#[gpui_kit::test]
async fn formulas_typed_show_what_they_are_made_of(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    for (a1, text, wanted) in [
        ("A1", "2026/3/1", "2026/3/1"),
        ("B1", "=A1+30", "2026/3/31"),
        ("C1", "=B1-A1", "30"),
        ("A2", "¥12.50", "¥12.50"),
        ("B2", "=SUM(A2,A2)", "¥25.00"),
        ("C2", "=B2/A2", "2"),
    ] {
        go_to(window, &book, a1, cx);
        type_cell(window, text, cx);
        assert_eq!(shown(&book, a1, cx), wanted, "{text}");
    }
}
