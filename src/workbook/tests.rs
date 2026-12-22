//! The workbook window, driven as a person drives it: opening a workbook
//! and seeing its cells, typing into them, undo and redo, the sheet tabs,
//! saving in each format, and the question about unsaved changes.

use super::{WorkbookWindow, grid::SheetGrid};
use crate::workspace::Workspace;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, MouseButton, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size,
};
use kernova_format::WorkbookFormat;
use kernova_sheet::{CellRange, CellRef, CellStyle, Color, Origin, Value, Workbook};
use neo_look::{Look, Motion};
use neo_ui::grid::{GridCell, GridDelegate as _};
use std::path::{Path, PathBuf};

thread_local! {
    /// The workbook windows opened on this thread, newest last.
    pub(super) static OPENED: std::cell::RefCell<Vec<gpui_kit::WeakEntity<WorkbookWindow>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The workbook the tests and the screenshots show: a sales table with a
/// bold, filled header, Chinese names, numbers and formulas, and a second
/// sheet that refers to the first.
pub(crate) fn sample() -> Workbook {
    let mut workbook = Workbook::new();
    let sales = workbook.sheets()[0].id();
    workbook
        .edit(Origin::User, |tx| {
            tx.rename_sheet(sales, "销售")?;
            let rows: [[&str; 5]; 6] = [
                ["产品", "一月", "二月", "三月", "合计"],
                ["苹果", "1200", "1350", "1480", "=SUM(B2:D2)"],
                ["香蕉", "860", "920", "1010", "=SUM(B3:D3)"],
                ["橙子", "640", "700", "655", "=SUM(B4:D4)"],
                ["葡萄", "1530", "1490", "1620", "=SUM(B5:D5)"],
                [
                    "总计",
                    "=SUM(B2:B5)",
                    "=SUM(C2:C5)",
                    "=SUM(D2:D5)",
                    "=SUM(E2:E5)",
                ],
            ];
            for (r, row) in rows.iter().enumerate() {
                for (c, text) in row.iter().enumerate() {
                    tx.set_input(sales, CellRef::new(r as u32, c as u32), text)?;
                }
            }
            tx.set_input(sales, CellRef::new(7, 0), "增长率")?;
            tx.set_input(sales, CellRef::new(7, 1), "=D6/B6-1")?;
            tx.set_input(sales, CellRef::new(8, 0), "除以零")?;
            tx.set_input(sales, CellRef::new(8, 1), "=B6/0")?;
            let header = CellStyle {
                bold: true,
                fill: Some(Color::rgb(0xDD, 0xEB, 0xF7)),
                borders: kernova_sheet::Borders::all_thin(),
                ..CellStyle::default()
            };
            tx.set_style(sales, range("A1:E1"), header)?;
            let total = CellStyle {
                bold: true,
                fill: Some(Color::rgb(0xFF, 0xF2, 0xCC)),
                ..CellStyle::default()
            };
            tx.set_style(sales, range("A6:E6"), total)?;
            let percent = CellStyle::default().with_format("0.0%");
            tx.set_style(sales, range("B8"), percent)?;
            let red = CellStyle {
                color: Some(Color::rgb(0xC0, 0x00, 0x00)),
                italic: true,
                ..CellStyle::default()
            };
            tx.set_style(sales, range("A9"), red)?;
            tx.set_column_width(sales, 0, Some(12.0))?;
            tx.freeze(sales, Some(CellRef::new(1, 0)))?;
            let summary = tx.add_sheet(Some("汇总"), None)?;
            tx.set_input(summary, CellRef::new(0, 0), "全年销售额")?;
            tx.set_input(summary, CellRef::new(0, 1), "=销售!E6")?;
            tx.set_active(sales)?;
            Ok(())
        })
        .expect("make the sample");
    workbook
}

fn range(a1: &str) -> CellRange {
    a1.parse::<CellRange>()
        .or_else(|_| a1.parse::<CellRef>().map(CellRange::cell))
        .expect("a range")
}

/// A folder of its own for a test's files, with a list of recent files of
/// its own, so that the user's is never touched.
fn folder(tag: &str, cx: &mut TestAppContext) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-workbook-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let store = crate::state::StateStore::at(Some(dir.join("state.json")));
    cx.update(|cx| cx.set_global(store));
    dir
}

fn settle(window: AnyWindowHandle, cx: &mut TestAppContext) {
    for _ in 0..6 {
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("window is open");
        cx.run_until_parked();
    }
}

fn press(window: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.press(keys, cx))
        .expect("window is open");
    settle(window, cx);
}

fn click_label(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find_by_label(label).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

/// A button of the question the window asks.
fn answer(index: u64) -> gpui_kit::ElementId {
    gpui_kit::ElementId::NamedInteger("question-answer".into(), index)
}

fn click_id(window: AnyWindowHandle, id: gpui_kit::ElementId, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find(id).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        neo_i18n::set_locale("zh-CN");
        neo_look::choose(Look::default().with_motion(Motion::Off), cx);
        kernova_editor::init(cx);
        crate::workspace::bind_keys(cx);
        super::bind_keys(cx);
    });
}

fn options() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(1100.), px(760.)),
        ))),
        ..Default::default()
    }
}

/// A workbook window, set up as the app sets one up.
async fn open_book(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<WorkbookWindow>) {
    init(cx);
    let (window, book) = cx
        .update(|cx| {
            gpui_kit::open_window(options(), cx, |window, cx| {
                cx.new(|cx| WorkbookWindow::new(window, cx))
            })
        })
        .await
        .expect("open test window");
    settle(window, cx);
    (window, book)
}

/// Opens `path` into the window and waits for it.
fn load(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    path: PathBuf,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |book, cx| book.load(path, window, cx))
    })
    .expect("window is open");
    settle(window, cx);
}

/// What a cell of the sheet shown shows.
fn shown(book: &Entity<WorkbookWindow>, a1: &str, cx: &mut TestAppContext) -> String {
    let at: CellRef = a1.parse().expect("address");
    cx.update(|cx| {
        let grid = book.read(cx).grid.read(cx);
        grid.delegate()
            .cell(GridCell::new(at.row, at.col), cx)
            .map(|view| view.text.to_string())
            .unwrap_or_default()
    })
}

fn sheet_name(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .name()
            .to_owned()
    })
}

fn modified(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| book.read(cx).is_modified(cx))
}

/// Selects cells as the name box does, then gives the grid the focus.
fn go_to(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    a1: &str,
    cx: &mut TestAppContext,
) {
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |book, cx| {
            book.go_to(a1, cx).expect("a cell");
            book.focus_grid(window, cx);
        })
    })
    .expect("window is open");
    settle(window, cx);
}

/// Types into the active cell and presses Enter.
fn type_cell(window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .expect("window is open");
    settle(window, cx);
    press(window, "enter", cx);
}

fn write_sample(dir: &Path, name: &str, format: WorkbookFormat) -> PathBuf {
    let path = dir.join(name);
    kernova_format::workbook::save(&path, format, &sample()).expect("save the sample");
    path
}

#[gpui_kit::test]
async fn a_workbook_opens_with_its_cells_sheets_and_shape(cx: &mut TestAppContext) {
    let dir = folder("open", cx);
    let path = write_sample(&dir, "报表.xlsx", WorkbookFormat::Xlsx);
    let (window, book) = open_book(cx).await;
    load(window, &book, path.clone(), cx);
    assert_eq!(sheet_name(&book, cx), "销售");
    assert_eq!(shown(&book, "A2", cx), "苹果");
    assert_eq!(shown(&book, "E2", cx), "4030");
    assert_eq!(shown(&book, "E6", cx), "13455");
    assert_eq!(shown(&book, "B8", cx), "12.6%");
    assert_eq!(shown(&book, "B9", cx), "#DIV/0!");
    cx.update(|cx| {
        let this = book.read(cx);
        let grid = this.grid.read(cx);
        // The header bold on its fill, the first column wider, the first
        // row frozen.
        let header = grid
            .delegate()
            .cell(GridCell::new(0, 0), cx)
            .and_then(|view| view.look)
            .expect("a look");
        assert!(header.bold);
        assert!(header.fill.is_some());
        assert_eq!(grid.frozen(), (1, 0));
        assert_eq!(grid.columns().size(0), 89.);
        assert_eq!(grid.columns().size(1), 64.);
        assert_eq!(this.display_name(), "报表.xlsx");
        assert!(!this.is_modified(cx));
        // Listed with the documents used lately.
        assert_eq!(
            crate::state::current(cx).recent.paths().first(),
            Some(&path)
        );
    });
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("sheet-area").is_some());
        assert!(window.try_find_by_label("销售").is_some());
        assert!(window.try_find_by_label("汇总").is_some());
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn typing_recalculates_and_undo_and_redo_go_back_and_forth(cx: &mut TestAppContext) {
    let dir = folder("edit", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "B2", cx);
    type_cell(window, "2000", cx);
    assert_eq!(shown(&book, "B2", cx), "2000");
    assert_eq!(shown(&book, "E2", cx), "4830", "the total follows");
    assert_eq!(shown(&book, "E6", cx), "14255");
    cx.update(|cx| assert_eq!(book.read(cx).active_cell(cx), "B3", "Enter moves down"));
    assert!(modified(&book, cx));
    // A formula typed in, and the error it gives.
    go_to(window, &book, "F2", cx);
    type_cell(window, "=E2/0", cx);
    assert_eq!(shown(&book, "F2", cx), "#DIV/0!");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "F2", cx), "");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "B2", cx), "1200");
    assert_eq!(shown(&book, "E2", cx), "4030");
    assert!(!modified(&book, cx), "back as it was saved");
    press(window, "ctrl-y", cx);
    assert_eq!(shown(&book, "E2", cx), "4830");
    assert!(modified(&book, cx));
    // The title bar's undo too.
    cx.update_window(window, |_, window, cx| window.click("undo", cx))
        .expect("window is open");
    settle(window, cx);
    assert_eq!(shown(&book, "E2", cx), "4030");
    // Delete empties the selection.
    go_to(window, &book, "B3", cx);
    press(window, "delete", cx);
    assert_eq!(shown(&book, "B3", cx), "");
    assert_eq!(shown(&book, "E3", cx), "1930");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_tabs_switch_sheets_and_add_one(cx: &mut TestAppContext) {
    let dir = folder("tabs", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "C4", cx);
    click_label(window, "汇总", cx);
    assert_eq!(sheet_name(&book, cx), "汇总");
    assert_eq!(shown(&book, "A1", cx), "全年销售额");
    assert_eq!(shown(&book, "B1", cx), "13455");
    cx.update(|cx| assert_eq!(book.read(cx).active_cell(cx), "A1"));
    // Back on 销售, where its selection was.
    click_label(window, "销售", cx);
    assert_eq!(sheet_name(&book, cx), "销售");
    cx.update(|cx| assert_eq!(book.read(cx).active_cell(cx), "C4"));
    // A new sheet, shown at once; undoing it goes back.
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |book, cx| book.add_sheet(window, cx))
    })
    .expect("window is open");
    settle(window, cx);
    assert_eq!(sheet_name(&book, cx), "Sheet1");
    press(window, "ctrl-z", cx);
    assert_eq!(sheet_name(&book, cx), "销售");
    let sheets = cx.update(|cx| book.read(cx).sheet_grid(cx).workbook.sheets().len());
    assert_eq!(sheets, 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_status_bar_counts_and_sums_the_selection(cx: &mut TestAppContext) {
    let dir = folder("sum", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "A2:B3", cx);
    cx.update(|cx| {
        let this = book.read(cx);
        let selection = this.grid.read(cx).selection().clone();
        let summary = this.sheet_grid(cx).summary(&selection);
        assert_eq!((summary.count, summary.numbers, summary.sum), (4, 2, 2060.));
    });
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("status-count").is_some());
        assert!(window.try_find("status-sum").is_some());
    })
    .expect("window is open");
    // One cell alone shows none of them, as in Excel.
    go_to(window, &book, "B2", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("status-count").is_none());
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn saving_as_kns_and_xlsx_reads_back_the_same(cx: &mut TestAppContext) {
    let dir = folder("save", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path.clone(), cx);
    go_to(window, &book, "B2", cx);
    type_cell(window, "2000", cx);
    // Ctrl+S saves to its own file, in its own format.
    press(window, "ctrl-s", cx);
    assert!(!modified(&book, cx));
    let (format, again) = kernova_format::workbook::open(&path).expect("read back");
    assert_eq!(format, WorkbookFormat::Native);
    let sales = again.workbook.sheets()[0].id();
    assert_eq!(
        again.workbook.value(sales, CellRef::new(1, 4)),
        Value::Number(4830.)
    );
    assert_eq!(again.workbook.sheets().len(), 2);
    // F12 saves as, the format by the extension: .xlsx.
    let xlsx = dir.join("另存.xlsx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(xlsx.clone()));
    settle(window, cx);
    let (format, imported) = kernova_format::workbook::open(&xlsx).expect("read the xlsx");
    assert_eq!(format, WorkbookFormat::Xlsx);
    let read = imported.workbook;
    assert_eq!(read.sheets().len(), 2);
    let sales = read.sheets()[0].id();
    assert_eq!(read.display(sales, CellRef::new(1, 4)), "4830");
    assert_eq!(read.display(sales, CellRef::new(0, 0)), "产品");
    assert!(read.cell_style(sales, CellRef::new(0, 0)).bold);
    cx.update(|cx| {
        assert_eq!(book.read(cx).display_name(), "另存.xlsx");
        assert!(!book.read(cx).is_modified(cx));
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn saving_as_csv_says_what_it_loses_first(cx: &mut TestAppContext) {
    let dir = folder("csv", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    let csv = dir.join("值.csv");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(csv.clone()));
    settle(window, cx);
    assert!(!csv.exists(), "not before the answer");
    click_label(window, "仍然保存为 CSV", cx);
    let text = std::fs::read_to_string(&csv).expect("written");
    assert!(text.starts_with("产品,一月,二月,三月,合计"), "{text}");
    assert!(text.contains("苹果,1200,1350,1480,4030"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn closing_with_changes_asks_to_save_first(cx: &mut TestAppContext) {
    let _dir = folder("close", cx);
    let (window, book) = open_book(cx).await;
    type_cell(window, "新的内容", cx);
    assert_eq!(shown(&book, "A1", cx), "新的内容");
    assert!(modified(&book, cx));
    press(window, "ctrl-w", cx);
    cx.update_window(window, |_, window, _| {
        assert!(
            window
                .try_find_by_label("是否保存对“未命名工作簿”的更改？")
                .is_some(),
            "the question shows"
        );
        for index in 0..3 {
            assert!(window.try_find(answer(index)).is_some());
        }
    })
    .expect("window is open");
    // 取消 keeps the window and its changes.
    click_id(window, answer(2), cx);
    assert!(modified(&book, cx));
    assert_eq!(shown(&book, "A1", cx), "新的内容");
    // 不保存 closes it.
    press(window, "ctrl-w", cx);
    cx.update_window(window, |_, window: &mut Window, cx| {
        let at = window.find(answer(1)).bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    cx.run_until_parked();
    assert!(
        cx.update_window(window, |_, _, _| ()).is_err(),
        "the window is closed"
    );
}

#[gpui_kit::test]
async fn a_workbook_from_a_document_window_opens_in_a_window_of_its_own(cx: &mut TestAppContext) {
    let dir = folder("from-document", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    init(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(options(), cx, |window, cx| {
                cx.new(|cx| Workspace::detached(window, cx))
            })
        })
        .await
        .expect("open test window");
    settle(window, cx);
    // 文件 → 打开 → the list of the files used lately.
    cx.update(|cx| crate::state::update(cx, |state| state.recent.add(&path)));
    press(window, "ctrl-o", cx);
    click_label(window, &format!("报表.kns，{}", dir.display()), cx);
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    assert_eq!(windows.len(), 2, "a window of its own");
    let opened = windows
        .into_iter()
        .find(|handle| handle.window_id() != window.window_id())
        .expect("the workbook's window");
    settle(opened, cx);
    let book = OPENED
        .with(|opened| opened.borrow().last().cloned())
        .and_then(|book| book.upgrade())
        .expect("a workbook window");
    assert_eq!(shown(&book, "A2", cx), "苹果");
    assert_eq!(sheet_name(&book, cx), "销售");
    // The document window stays as it was.
    cx.update(|cx| {
        assert_eq!(workspace.read(cx).file_name(), None);
        assert_eq!(
            crate::state::current(cx).recent.paths().first(),
            Some(&path)
        );
    });
    // 文件 → 新建 → 空白工作簿 opens one more.
    press(window, "ctrl-o", cx);
    cx.update_window(window, |_, window, cx| window.click("backstage-new", cx))
        .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, cx| window.click("new-workbook", cx))
        .expect("window is open");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find("backstage").is_none(),
            "back at the document"
        );
    })
    .expect("window is open");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn copy_and_paste_go_through_the_clipboard_and_undo(cx: &mut TestAppContext) {
    let dir = folder("paste", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "A2:B3", cx);
    press(window, "ctrl-c", cx);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("苹果\t1200\r\n香蕉\t860\r\n"));
    go_to(window, &book, "G2", cx);
    press(window, "ctrl-v", cx);
    assert_eq!(shown(&book, "G2", cx), "苹果");
    assert_eq!(shown(&book, "H3", cx), "860");
    // A formula copied stays a formula.
    go_to(window, &book, "E2", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "I2", cx);
    press(window, "ctrl-v", cx);
    assert_eq!(shown(&book, "I2", cx), "4030");
    // One undo takes the whole paste back.
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "I2", cx), "");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "G2", cx), "");
    assert_eq!(shown(&book, "H3", cx), "");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_column_resized_is_kept_and_can_be_undone(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    let grid = cx.update(|cx| book.read(cx).grid.clone());
    grid.update(cx, |_, cx| {
        cx.emit(neo_ui::grid::GridEvent::ColumnsResized {
            cols: vec![1],
            size: px(124.),
        })
    });
    settle(window, cx);
    let width = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let this = book.read(cx);
            (
                this.grid.read(cx).columns().size(1),
                this.sheet_grid(cx).current_sheet().column_width(1),
            )
        })
    };
    assert_eq!(width(cx), (124., 17.0));
    assert!(modified(&book, cx));
    press(window, "ctrl-z", cx);
    assert_eq!(width(cx), (64., kernova_sheet::DEFAULT_COLUMN_WIDTH));
}

#[gpui_kit::test]
async fn ctrl_n_makes_another_blank_workbook(cx: &mut TestAppContext) {
    let (window, _) = open_book(cx).await;
    press(window, "ctrl-n", cx);
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    let made = OPENED
        .with(|opened| opened.borrow().last().cloned())
        .and_then(|book| book.upgrade())
        .expect("a workbook window");
    cx.update(|cx| {
        let made = made.read(cx);
        assert_eq!(made.display_name(), "未命名工作簿");
        assert_eq!(made.sheet_grid(cx).current_sheet().name(), "Sheet1");
    });
}

#[test]
fn widths_and_heights_go_both_ways() {
    use super::grid::{column_chars, column_pixels, row_pixels, row_points};
    assert_eq!(column_pixels(kernova_sheet::DEFAULT_COLUMN_WIDTH), 64.);
    assert_eq!(column_pixels(0.), 0.);
    assert_eq!(column_chars(64.), 8.43);
    assert_eq!(row_pixels(kernova_sheet::DEFAULT_ROW_HEIGHT), 20.);
    assert_eq!(row_points(20.), 15.);
    assert!(!SheetGrid::new(sample()).is_modified());
}

/// Writes the sample workbook where `KERNOVA_SAMPLE` says, for
/// screenshots: `KERNOVA_SAMPLE=/tmp/报表.kns cargo test -p kernova
/// write_the_sample -- --ignored`.
#[test]
#[ignore]
fn write_the_sample() {
    let path = PathBuf::from(std::env::var_os("KERNOVA_SAMPLE").expect("KERNOVA_SAMPLE"));
    let format = WorkbookFormat::from_path(&path).unwrap_or(WorkbookFormat::Native);
    kernova_format::workbook::save(&path, format, &sample()).expect("save");
}
