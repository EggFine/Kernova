//! Digits kept as text: typed, pointed out and made numbers.

use super::*;

#[gpui_kit::test]
async fn long_digits_stay_whole_until_they_are_made_a_number(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "B2", cx);
    type_cell(window, "110101199003071234", cx);
    assert_eq!(shown(&book, "B2", cx), "110101199003071234");
    let button =
        |window, cx: &mut TestAppContext| has_label(window, "以文本形式存储，免得丢位数", cx);
    // The cell below is the active one now.
    assert!(!button(window, cx));
    go_to(window, &book, "B2", cx);
    assert!(button(window, cx));
    click_id(window, "digits-as-text".into(), cx);
    click_menu_item(window, "转换为数字, 数字只有前 15 位，后面的会变成 0", cx);
    // Fifteen digits, of which the column has room for a few.
    let short = shown(&book, "B2", cx);
    assert!(short.ends_with("E+17"), "{short}");
    assert!(!button(window, cx));
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "B2", cx), "110101199003071234");
    // As 文本 there is nothing to say.
    click_id(window, "digits-as-text".into(), cx);
    click_menu_item(window, "设为文本格式, 不再提示", cx);
    assert_eq!(shown(&book, "B2", cx), "110101199003071234");
    assert!(!button(window, cx));
}
