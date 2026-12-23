//! The menu of a sheet's tab.

use super::*;
use kernova_sheet::SheetId;

/// The sheets as their tabs stand, the hidden ones in brackets.
fn tabs(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        let book = book.read(cx).sheet_grid(cx);
        let name = |sheet: &kernova_sheet::Sheet| match sheet.hidden() {
            true => format!("[{}]", sheet.name()),
            false => sheet.name().to_owned(),
        };
        book.workbook.sheets().iter().map(name).collect()
    })
}

fn choose(window: AnyWindowHandle, tab: &str, item: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find_by_label(tab).bounds().center();
        window.pointer_down(at, MouseButton::Right, cx);
        window.pointer_up(at, MouseButton::Right, cx);
    })
    .expect("window is open");
    settle(window, cx);
    click_menu_item(window, item, cx);
}

#[gpui_kit::test]
async fn sheets_are_copied_moved_hidden_and_deleted_from_their_tabs(cx: &mut TestAppContext) {
    let dir = folder("sheet-menu", cx);
    let path = write_sample(&dir, "报表.xlsx", WorkbookFormat::Xlsx);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    let [first, second] = &tabs(&book, cx)[..] else {
        panic!("two sheets")
    };
    let (first, second) = (first.as_str(), second.as_str());

    // A copy goes where it is asked to and is shown.
    choose(window, first, "移动或复制…", cx);
    click_id(window, "place-copy".into(), cx);
    click_id(window, "apply-place".into(), cx);
    let copy = format!("{first} (2)");
    assert_eq!(tabs(&book, cx), [&copy, first, second]);
    assert_eq!(sheet_name(&book, cx), copy);
    assert_eq!(shown(&book, "A2", cx), "苹果");

    // Moved to the end.
    act_book(window, &book, cx, |book, window, cx| {
        let sheet = book.sheet_grid(cx).sheet;
        book.move_or_copy(sheet, None, false, window, cx);
    });
    assert_eq!(tabs(&book, cx), [first, second, &copy]);
    assert_eq!(sheet_name(&book, cx), copy);

    // Hidden, the sheet before it that is shown comes up.
    choose(window, &copy, "隐藏", cx);
    assert_eq!(tabs(&book, cx), [first, second, &format!("[{copy}]")]);
    assert_ne!(sheet_name(&book, cx), copy);
    choose(window, first, "取消隐藏…", cx);
    click_id(window, "apply-unhide".into(), cx);
    assert_eq!(tabs(&book, cx), [first, second, &copy]);
    assert_eq!(sheet_name(&book, cx), copy);

    // Deleting another sheet leaves this one shown.
    choose(window, first, "删除", cx);
    assert_eq!(tabs(&book, cx), [second, &copy]);
    assert_eq!(sheet_name(&book, cx), copy);
    choose(window, &copy, "删除", cx);
    assert_eq!(tabs(&book, cx), [second]);
    assert_eq!(sheet_name(&book, cx), second);
    // The last one stays.
    choose(window, second, "删除", cx);
    assert_eq!(tabs(&book, cx), [second]);
    press(window, "ctrl-z", cx);
    assert_eq!(tabs(&book, cx), [second, &copy]);
    press(window, "ctrl-z", cx);
    assert_eq!(tabs(&book, cx), [first, second, &copy]);

    choose(window, second, "插入工作表", cx);
    assert_eq!(tabs(&book, cx), [first, "Sheet1", second, &copy]);
    assert_eq!(sheet_name(&book, cx), "Sheet1");
}

#[gpui_kit::test]
async fn a_tab_takes_a_colour_of_the_theme(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    let colour = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let book = book.read(cx).sheet_grid(cx);
            let sheet: SheetId = book.sheet;
            book.workbook.sheet(sheet).unwrap().props().tab_color
        })
    };
    choose(window, "Sheet1", "工作表标签颜色…", cx);
    click_label(window, "着色 1", cx);
    let picked = colour(cx)
        .expect("a colour")
        .theme_color()
        .expect("a theme's");
    assert_eq!(picked.slot, kernova_sheet::ThemeSlot::Accent1);
    choose(window, "Sheet1", "工作表标签颜色…", cx);
    click_label(window, "无颜色", cx);
    assert_eq!(colour(cx), None);
}
