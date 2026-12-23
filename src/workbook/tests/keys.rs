//! Excel's keys.

use super::editing::{typing, value_at};
use super::*;

#[gpui_kit::test]
async fn f4_changes_the_reference_typed_or_pointed_at(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "D1", cx);
    type_text(window, "=A1", cx);
    let mut seen = Vec::new();
    for _ in 0..4 {
        press(window, "f4", cx);
        seen.push(typing(&book, cx).unwrap());
    }
    assert_eq!(seen, ["=$A$1", "=A$1", "=$A1", "=A1"]);
    // Of a range typed, the end at the caret.
    type_text(window, ":B2", cx);
    press(window, "f4", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("=A1:$B$2"));
    press(window, "escape", cx);
    // Of a range pointed at, both, however often.
    type_text(window, "=SUM(", cx);
    press(window, "left shift-left shift-down", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("=SUM(B1:C2"));
    press(window, "f4", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("=SUM($B$1:$C$2"));
    press(window, "f4", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("=SUM(B$1:C$2"));
    type_text(window, ")", cx);
    press(window, "enter", cx);
    assert_eq!(formula_at(&book, "D1", cx), "SUM(B$1:C$2)");
}

#[gpui_kit::test]
async fn f4_and_ctrl_y_repeat_the_last_command(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "A1", cx);
    press(window, "ctrl-b", cx);
    go_to(window, &book, "B2:C3", cx);
    press(window, "f4", cx);
    assert!(style_at(&book, "C3", cx).bold);
    go_to(window, &book, "D4", cx);
    press(window, "ctrl-y", cx);
    assert!(style_at(&book, "D4", cx).bold);
    // Undone, Ctrl+Y brings it back and F4 has nothing to repeat.
    press(window, "ctrl-z", cx);
    go_to(window, &book, "E5", cx);
    press(window, "f4", cx);
    assert!(!style_at(&book, "E5", cx).bold);
    press(window, "ctrl-y", cx);
    assert!(style_at(&book, "D4", cx).bold);
    assert!(!style_at(&book, "E5", cx).bold);
    // Typing in between is what was done last.
    go_to(window, &book, "E5", cx);
    type_cell(window, "1", cx);
    press(window, "f4", cx);
    assert!(!style_at(&book, "E6", cx).bold);
}

#[gpui_kit::test]
async fn keys_type_the_date_the_time_and_the_cell_above(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    kernova_sheet::formula::fix_clock(Some(46378.645833333336));
    go_to(window, &book, "A1", cx);
    press(window, "ctrl-; enter", cx);
    assert_eq!(value_at(&book, "A1", cx), Value::Number(46378.0));
    press(window, "ctrl-: enter", cx);
    assert_eq!(shown(&book, "A2", cx), "15:30");
    // In what is being typed, at the caret.
    type_text(window, "截至 ", cx);
    press(window, "ctrl-; enter", cx);
    assert_eq!(shown(&book, "A3", cx), "截至 2026/12/22");
    kernova_sheet::formula::fix_clock(None);

    go_to(window, &book, "C1", cx);
    type_cell(window, "=A1+1", cx);
    press(window, "ctrl-' enter", cx);
    assert_eq!(formula_at(&book, "C2", cx), "A1+1");
    press(window, "ctrl-shift-' enter", cx);
    assert_eq!(value_at(&book, "C3", cx), Value::Number(46379.0));
    // Nothing is above the first row.
    go_to(window, &book, "D1", cx);
    press(window, "ctrl-'", cx);
    assert_eq!(typing(&book, cx), None);

    type_text(window, "=date", cx);
    press(window, "ctrl-shift-a", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("=date(year,month,day)"));
}

#[gpui_kit::test]
async fn f9_works_out_what_is_selected_of_a_formula(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    for (a1, text) in [("A1", "2"), ("A2", "苹果"), ("A3", "4")] {
        go_to(window, &book, a1, cx);
        type_cell(window, text, cx);
    }
    go_to(window, &book, "C1", cx);
    type_text(window, "=A1*3+A3", cx);
    // The last reference, then all of it.
    press(window, "shift-left shift-left", cx);
    press(window, "f9", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("=A1*3+4"));
    press(window, "f9", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("10"));
    press(window, "escape", cx);
    type_text(window, "=A1:A3", cx);
    press(window, "f9", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("={2;\"苹果\";4}"));
    press(window, "enter", cx);
    assert_eq!(shown(&book, "C2", cx), "苹果");
}

#[gpui_kit::test]
async fn keys_go_through_the_sheets_and_add_one(cx: &mut TestAppContext) {
    let dir = folder("sheet-keys", cx);
    let path = write_sample(&dir, "报表.xlsx", WorkbookFormat::Xlsx);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    let first = sheet_name(&book, cx);
    press(window, "ctrl-pageup", cx);
    assert_eq!(sheet_name(&book, cx), first);
    // What is being typed is kept.
    go_to(window, &book, "H9", cx);
    type_text(window, "没按回车", cx);
    press(window, "ctrl-pagedown", cx);
    let second = sheet_name(&book, cx);
    assert_ne!(second, first);
    press(window, "ctrl-pagedown", cx);
    assert_eq!(sheet_name(&book, cx), second);
    press(window, "shift-f11", cx);
    let added = sheet_name(&book, cx);
    press(window, "ctrl-pageup", cx);
    assert_eq!(sheet_name(&book, cx), first);
    assert_eq!(shown(&book, "H9", cx), "没按回车");
    press(window, "ctrl-pagedown", cx);
    assert_eq!(sheet_name(&book, cx), added);
}

#[gpui_kit::test]
async fn keys_set_number_formats_borders_and_the_zoom(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "A1", cx);
    type_cell(window, "-1234.5", cx);
    go_to(window, &book, "A1", cx);
    // As each system gives the keys, with Shift or with the sign.
    for (key, code) in [
        ("ctrl-!", Some("#,##0.00")),
        ("ctrl-shift-5", Some("0%")),
        ("ctrl-^", Some("0.00E+00")),
        ("ctrl-#", Some("d-mmm-yy")),
        ("ctrl-shift-2", Some("h:mm AM/PM")),
        ("ctrl-$", Some("¥#,##0.00;[Red]¥-#,##0.00")),
        ("ctrl-~", None),
    ] {
        press(window, key, cx);
        let style = style_at(&book, "A1", cx);
        assert_eq!(style.number_format.as_deref(), code, "{key}");
    }
    press(window, "ctrl-&", cx);
    assert!(style_at(&book, "A1", cx).borders.top.is_some());
    press(window, "ctrl-shift--", cx);
    assert!(style_at(&book, "A1", cx).borders.top.is_none());
    press(window, "ctrl-2 ctrl-3 ctrl-4", cx);
    let style = style_at(&book, "A1", cx);
    assert!(style.bold && style.italic && style.underline);
    press(window, "ctrl-shift-u", cx);
    assert!(cx.update(|cx| book.read(cx).bar_expanded));
    let before = super::zoom(&book, cx);
    press(window, "ctrl-alt-=", cx);
    assert_eq!(super::zoom(&book, cx), before + 15.);
    press(window, "ctrl-alt--", cx);
    assert_eq!(super::zoom(&book, cx), before);
}

#[gpui_kit::test]
async fn ctrl_a_selects_the_region_and_then_the_sheet(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    for (a1, text) in [("B2", "1"), ("C3", "2"), ("B4", "3"), ("F9", "4")] {
        go_to(window, &book, a1, cx);
        type_cell(window, text, cx);
    }
    go_to(window, &book, "C3", cx);
    press(window, "ctrl-a", cx);
    assert_eq!(selected(&book, cx), range("B2:C4"));
    assert_eq!(active(&book, cx), "C3".parse().unwrap());
    press(window, "ctrl-a", cx);
    assert_eq!(selected(&book, cx), range("A1:XFD1048576"));
    go_to(window, &book, "B2", cx);
    press(window, "ctrl-shift-8", cx);
    assert_eq!(selected(&book, cx), range("B2:C4"));
    // Alone, there is no region.
    go_to(window, &book, "H20", cx);
    press(window, "ctrl-a", cx);
    assert_eq!(selected(&book, cx), range("A1:XFD1048576"));
    // While typing, it is the text's.
    go_to(window, &book, "B2", cx);
    press(window, "f2 ctrl-a", cx);
    type_text(window, "9", cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("9"));
    // Rows hidden and shown again, with either way of giving the key.
    press(window, "escape", cx);
    go_to(window, &book, "A2:A4", cx);
    press(window, "ctrl-9 ctrl-(", cx);
    let height = cx.update(|cx| {
        let book = book.read(cx).sheet_grid(cx);
        book.current_sheet().props().rows.get(&2).copied()
    });
    assert_eq!(height, None);
}
