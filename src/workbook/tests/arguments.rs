//! 函数参数: filling in a function's arguments beside the sheet.

use super::editing::typing;
use super::*;

/// The formula the pane has made so far, what its boxes give, and what the
/// whole gives.
fn pane(
    book: &Entity<WorkbookWindow>,
    cx: &mut TestAppContext,
) -> Option<(String, Vec<String>, String)> {
    cx.update(|cx| {
        let book = book.read(cx);
        let open = book.arguments.as_ref()?;
        Some(open.so_far(&book.sheet_grid(cx).workbook, cx))
    })
}

fn formula(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> String {
    pane(book, cx).expect("the pane is open").0
}

/// Presses the mouse on a cell, moves it to another and lets go.
fn drag(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    (from, to): (&str, &str),
    cx: &mut TestAppContext,
) {
    let centre = |a1: &str, cx: &mut TestAppContext| {
        let at: CellRef = a1.parse().unwrap();
        cx.update(|cx| {
            let grid = book.read(cx).grid.read(cx);
            let bounds = grid.cell_bounds(GridCell::new(at.row, at.col));
            bounds.expect("it shows").center()
        })
    };
    let (from, to) = (centre(from, cx), centre(to, cx));
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(to, Some(MouseButton::Left), cx);
        window.pointer_up(to, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

#[gpui_kit::test]
async fn arguments_are_filled_in_and_say_what_they_give(cx: &mut TestAppContext) {
    let dir = folder("arguments", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "G2", cx);
    act_book(window, &book, cx, |book, window, cx| {
        book.insert_function("COUNTIF", window, cx)
    });
    assert_eq!(pane(&book, cx).unwrap().2, "还要填 range、criteria");
    // Cells picked with the mouse; other ones take their place.
    drag(window, &book, ("B2", "B3"), cx);
    assert_eq!(formula(&book, cx), "=COUNTIF(B2:B3)");
    assert_eq!(bar_text(&book, cx), "=COUNTIF(B2:B3)");
    drag(window, &book, ("B2", "B5"), cx);
    assert_eq!(pane(&book, cx).unwrap().2, "还要填 criteria");
    // The box has the keys again.
    press(window, "tab", cx);
    type_text(window, ">1000", cx);
    let (formula, gives, result) = pane(&book, cx).unwrap();
    assert_eq!(formula, "=COUNTIF(B2:B5,\">1000\")");
    assert_eq!(gives, ["{1200;860;640;1530}", "\">1000\""]);
    assert_eq!(result, "2");
    assert_eq!(shown(&book, "G2", cx), "");
    assert_eq!(bar_text(&book, cx), "=COUNTIF(B2:B5,\">1000\")");
    press(window, "enter", cx);
    assert!(pane(&book, cx).is_none());
    assert_eq!(formula_at(&book, "G2", cx), "COUNTIF(B2:B5,\">1000\")");
    assert_eq!(active(&book, cx), "G2".parse().unwrap());

    // fx on the formula has its arguments again, and changes them.
    press(window, "shift-f3", cx);
    let (_, gives, result) = pane(&book, cx).unwrap();
    assert_eq!((gives.len(), result.as_str()), (2, "2"));
    drag(window, &book, ("C2", "C2"), cx);
    assert_eq!(self::formula(&book, cx), "=COUNTIF(C2,\">1000\")");
    press(window, "escape", cx);
    assert_eq!(formula_at(&book, "G2", cx), "COUNTIF(B2:B5,\">1000\")");
    assert_eq!(bar_text(&book, cx), "=COUNTIF(B2:B5,\">1000\")");
    assert_eq!(active(&book, cx), "G2".parse().unwrap());
}

#[gpui_kit::test]
async fn arguments_go_on_nest_and_reach_other_sheets(cx: &mut TestAppContext) {
    let dir = folder("nested-arguments", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    let boxes = |cx: &mut TestAppContext| pane(&book, cx).unwrap().1.len();
    // In a formula being typed, after what is there.
    go_to(window, &book, "G2", cx);
    type_text(window, "=1", cx);
    act_book(window, &book, cx, |book, window, cx| {
        book.insert_function("SUM", window, cx)
    });
    assert_eq!(formula(&book, cx), "=1+SUM()");
    assert_eq!(boxes(cx), 2);
    type_text(window, "2", cx);
    press(window, "tab", cx);
    type_text(window, "3", cx);
    assert_eq!(boxes(cx), 3);
    assert_eq!(pane(&book, cx).unwrap().2, "6");
    // A function in an argument, and its own arguments.
    press(window, "tab", cx);
    act_book(window, &book, cx, |book, window, cx| {
        book.insert_function("MAX", window, cx)
    });
    assert_eq!(formula(&book, cx), "=1+SUM(2,3,MAX())");
    // Cells of another sheet.
    press(window, "ctrl-pagedown", cx);
    drag(window, &book, ("A1", "B2"), cx);
    let other = sheet_name(&book, cx);
    assert_eq!(
        formula(&book, cx),
        format!("=1+SUM(2,3,MAX({other}!A1:B2))")
    );
    click_id(window, "apply-arguments".into(), cx);
    assert_eq!(
        formula_at(&book, "G2", cx),
        format!("1+SUM(2,3,MAX({other}!A1:B2))")
    );
    // Cancelled, what was being typed is typed on.
    go_to(window, &book, "G3", cx);
    type_text(window, "=5", cx);
    act_book(window, &book, cx, |book, window, cx| {
        book.insert_function("TODAY", window, cx)
    });
    assert_eq!(formula(&book, cx), "=5+TODAY()");
    click_id(window, "cancel-arguments".into(), cx);
    assert_eq!(typing(&book, cx).as_deref(), Some("=5"));
}
