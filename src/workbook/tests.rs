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

mod arguments;
mod editing;
mod keys;
mod marks;
mod sheets;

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
pub(super) fn folder(tag: &str, cx: &mut TestAppContext) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-workbook-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("make the folder");
    let store = crate::state::StateStore::at(Some(dir.join("state.json")));
    cx.update(|cx| cx.set_global(store));
    dir
}

pub(super) fn settle(window: AnyWindowHandle, cx: &mut TestAppContext) {
    for _ in 0..6 {
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .expect("window is open");
        cx.run_until_parked();
    }
}

/// Presses keys one after another, such as `f2 enter`.
pub(super) fn press(window: AnyWindowHandle, keys: &str, cx: &mut TestAppContext) {
    for key in keys.split_whitespace() {
        cx.update_window(window, |_, window, cx| window.press(key, cx))
            .expect("window is open");
        settle(window, cx);
    }
}

pub(super) fn click_label(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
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

pub(super) fn init(cx: &mut TestAppContext) {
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
pub(super) async fn open_book(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<WorkbookWindow>) {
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
pub(super) fn load(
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
pub(super) fn shown(book: &Entity<WorkbookWindow>, a1: &str, cx: &mut TestAppContext) -> String {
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
pub(super) fn go_to(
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
pub(super) fn type_cell(window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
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

/// The sample as an Excel file with something Kernova does not show: a
/// comment, or macros.
fn write_with(dir: &Path, name: &str, macros: bool) -> PathBuf {
    const TYPES: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let path = write_sample(dir, name, WorkbookFormat::Xlsx);
    let bytes = std::fs::read(&path).expect("read the sample");
    let mut editor = kernova_ooxml::edit::Editor::open(&bytes).expect("open the package");
    let (from, part, content_type, content, kind) = if macros {
        (
            "xl/workbook.xml",
            "xl/vbaProject.bin",
            "application/vnd.ms-office.vbaProject".to_owned(),
            b"macros".to_vec(),
            "http://schemas.microsoft.com/office/2006/relationships/vbaProject".to_owned(),
        )
    } else {
        let comments = r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>小王</author></authors><commentList><comment ref="B2" authorId="0"><text><t>核对过</t></text></comment></commentList></comments>"#;
        (
            "xl/worksheets/sheet1.xml",
            "xl/comments1.xml",
            format!("{TYPES}.comments+xml"),
            comments.into(),
            format!("{RELS}/comments"),
        )
    };
    let part = editor.add(part, &content_type, content).expect("add it");
    editor.relate(from, &kind, &part, false).expect("relate it");
    let edited = editor.finish().expect("write the package");
    std::fs::write(&path, edited.bytes).expect("write the file");
    path
}

/// What an Excel file holds besides stays in it: saving says nothing and
/// asks nothing.
#[gpui_kit::test]
async fn saving_an_excel_file_keeps_what_does_not_show(cx: &mut TestAppContext) {
    let dir = folder("keep", cx);
    let path = write_with(&dir, "报表.xlsx", false);
    let (window, book) = open_book(cx).await;
    load(window, &book, path.clone(), cx);
    go_to(window, &book, "B2", cx);
    type_cell(window, "2000", cx);
    press(window, "ctrl-s", cx);
    assert!(!modified(&book, cx), "saved without a question");
    let (_, again) = kernova_format::workbook::open(&path).expect("read back");
    assert_eq!(again.kept, ["批注 1 条"]);
    let sales = again.workbook.sheets()[0].id();
    let value = again.workbook.value(sales, CellRef::new(1, 1));
    assert_eq!(value, Value::Number(2000.));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn macros_go_only_when_the_user_says_so(cx: &mut TestAppContext) {
    let dir = folder("macros", cx);
    let source = write_with(&dir, "报表.xlsm", true);
    let (window, book) = open_book(cx).await;
    load(window, &book, source.clone(), cx);
    go_to(window, &book, "B2", cx);
    type_cell(window, "2000", cx);
    // The file's own kind takes them.
    press(window, "ctrl-s", cx);
    assert!(!modified(&book, cx));
    let kept = |path: &Path| kernova_format::workbook::open(path).expect("read").1.kept;
    assert_eq!(kept(&source), ["宏（不会运行）"]);
    // Another kind does not, and the question offers one that does.
    let plain = dir.join("报表.xlsx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(plain.clone()));
    settle(window, cx);
    assert!(!plain.exists(), "not before the answer");
    click_label(window, "去掉宏再保存", cx);
    assert!(plain.exists() && kept(&plain).is_empty());
    // Asked once for a file.
    type_cell(window, "3000", cx);
    press(window, "ctrl-s", cx);
    assert!(!modified(&book, cx));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn changes_another_program_made_are_not_saved_over_unasked(cx: &mut TestAppContext) {
    let dir = folder("elsewhere", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path.clone(), cx);
    go_to(window, &book, "B2", cx);
    type_cell(window, "2000", cx);
    // Saving here is no change made elsewhere.
    press(window, "ctrl-s", cx);
    type_cell(window, "3000", cx);
    press(window, "ctrl-s", cx);
    assert!(!modified(&book, cx));

    std::fs::write(&path, b"from elsewhere").expect("write over it");
    type_cell(window, "4000", cx);
    press(window, "ctrl-s", cx);
    assert!(modified(&book, cx), "not saved yet");
    assert_eq!(std::fs::read(&path).unwrap(), b"from elsewhere");
    click_label(window, "仍然覆盖", cx);
    assert!(!modified(&book, cx));
    kernova_format::workbook::open(&path).expect("a workbook again");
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
    // A formula copied stays a formula, its references moving with it
    // as in Excel: =SUM(B2:D2) four columns on sums F2:H2.
    go_to(window, &book, "E2", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "I2", cx);
    press(window, "ctrl-v", cx);
    assert_eq!(formula_at(&book, "I2", cx), "SUM(F2:H2)");
    assert_eq!(shown(&book, "I2", cx), "1200");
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

// ----- 开始: the formats ---------------------------------------------------

/// The style of a cell of the sheet shown.
fn style_at(book: &Entity<WorkbookWindow>, a1: &str, cx: &mut TestAppContext) -> CellStyle {
    let at: CellRef = a1.parse().expect("address");
    cx.update(|cx| {
        let grid = book.read(cx).sheet_grid(cx);
        grid.current_sheet()
            .cell(at)
            .map(|cell| grid.workbook.style(cell.style).clone())
            .unwrap_or_default()
    })
}

/// Runs one of the window's own commands, as a click on its button does.
pub(super) fn command(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut WorkbookWindow, &mut Window, &mut gpui_kit::Context<WorkbookWindow>),
) {
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |this, cx| f(this, window, cx))
    })
    .expect("window is open");
    settle(window, cx);
}

#[gpui_kit::test]
async fn a_standard_fill_stays_when_the_theme_changes(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    let fill = |a1: &str, cx: &mut TestAppContext| style_at(&book, a1, cx).fill.expect("a fill");
    let pick = |part: &'static str, place: usize, cx: &mut TestAppContext| {
        click_id(window, "fill-color-arrow".into(), cx);
        let grid = gpui_kit::ElementId::from((gpui_kit::ElementId::from("fill-color-menu"), part));
        let swatch = gpui_kit::SharedString::from(format!("swatch-{place}"));
        click_id(window, (grid, swatch).into(), cx);
    };
    go_to(window, &book, "A1", cx);
    pick("standard", 2, cx);
    go_to(window, &book, "B1", cx);
    pick("theme", 7, cx);
    // They look the same until the theme changes.
    let orange = Color::rgb(0xFF, 0xC0, 0);
    assert_eq!(fill("A1", cx), orange);
    assert_eq!(fill("B1", cx).to_hex(), orange.to_hex());
    let green = Color::rgb(0x1F, 0x8A, 0x70);
    command(window, &book, cx, |book, _, cx| {
        let edited = book.grid.update(cx, |grid, _| {
            grid.delegate_mut().edit(|tx| {
                let mut theme = tx.workbook().theme().clone();
                theme.colors.accents[3] = green;
                tx.set_theme(theme)
            })
        });
        edited.expect("the theme changes");
    });
    assert_eq!(fill("A1", cx), orange);
    assert_eq!(fill("B1", cx).to_hex(), green.to_hex());
}

/// What the options of the open list read.
fn listed(window: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(window, |_, window, _| {
        window
            .find_all_by_role(gpui_kit::Role::ListBoxOption)
            .into_iter()
            .map(|option| option.label().unwrap_or_default().to_string())
            .collect()
    })
    .expect("window is open")
}

#[gpui_kit::test]
async fn the_home_tab_bolds_aligns_and_wraps_the_selection_and_undo_takes_it_back(
    cx: &mut TestAppContext,
) {
    let (window, book) = open_book(cx).await;
    type_cell(window, "产品", cx);
    go_to(window, &book, "A1:B2", cx);
    click_label(window, "加粗", cx);
    for a1 in ["A1", "B1", "A2", "B2"] {
        assert!(style_at(&book, a1, cx).bold, "{a1} is bold");
    }
    assert!(!style_at(&book, "C1", cx).bold);
    click_label(window, "居中", cx);
    assert_eq!(
        style_at(&book, "B2", cx).h_align,
        kernova_sheet::HAlign::Center
    );
    // Centred already, a click goes back to 常规, as in Excel.
    click_label(window, "居中", cx);
    assert_eq!(
        style_at(&book, "B2", cx).h_align,
        kernova_sheet::HAlign::General
    );
    click_label(window, "顶端对齐", cx);
    assert_eq!(
        style_at(&book, "A1", cx).v_align,
        kernova_sheet::VAlign::Top
    );
    click_label(window, "自动换行", cx);
    assert!(style_at(&book, "A1", cx).wrap);
    // Each was one edit: four undos leave the cells bold only, a fifth
    // takes the bold off.
    for _ in 0..4 {
        press(window, "ctrl-z", cx);
    }
    let a1 = style_at(&book, "A1", cx);
    assert!(a1.bold && !a1.wrap && a1.v_align == kernova_sheet::VAlign::Bottom);
    press(window, "ctrl-z", cx);
    assert!(!style_at(&book, "A1", cx).bold);
    assert_eq!(shown(&book, "A1", cx), "产品");
    // Excel's keys: Ctrl+B, Ctrl+I, Ctrl+U and Ctrl+5.
    press(window, "ctrl-b", cx);
    press(window, "ctrl-i", cx);
    press(window, "ctrl-u", cx);
    press(window, "ctrl-5", cx);
    let a1 = style_at(&book, "A1", cx);
    assert!(a1.bold && a1.italic && a1.underline && a1.strike);
    press(window, "ctrl-b", cx);
    assert!(!style_at(&book, "A1", cx).bold);
}

#[gpui_kit::test]
async fn number_formats_and_decimals_show_the_value_as_excel_does(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    type_cell(window, "1.5", cx);
    go_to(window, &book, "A1", cx);
    click_label(window, "百分比样式", cx);
    assert_eq!(shown(&book, "A1", cx), "150%");
    click_label(window, "增加小数位数", cx);
    assert_eq!(shown(&book, "A1", cx), "150.0%");
    click_label(window, "减少小数位数", cx);
    click_label(window, "减少小数位数", cx);
    assert_eq!(shown(&book, "A1", cx), "150%");
    click_label(window, "货币格式", cx);
    assert_eq!(shown(&book, "A1", cx), "¥1.50");
    click_label(window, "千位分隔样式", cx);
    assert_eq!(shown(&book, "A1", cx), "1.50");
    // The list names the format, and picks another.
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("number-format").value(), Some("自定义"));
    })
    .expect("window is open");
    let face: gpui_kit::ElementId =
        (gpui_kit::ElementId::from("number-format"), "select-face").into();
    click_id(window, face, cx);
    let row: gpui_kit::ElementId = (
        (gpui_kit::ElementId::from("number-format"), "select-list").into(),
        gpui_kit::SharedString::from("option-0"),
    )
        .into();
    click_id(window, row, cx);
    assert_eq!(shown(&book, "A1", cx), "1.5");
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("number-format").value(), Some("常规"));
    })
    .expect("window is open");
    // From 常规, a decimal more starts from what the cell shows.
    click_label(window, "增加小数位数", cx);
    assert_eq!(shown(&book, "A1", cx), "1.50");
}

#[gpui_kit::test]
async fn borders_go_around_or_through_the_selection(cx: &mut TestAppContext) {
    use super::ribbon::BorderPreset;
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "B2:C3", cx);
    command(window, &book, cx, |this, window, cx| {
        this.apply_border(BorderPreset::Outside, window, cx)
    });
    let b2 = style_at(&book, "B2", cx).borders;
    assert!(b2.top.is_some() && b2.left.is_some());
    assert!(
        b2.bottom.is_none() && b2.right.is_none(),
        "inside lines stay off"
    );
    let c3 = style_at(&book, "C3", cx).borders;
    assert!(c3.bottom.is_some() && c3.right.is_some());
    assert!(c3.top.is_none() && c3.left.is_none());
    command(window, &book, cx, |this, window, cx| {
        this.apply_border(BorderPreset::All, window, cx)
    });
    assert!(style_at(&book, "B2", cx).borders.bottom.is_some());
    // The button draws the border used last.
    command(window, &book, cx, |this, window, cx| {
        this.apply_border(BorderPreset::None, window, cx)
    });
    assert!(style_at(&book, "C3", cx).borders.is_none());
    go_to(window, &book, "E5", cx);
    click_label(window, "边框", cx);
    assert!(style_at(&book, "E5", cx).borders.is_none(), "无框线 again");
    command(window, &book, cx, |this, window, cx| {
        this.apply_border(BorderPreset::ThickBottom, window, cx)
    });
    let e5 = style_at(&book, "E5", cx).borders;
    assert_eq!(
        e5.bottom.map(|line| line.kind),
        Some(kernova_sheet::BorderKind::Medium)
    );
}

#[gpui_kit::test]
async fn merge_and_center_asks_before_dropping_values_and_undoes(cx: &mut TestAppContext) {
    use super::ribbon::MergeKind;
    let (window, book) = open_book(cx).await;
    type_cell(window, "标题", cx);
    go_to(window, &book, "B1", cx);
    type_cell(window, "副标题", cx);
    go_to(window, &book, "A1:C1", cx);
    click_label(window, "合并后居中", cx);
    // Two cells hold something: Excel's question, and 取消 keeps them.
    click_id(window, answer(1), cx);
    assert_eq!(shown(&book, "B1", cx), "副标题");
    click_label(window, "合并后居中", cx);
    click_id(window, answer(0), cx);
    let merges = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .merges
            .clone()
    });
    assert_eq!(merges, [range("A1:C1")]);
    assert_eq!(shown(&book, "A1", cx), "标题");
    assert_eq!(shown(&book, "B1", cx), "");
    assert_eq!(
        style_at(&book, "A1", cx).h_align,
        kernova_sheet::HAlign::Center
    );
    // On a merged cell, the button undoes the merge.
    go_to(window, &book, "A1", cx);
    click_label(window, "合并后居中", cx);
    let merged = cx.update(|cx| {
        !book
            .read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .merges
            .is_empty()
    });
    assert!(!merged);
    // 跨越合并 merges each row of the selection on its own.
    go_to(window, &book, "A3:B4", cx);
    command(window, &book, cx, |this, window, cx| {
        this.merge_cells(MergeKind::Across, window, cx)
    });
    let merges = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .merges
            .clone()
    });
    assert_eq!(merges, [range("A3:B3"), range("A4:B4")]);
    press(window, "ctrl-z", cx);
    press(window, "ctrl-z", cx);
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "B1", cx), "副标题", "the merge undone");
}

#[gpui_kit::test]
async fn the_format_painter_copies_formats_once_or_until_escape(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    click_label(window, "加粗", cx);
    command(window, &book, cx, |this, window, cx| {
        this.restyle(window, cx, |style| {
            style.fill = Some(Color::rgb(0xFF, 0xFF, 0x00));
        })
    });
    go_to(window, &book, "C3", cx);
    type_cell(window, "值", cx);
    go_to(window, &book, "A1", cx);
    click_label(window, "格式刷", cx);
    // A click on C3 takes A1's formats, keeps C3's value, and puts the
    // painter down.
    let at = cx.update(|cx| {
        book.read(cx)
            .grid
            .read(cx)
            .cell_bounds(GridCell::new(2, 2))
            .expect("C3 shows")
            .center()
    });
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
    let c3 = style_at(&book, "C3", cx);
    assert!(c3.bold);
    assert_eq!(c3.fill, Some(Color::rgb(0xFF, 0xFF, 0x00)));
    assert_eq!(shown(&book, "C3", cx), "值");
    assert!(cx.update(|cx| book.read(cx).home.painter.is_none()));
    // Picked up over a range, it repeats across a bigger one.
    go_to(window, &book, "A1:A2", cx);
    command(window, &book, cx, |this, window, cx| {
        this.restyle(window, cx, |_| {});
    });
    go_to(window, &book, "A1:A2", cx);
    click_label(window, "格式刷", cx);
    go_to(window, &book, "E1:E4", cx);
    command(window, &book, cx, |this, window, cx| {
        this.paint_formats(window, cx)
    });
    assert!(style_at(&book, "E1", cx).bold);
    assert!(!style_at(&book, "E2", cx).bold);
    assert!(style_at(&book, "E3", cx).bold);
    assert!(!style_at(&book, "E4", cx).bold);
    // Escape puts the painter down.
    click_label(window, "格式刷", cx);
    assert!(cx.update(|cx| book.read(cx).home.painter.is_some()));
    press(window, "escape", cx);
    assert!(cx.update(|cx| book.read(cx).home.painter.is_none()));
}

#[gpui_kit::test]
async fn fonts_sizes_colours_and_clearing_apply_to_the_selection(cx: &mut TestAppContext) {
    use super::ribbon::Clear;
    let (window, book) = open_book(cx).await;
    type_cell(window, "文字", cx);
    go_to(window, &book, "A1", cx);
    // The font list finds a Chinese font by its English name, as the
    // document's does.
    let names = ["Arial", "SimSun", "SimHei"].map(String::from);
    book.update(cx, |this, cx| {
        this.home
            .use_fonts(kernova_editor::fonts::FontBook::new(names));
        cx.notify();
    });
    settle(window, cx);
    let face: gpui_kit::ElementId = (gpui_kit::ElementId::from("cell-font"), "select-face").into();
    click_id(window, face, cx);
    cx.update_window(window, |_, window, cx| window.input("simsun", cx))
        .expect("window is open");
    settle(window, cx);
    assert_eq!(listed(window, cx), ["宋体"]);
    press(window, "enter", cx);
    assert_eq!(style_at(&book, "A1", cx).font.as_deref(), Some("SimSun"));
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("cell-font").value(), Some("宋体"));
    })
    .expect("window is open");
    // 增大字号 steps through Excel's sizes from 11.
    click_label(window, "增大字号", cx);
    assert_eq!(style_at(&book, "A1", cx).font_size, Some(12.));
    click_label(window, "减小字号", cx);
    click_label(window, "减小字号", cx);
    assert_eq!(style_at(&book, "A1", cx).font_size, Some(10.5));
    // The fill and font colour buttons apply Excel's yellow and red.
    click_label(window, "填充颜色", cx);
    click_label(window, "字体颜色", cx);
    let a1 = style_at(&book, "A1", cx);
    assert_eq!(a1.fill, Some(Color::rgb(0xFF, 0xFF, 0x00)));
    assert_eq!(a1.color, Some(Color::rgb(0xFF, 0x00, 0x00)));
    // 清除格式 keeps the text; 全部清除 takes it too.
    command(window, &book, cx, |this, window, cx| {
        this.clear_cells(Clear::Formats, window, cx)
    });
    assert!(style_at(&book, "A1", cx).is_default());
    assert_eq!(shown(&book, "A1", cx), "文字");
    command(window, &book, cx, |this, window, cx| {
        this.clear_cells(Clear::All, window, cx)
    });
    assert_eq!(shown(&book, "A1", cx), "");
    press(window, "ctrl-z", cx);
    press(window, "ctrl-z", cx);
    assert_eq!(
        style_at(&book, "A1", cx).fill,
        Some(Color::rgb(0xFF, 0xFF, 0x00))
    );
}

// ----- Rows and columns ------------------------------------------------------

/// Selects rows or columns whole, as a click on their headers does.
fn select_lines(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    rows: Option<(u32, u32)>,
    cols: Option<(u32, u32)>,
    cx: &mut TestAppContext,
) {
    let (r0, r1) = rows.unwrap_or((0, kernova_sheet::MAX_ROWS - 1));
    let (c0, c1) = cols.unwrap_or((0, kernova_sheet::MAX_COLS - 1));
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |book, cx| {
            book.grid.update(cx, |grid, cx| {
                grid.set_selection(
                    neo_ui::grid::GridSelection::range(
                        GridCell::new(r0, c0),
                        GridCell::new(r1, c1),
                    ),
                    cx,
                )
            });
            book.focus_grid(window, cx);
        })
    })
    .expect("window is open");
    settle(window, cx);
}

fn column_width(book: &Entity<WorkbookWindow>, col: u32, cx: &mut TestAppContext) -> Option<f64> {
    cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .columns
            .get(&col)
            .copied()
    })
}

#[gpui_kit::test]
async fn rows_and_columns_go_in_and_out_and_formulas_follow(cx: &mut TestAppContext) {
    let dir = folder("lines", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    // Row 2 (苹果) whole, then Ctrl++: a row above it, the totals follow.
    select_lines(window, &book, Some((1, 1)), None, cx);
    press(window, "ctrl-shift-=", cx);
    assert_eq!(shown(&book, "A2", cx), "");
    assert_eq!(shown(&book, "A3", cx), "苹果");
    assert_eq!(shown(&book, "B7", cx), "4230", "=SUM(B3:B6) now");
    // Ctrl+- takes it out again.
    press(window, "ctrl--", cx);
    assert_eq!(shown(&book, "A2", cx), "苹果");
    assert_eq!(shown(&book, "B6", cx), "4230");
    // Columns B and C whole: two columns to their left.
    select_lines(window, &book, None, Some((1, 2)), cx);
    press(window, "ctrl-shift-=", cx);
    assert_eq!(shown(&book, "D1", cx), "一月");
    assert_eq!(shown(&book, "G2", cx), "4030");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "B1", cx), "一月");
    // On cells, Ctrl+- asks which; 整列 takes column B away.
    go_to(window, &book, "B3", cx);
    press(window, "ctrl--", cx);
    click_id(window, answer(1), cx);
    assert_eq!(shown(&book, "B1", cx), "二月");
    assert_eq!(shown(&book, "D2", cx), "2830", "the totals lose January");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "B1", cx), "一月");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn columns_and_rows_hide_and_show_again(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    select_lines(window, &book, None, Some((1, 2)), cx);
    press(window, "ctrl-0", cx);
    assert_eq!(column_width(&book, 1, cx), Some(0.0));
    assert_eq!(column_width(&book, 2, cx), Some(0.0));
    let hidden = cx.update(|cx| {
        let grid = book.read(cx).grid.read(cx);
        grid.columns().is_hidden(1) && grid.columns().is_hidden(2) && !grid.columns().is_hidden(3)
    });
    assert!(hidden, "the grid hides them too");
    // Selected across them, Ctrl+Shift+0 shows them at the default width.
    select_lines(window, &book, None, Some((0, 3)), cx);
    press(window, "ctrl-shift-0", cx);
    assert_eq!(column_width(&book, 1, cx), None);
    assert_eq!(column_width(&book, 2, cx), None);
    // Rows the same way, with Ctrl+9 and Ctrl+Shift+9.
    select_lines(window, &book, Some((4, 5)), None, cx);
    press(window, "ctrl-9", cx);
    let rows = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .rows
            .clone()
    });
    assert_eq!(rows.get(&4), Some(&0.0));
    assert_eq!(rows.get(&5), Some(&0.0));
    press(window, "ctrl-z", cx);
    let rows_back = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .rows
            .clone()
    });
    assert!(rows_back.is_empty());
}

#[gpui_kit::test]
async fn the_row_height_dialog_sets_the_selected_rows(cx: &mut TestAppContext) {
    use super::lines::Axis;
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "A2:B3", cx);
    command(window, &book, cx, |this, window, cx| {
        this.ask_line_size(Axis::Rows, window, cx)
    });
    // It shows the row's height, 15 points, selected for typing over.
    cx.update_window(window, |_, window, cx| window.input("30", cx))
        .expect("window is open");
    settle(window, cx);
    click_id(window, gpui_kit::ElementId::from("apply-line-size"), cx);
    let rows = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .rows
            .clone()
    });
    assert_eq!(rows.get(&1), Some(&30.0));
    assert_eq!(rows.get(&2), Some(&30.0));
    assert_eq!(rows.get(&3), None);
    // A height out of range is refused, and the dialog stays.
    go_to(window, &book, "A5", cx);
    command(window, &book, cx, |this, window, cx| {
        this.ask_line_size(Axis::Rows, window, cx)
    });
    cx.update_window(window, |_, window, cx| window.input("500", cx))
        .expect("window is open");
    settle(window, cx);
    click_id(window, gpui_kit::ElementId::from("apply-line-size"), cx);
    // The dialog stays open, and row 5 keeps its height.
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("apply-line-size").is_some());
    })
    .expect("window is open");
    let rows = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .rows
            .clone()
    });
    assert_eq!(rows.get(&4), None);
}

#[gpui_kit::test]
async fn columns_fit_their_text_and_number_formats_widen_them(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    type_cell(window, "一段比默认列宽长得多的文字", cx);
    go_to(window, &book, "A1", cx);
    command(window, &book, cx, |this, window, cx| {
        this.fit_columns(window, cx)
    });
    let fitted = column_width(&book, 0, cx).expect("a width");
    assert!(fitted > kernova_sheet::DEFAULT_COLUMN_WIDTH, "{fitted}");
    // An empty column fits back to the default width.
    go_to(window, &book, "C1", cx);
    command(window, &book, cx, |this, window, cx| {
        this.fit_columns(window, cx)
    });
    assert_eq!(
        column_width(&book, 2, cx),
        Some(kernova_sheet::DEFAULT_COLUMN_WIDTH)
    );
    // A number that fits as it is, made currency, widens its column
    // instead of turning into #s, in the same step.
    go_to(window, &book, "B2", cx);
    type_cell(window, "123456", cx);
    go_to(window, &book, "B2", cx);
    assert_eq!(column_width(&book, 1, cx), None);
    click_label(window, "货币格式", cx);
    assert_eq!(shown(&book, "B2", cx), "¥123,456.00");
    let widened = column_width(&book, 1, cx).expect("widened");
    assert!(widened > kernova_sheet::DEFAULT_COLUMN_WIDTH, "{widened}");
    press(window, "ctrl-z", cx);
    assert_eq!(column_width(&book, 1, cx), None);
    assert_eq!(shown(&book, "B2", cx), "123456");
    // A format that still fits leaves the width alone.
    go_to(window, &book, "D2", cx);
    type_cell(window, "0.5", cx);
    go_to(window, &book, "D2", cx);
    click_label(window, "百分比样式", cx);
    assert_eq!(shown(&book, "D2", cx), "50%");
    assert_eq!(column_width(&book, 3, cx), None);
}

#[gpui_kit::test]
async fn a_right_click_on_a_column_header_offers_its_menu(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    let at = cx.update(|cx| {
        let bounds = book
            .read(cx)
            .grid
            .read(cx)
            .cell_bounds(GridCell::new(0, 1))
            .expect("B1 shows");
        gpui_kit::point(bounds.center().x, bounds.top() - px(8.))
    });
    cx.update_window(window, |_, window, cx| {
        window.pointer_down(at, MouseButton::Right, cx);
        window.pointer_up(at, MouseButton::Right, cx);
    })
    .expect("window is open");
    settle(window, cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find_by_label("列宽…").is_some());
        assert!(window.try_find_by_label("取消隐藏").is_some());
    })
    .expect("window is open");
    click_label(window, "隐藏 (Ctrl+0)", cx);
    assert_eq!(column_width(&book, 1, cx), Some(0.0));
    assert!(cx.update(|cx| book.read(cx).context_menu.is_none()));
}

// ----- 第 4 步: copying, pasting and filling ----------------------------

/// The formula of a cell of the sheet shown, without its `=`.
fn formula_at(book: &Entity<WorkbookWindow>, a1: &str, cx: &mut TestAppContext) -> String {
    let at: CellRef = a1.parse().expect("address");
    cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .cell(at)
            .and_then(|cell| cell.formula_text())
            .unwrap_or_default()
            .to_owned()
    })
}

/// The range selected last.
fn selected(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> CellRange {
    cx.update(|cx| super::grid::to_cell_range(book.read(cx).grid.read(cx).selection().last()))
}

#[gpui_kit::test]
async fn a_copy_pastes_with_its_looks_and_a_cut_moves_its_cells(cx: &mut TestAppContext) {
    let dir = folder("paste-all", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "A1:E2", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "A12", cx);
    press(window, "ctrl-v", cx);
    assert_eq!(shown(&book, "A12", cx), "产品");
    assert!(
        style_at(&book, "A12", cx).bold,
        "the header's look comes too"
    );
    assert_eq!(formula_at(&book, "E13", cx), "SUM(B13:D13)");
    assert_eq!(
        selected(&book, cx),
        range("A12:E13"),
        "the paste is selected"
    );
    // One cell over three is repeated.
    go_to(window, &book, "E2", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "F2:F4", cx);
    press(window, "ctrl-v", cx);
    assert_eq!(formula_at(&book, "F4", cx), "SUM(C4:E4)");
    // A cut moves the cells, and the formula that sums them follows.
    go_to(window, &book, "B2:D2", cx);
    press(window, "ctrl-x", cx);
    go_to(window, &book, "H2", cx);
    press(window, "ctrl-v", cx);
    assert_eq!(shown(&book, "H2", cx), "1200");
    assert_eq!(shown(&book, "B2", cx), "");
    assert_eq!(formula_at(&book, "E2", cx), "SUM(H2:J2)");
    assert_eq!(shown(&book, "E2", cx), "4030");
    // It pastes once.
    go_to(window, &book, "H8", cx);
    press(window, "ctrl-v", cx);
    assert_eq!(shown(&book, "H8", cx), "");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "B2", cx), "1200");
    assert_eq!(formula_at(&book, "E2", cx), "SUM(B2:D2)");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn paste_options_and_the_dialog_paste_values_formats_or_transposed(cx: &mut TestAppContext) {
    use kernova_sheet::{PasteOptions, PasteWhat};
    let dir = folder("paste-special", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "E2", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "G5", cx);
    command(window, &book, cx, |this, window, cx| {
        let values = PasteOptions {
            what: PasteWhat::Values,
            ..PasteOptions::default()
        };
        this.paste_as(values, window, cx)
    });
    assert_eq!(shown(&book, "G5", cx), "4030");
    assert_eq!(
        formula_at(&book, "G5", cx),
        "",
        "the value, not the formula"
    );
    // Formats only: the header's look on 增长率, which keeps its text.
    go_to(window, &book, "A1", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "A8", cx);
    command(window, &book, cx, |this, window, cx| {
        let formats = PasteOptions {
            what: PasteWhat::Formats,
            ..PasteOptions::default()
        };
        this.paste_as(formats, window, cx)
    });
    assert_eq!(shown(&book, "A8", cx), "增长率");
    assert!(style_at(&book, "A8", cx).bold);
    // The dialog, rows turned into a column.
    go_to(window, &book, "A1:E1", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "H1", cx);
    press(window, "ctrl-alt-v", cx);
    click_label(window, "转置", cx);
    click_id(window, gpui_kit::ElementId::from("apply-paste-special"), cx);
    assert_eq!(shown(&book, "H1", cx), "产品");
    assert_eq!(shown(&book, "H5", cx), "合计");
    assert_eq!(selected(&book, cx), range("H1:H5"));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn ctrl_d_and_ctrl_r_fill_and_the_series_dialog_counts_on(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "A1", cx);
    type_cell(window, "1", cx);
    go_to(window, &book, "B1", cx);
    type_cell(window, "=A1*2", cx);
    go_to(window, &book, "A1:B3", cx);
    press(window, "ctrl-d", cx);
    assert_eq!(shown(&book, "A3", cx), "1", "Ctrl+D copies");
    assert_eq!(formula_at(&book, "B3", cx), "A3*2");
    go_to(window, &book, "B1:C1", cx);
    press(window, "ctrl-r", cx);
    assert_eq!(formula_at(&book, "C1", cx), "B1*2");
    // 序列: 1 counted on by the step, 1, down the column.
    go_to(window, &book, "D1", cx);
    type_cell(window, "1", cx);
    go_to(window, &book, "D1:D5", cx);
    command(window, &book, cx, |this, window, cx| {
        this.ask_series(window, cx)
    });
    click_id(window, gpui_kit::ElementId::from("apply-series"), cx);
    assert_eq!(shown(&book, "D5", cx), "5");
    // 自动填充 carries on a list.
    go_to(window, &book, "E1", cx);
    type_cell(window, "星期一", cx);
    go_to(window, &book, "E1:E3", cx);
    command(window, &book, cx, |this, window, cx| {
        this.ask_series(window, cx)
    });
    click_label(window, "自动填充", cx);
    click_id(window, gpui_kit::ElementId::from("apply-series"), cx);
    assert_eq!(shown(&book, "E3", cx), "星期三");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "E3", cx), "");
}

// ----- 第 5 步: finding, replacing and going to ----------------------------

/// Types into whatever has the focus, such as the find bar's field.
fn type_text(window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| window.input(text, cx))
        .expect("window is open");
    settle(window, cx);
}

fn active(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> CellRef {
    cx.update(|cx| super::grid::to_ref(book.read(cx).grid.read(cx).selection().active()))
}

#[gpui_kit::test]
async fn ctrl_f_finds_cells_steps_round_and_lists_them_all(cx: &mut TestAppContext) {
    let dir = folder("find", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "A1", cx);
    press(window, "ctrl-f", cx);
    type_text(window, "sum", cx);
    // 公式 looks at what was typed: eight totals say SUM.
    assert_eq!(cx.update(|cx| book.read(cx).find.found.len()), 8);
    press(window, "enter", cx);
    assert_eq!(active(&book, cx), "E2".parse().unwrap());
    press(window, "enter", cx);
    assert_eq!(active(&book, cx), "E3".parse().unwrap());
    press(window, "shift-enter", cx);
    press(window, "shift-enter", cx);
    assert_eq!(
        active(&book, cx),
        "E6".parse().unwrap(),
        "back round to the last"
    );
    click_id(window, gpui_kit::ElementId::from("find-all"), cx);
    assert_eq!(
        cx.update(|cx| book.read(cx).find.listed.as_ref().map(|list| list.total)),
        Some(8)
    );
    // 单元格匹配 and 值: only a cell that shows exactly 苹果.
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |this, cx| {
            this.find
                .query
                .update(cx, |query, cx| query.set_value("苹果", window, cx));
        })
    })
    .expect("window is open");
    settle(window, cx);
    click_id(window, gpui_kit::ElementId::from("whole-cell"), cx);
    assert_eq!(cx.update(|cx| book.read(cx).find.found.len()), 1);
    // 工作簿 looks on every sheet: 全年销售额 on 汇总.
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |this, cx| {
            this.find
                .query
                .update(cx, |query, cx| query.set_value("全年", window, cx));
        })
    })
    .expect("window is open");
    settle(window, cx);
    click_id(window, gpui_kit::ElementId::from("whole-cell"), cx);
    assert_eq!(cx.update(|cx| book.read(cx).find.found.len()), 0);
    click_label(window, "工作簿", cx);
    click_id(window, gpui_kit::ElementId::from("next-found"), cx);
    assert_eq!(sheet_name(&book, cx), "汇总");
    assert_eq!(active(&book, cx), "A1".parse().unwrap());
    press(window, "escape", cx);
    assert!(!cx.update(|cx| book.read(cx).find.is_open()));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn replace_all_changes_every_match_in_one_undo(cx: &mut TestAppContext) {
    let dir = folder("replace", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    press(window, "ctrl-h", cx);
    type_text(window, "SUM", cx);
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |this, cx| {
            this.find
                .replacement
                .update(cx, |input, cx| input.set_value("MAX", window, cx));
        })
    })
    .expect("window is open");
    settle(window, cx);
    click_id(window, gpui_kit::ElementId::from("replace-all"), cx);
    assert_eq!(formula_at(&book, "E2", cx), "MAX(B2:D2)");
    assert_eq!(shown(&book, "E2", cx), "1480");
    assert_eq!(cx.update(|cx| book.read(cx).find.found.len()), 0);
    press(window, "ctrl-z", cx);
    assert_eq!(formula_at(&book, "E2", cx), "SUM(B2:D2)");
    // 替换 changes the active cell when it matches, then goes on.
    go_to(window, &book, "E2", cx);
    command(window, &book, cx, |this, window, cx| {
        this.replace_one(window, cx)
    });
    assert_eq!(formula_at(&book, "E2", cx), "MAX(B2:D2)");
    assert_eq!(formula_at(&book, "E3", cx), "SUM(B3:D3)");
    assert_eq!(active(&book, cx), "E3".parse().unwrap());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn go_to_and_go_to_special_select_cells(cx: &mut TestAppContext) {
    use super::find::Special;
    let dir = folder("go-to", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    press(window, "f5", cx);
    type_text(window, "汇总!B1", cx);
    click_id(window, gpui_kit::ElementId::from("apply-go-to"), cx);
    assert_eq!(sheet_name(&book, cx), "汇总");
    assert_eq!(active(&book, cx), "B1".parse().unwrap());
    // A reference that is no place keeps the dialog open.
    press(window, "ctrl-g", cx);
    type_text(window, "不存在!A1", cx);
    click_id(window, gpui_kit::ElementId::from("apply-go-to"), cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("apply-go-to").is_some());
    })
    .expect("window is open");
    click_id(window, gpui_kit::ElementId::from("cancel-go-to"), cx);
    command(window, &book, cx, |this, window, cx| {
        this.go_to_reference("销售!A1", window, cx)
            .expect("a place")
    });
    command(window, &book, cx, |this, window, cx| {
        this.go_to_special(Special::Formulas, window, cx)
    });
    let mut ranges: Vec<CellRange> = cx.update(|cx| {
        book.read(cx)
            .grid
            .read(cx)
            .selection()
            .ranges()
            .iter()
            .map(|range| super::grid::to_cell_range(*range))
            .collect()
    });
    ranges.sort_by_key(|range| (range.start, range.end));
    assert_eq!(ranges, [range("E2:E5"), range("B6:E6"), range("B8:B9")]);
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 6 步: page setup, printing and PDF -------------------------------

fn page(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> kernova_sheet::PageSetup {
    cx.update(|cx| book.read(cx).page_setup(cx))
}

#[gpui_kit::test]
async fn page_layout_turns_the_page_and_sets_the_print_area(cx: &mut TestAppContext) {
    let dir = folder("page-layout", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    click_label(window, "页面布局", cx);
    click_id(window, gpui_kit::ElementId::from("orientation"), cx);
    click_label(window, "横向", cx);
    assert!(page(&book, cx).landscape);
    go_to(window, &book, "A1:C5", cx);
    click_id(window, gpui_kit::ElementId::from("print-area"), cx);
    click_label(window, "设置打印区域", cx);
    assert_eq!(page(&book, cx).print_area, Some(range("A1:C5")));
    click_id(window, gpui_kit::ElementId::from("print-gridlines"), cx);
    assert!(page(&book, cx).gridlines);
    // Each is a step of its own to undo.
    press(window, "ctrl-z", cx);
    press(window, "ctrl-z", cx);
    assert_eq!(page(&book, cx).print_area, None);
    assert!(page(&book, cx).landscape);
    // A row inserted above moves the print area down.
    press(window, "ctrl-y", cx);
    select_lines(window, &book, Some((0, 0)), None, cx);
    press(window, "ctrl-shift-=", cx);
    assert_eq!(page(&book, cx).print_area, Some(range("A2:C6")));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn ctrl_p_shows_the_print_settings_and_export_writes_the_pdf(cx: &mut TestAppContext) {
    use super::print::BackstagePage;
    let dir = folder("print", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    press(window, "ctrl-p", cx);
    assert_eq!(
        cx.update(|cx| book.read(cx).print.backstage),
        Some(BackstagePage::Print)
    );
    // 将工作表调整为一页 and 横向 go into the sheet's page setup.
    click_label(window, "将工作表调整为一页", cx);
    click_label(window, "横向", cx);
    let setup = page(&book, cx);
    assert_eq!(
        setup.scale,
        kernova_sheet::PageScale::FitTo { wide: 1, tall: 1 }
    );
    assert!(setup.landscape);
    click_label(window, "打印整个工作簿", cx);
    let pdf = dir.join("报表.pdf");
    let written = pdf.clone();
    command(window, &book, cx, move |this, window, cx| {
        this.write_pdf(written, false, window, cx)
    });
    settle(window, cx);
    let bytes = std::fs::read(&pdf).expect("the PDF is written");
    let imported = kernova_format::import_pdf(&bytes).expect("it reads back");
    let text = imported.document.plain_text();
    assert!(
        text.contains("苹果") && text.contains("全年销售额"),
        "{text}"
    );
    // 打印活动工作表: the sales sheet alone.
    click_label(window, "打印活动工作表", cx);
    let written = pdf.clone();
    command(window, &book, cx, move |this, window, cx| {
        this.write_pdf(written, false, window, cx)
    });
    settle(window, cx);
    let bytes = std::fs::read(&pdf).expect("the PDF is written");
    let text = kernova_format::import_pdf(&bytes)
        .unwrap()
        .document
        .plain_text();
    assert!(
        text.contains("苹果") && !text.contains("全年销售额"),
        "{text}"
    );
    // The back arrow goes back to the sheet.
    command(window, &book, cx, |this, window, cx| {
        this.close_backstage(window, cx)
    });
    assert_eq!(cx.update(|cx| book.read(cx).print.backstage), None);
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 7 步: freezing panes and the view ---------------------------------

fn frozen(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> Option<CellRef> {
    cx.update(|cx| book.read(cx).sheet_grid(cx).current_sheet().props().frozen)
}

/// An item of the open menu, where its trigger shows the same words.
fn click_menu_item(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window: &mut Window, cx| {
        let item = window
            .find_all_by_label(label)
            .into_iter()
            .find(|element| format!("{:?}", element.path()).contains("popup-menu"))
            .unwrap_or_else(|| panic!("no menu item {label:?}"));
        let at = item.bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(window, cx);
}

fn zoom(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> f32 {
    cx.update(|cx| (book.read(cx).grid.read(cx).zoom() * 100.).round())
}

#[gpui_kit::test]
async fn the_view_tab_freezes_panes_and_shows_or_hides_what_the_sheet_shows(
    cx: &mut TestAppContext,
) {
    let dir = folder("view", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    click_label(window, "视图", cx);
    // The sample freezes its header row: 冻结窗格 offers to undo that.
    assert_eq!(frozen(&book, cx), Some("A2".parse().unwrap()));
    click_id(window, gpui_kit::ElementId::from("freeze-panes"), cx);
    click_label(window, "取消冻结窗格", cx);
    assert_eq!(frozen(&book, cx), None);
    go_to(window, &book, "C3", cx);
    click_id(window, gpui_kit::ElementId::from("freeze-panes"), cx);
    click_menu_item(window, "冻结窗格", cx);
    assert_eq!(frozen(&book, cx), Some("C3".parse().unwrap()));
    assert_eq!(cx.update(|cx| book.read(cx).grid.read(cx).frozen()), (2, 2));
    click_id(window, gpui_kit::ElementId::from("freeze-panes"), cx);
    click_label(window, "冻结首列", cx);
    assert_eq!(frozen(&book, cx), Some("B1".parse().unwrap()));
    press(window, "ctrl-z", cx);
    assert_eq!(frozen(&book, cx), Some("C3".parse().unwrap()));
    // 网格线 and 标题 belong to the sheet, and go back with Ctrl+Z.
    click_id(window, gpui_kit::ElementId::from("show-gridlines"), cx);
    click_id(window, gpui_kit::ElementId::from("show-headings"), cx);
    let hidden = cx.update(|cx| {
        let props = book.read(cx).sheet_grid(cx).current_sheet().props();
        (props.gridlines_hidden, props.headings_hidden)
    });
    assert_eq!(hidden, (true, true));
    press(window, "ctrl-z", cx);
    let headings_hidden = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .headings_hidden
    });
    assert!(!headings_hidden);
    // 编辑栏 hides the formula bar.
    click_id(window, gpui_kit::ElementId::from("show-formula-bar"), cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("formula-bar").is_none());
    })
    .expect("window is open");
    // 缩放: the dialog's 50%, 100%, then 缩放到选定区域.
    click_id(window, gpui_kit::ElementId::from("zoom-dialog"), cx);
    click_label(window, "50%", cx);
    click_id(window, gpui_kit::ElementId::from("apply-zoom"), cx);
    assert_eq!(zoom(&book, cx), 50.);
    click_id(window, gpui_kit::ElementId::from("zoom-100"), cx);
    assert_eq!(zoom(&book, cx), 100.);
    go_to(window, &book, "A1:B3", cx);
    click_id(window, gpui_kit::ElementId::from("zoom-selection"), cx);
    assert!(zoom(&book, cx) > 200., "{}", zoom(&book, cx));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn each_sheet_keeps_its_zoom_and_the_file_keeps_it_too(cx: &mut TestAppContext) {
    let dir = folder("zoom", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path.clone(), cx);
    click_label(window, "视图", cx);
    click_id(window, gpui_kit::ElementId::from("zoom-dialog"), cx);
    click_label(window, "75%", cx);
    click_id(window, gpui_kit::ElementId::from("apply-zoom"), cx);
    assert_eq!(zoom(&book, cx), 75.);
    // Zooming is no edit, as in Excel: nothing to undo or save.
    assert!(!modified(&book, cx));
    click_label(window, "汇总", cx);
    assert_eq!(zoom(&book, cx), 100.);
    click_label(window, "销售", cx);
    assert_eq!(zoom(&book, cx), 75.);
    // Saved, each sheet opens at its own zoom, in .kns and in .xlsx.
    press(window, "ctrl-s", cx);
    let xlsx = dir.join("另存.xlsx");
    press(window, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(xlsx.clone()));
    settle(window, cx);
    for saved in [path, xlsx] {
        let (_, again) = kernova_format::workbook::open(&saved).expect("read back");
        let zooms: Vec<Option<u16>> = again
            .workbook
            .sheets()
            .iter()
            .map(|sheet| sheet.props().zoom)
            .collect();
        assert_eq!(zooms, [Some(75), None], "{}", saved.display());
        load(window, &book, saved, cx);
        assert_eq!(zoom(&book, cx), 75.);
    }
    let _ = std::fs::remove_dir_all(dir);
}

// ----- 第 8 步: sorting and filtering ---------------------------------------

fn column_a(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> Vec<String> {
    ["A2", "A3", "A4", "A5", "A6"]
        .iter()
        .map(|a1| shown(book, a1, cx))
        .collect()
}

/// What the status bar says at its left, where the filter's count goes.
fn filter_said(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| book.read(cx).filter_status(cx))
}

#[gpui_kit::test]
async fn the_data_tab_sorts_by_the_active_column_and_asks_about_data_next_to_it(
    cx: &mut TestAppContext,
) {
    let dir = folder("sort", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    click_label(window, "数据", cx);
    // Four fruits selected, 总计 next to them: Excel's 排序提醒 asks.
    go_to(window, &book, "A1:E5", cx);
    click_id(window, gpui_kit::ElementId::from("sort-down"), cx);
    click_id(window, answer(1), cx);
    assert_eq!(
        column_a(&book, cx),
        ["香蕉", "葡萄", "苹果", "橙子", "总计"]
    );
    // 合计 is a formula on its row, and went with the row.
    assert_eq!(shown(&book, "E2", cx), "2790");
    assert_eq!(formula_at(&book, "E2", cx), "SUM(B2:D2)");
    press(window, "ctrl-z", cx);
    assert_eq!(
        column_a(&book, cx),
        ["苹果", "香蕉", "橙子", "葡萄", "总计"]
    );
    // One cell sorts its current region, the headings left where they are.
    go_to(window, &book, "C3", cx);
    click_id(window, gpui_kit::ElementId::from("sort-up"), cx);
    assert_eq!(
        column_a(&book, cx),
        ["橙子", "香蕉", "苹果", "葡萄", "总计"]
    );
    assert_eq!(shown(&book, "A1", cx), "产品");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn the_sort_dialog_takes_levels_and_asks_for_each_one(cx: &mut TestAppContext) {
    let dir = folder("sort-dialog", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    click_label(window, "数据", cx);
    go_to(window, &book, "B2", cx);
    click_id(window, gpui_kit::ElementId::from("sort-dialog"), cx);
    // 一月, 降序: 总计 is the biggest, then 葡萄.
    let way = gpui_kit::ElementId::from((
        gpui_kit::ElementId::NamedInteger("sort-order".into(), 0),
        gpui_kit::SharedString::from("1"),
    ));
    click_id(window, way, cx);
    // A second level with nothing to go by keeps the dialog open.
    click_id(window, gpui_kit::ElementId::from("add-sort-level"), cx);
    click_id(window, gpui_kit::ElementId::from("apply-sort"), cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("apply-sort").is_some(), "the dialog stays");
    })
    .expect("window is open");
    assert_eq!(shown(&book, "A2", cx), "苹果", "nothing sorted yet");
    click_id(window, gpui_kit::ElementId::from("remove-sort-level"), cx);
    click_id(window, gpui_kit::ElementId::from("apply-sort"), cx);
    assert_eq!(
        column_a(&book, cx),
        ["总计", "葡萄", "苹果", "香蕉", "橙子"]
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_filter_hides_rows_by_value_and_by_condition(cx: &mut TestAppContext) {
    let dir = folder("filter", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    let hidden = |cx: &mut TestAppContext| -> Vec<u32> {
        cx.update(|cx| {
            book.read(cx)
                .sheet_grid(cx)
                .current_sheet()
                .props()
                .filter
                .as_ref()
                .map(|filter| filter.hidden.iter().copied().collect())
                .unwrap_or_default()
        })
    };
    go_to(window, &book, "B3", cx);
    press(window, "ctrl-shift-l", cx);
    let range = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .current_sheet()
            .props()
            .filter
            .as_ref()
            .map(|filter| filter.range)
    });
    assert_eq!(range, Some(range_of("A1:E6")));
    // Alt+↓ on 产品: only 苹果 and 葡萄 ticked.
    go_to(window, &book, "A1", cx);
    press(window, "alt-down", cx);
    click_id(window, gpui_kit::ElementId::from("filter-all"), cx);
    // The list in order, by pinyin: 橙子, 苹果, 葡萄, 香蕉, 总计.
    for at in [1, 2] {
        click_id(
            window,
            gpui_kit::ElementId::NamedInteger("filter-item".into(), at),
            cx,
        );
    }
    click_id(window, gpui_kit::ElementId::from("apply-filter"), cx);
    assert_eq!(hidden(cx), [2, 3, 5]);
    assert_eq!(
        filter_said(&book, cx).as_deref(),
        Some("在 5 条记录中找到 2 个")
    );
    // 一月 at least 1300 as well: 葡萄 alone.
    go_to(window, &book, "B1", cx);
    press(window, "alt-down", cx);
    click_label(window, "自定义筛选", cx);
    click_label(window, "第一个条件的值", cx);
    type_text(window, "1300", cx);
    cx.update(|cx| {
        let first = book.read(cx).sheet_grid(cx).current_sheet().props().clone();
        assert!(first.filter.is_some());
    });
    // 等于 1300 lets nothing through: the condition is 大于 by the list.
    let face = gpui_kit::ElementId::from((
        gpui_kit::ElementId::from("filter-first-op"),
        gpui_kit::SharedString::from("select-face"),
    ));
    click_id(window, face, cx);
    let list = gpui_kit::ElementId::from((
        gpui_kit::ElementId::from("filter-first-op"),
        gpui_kit::SharedString::from("select-list"),
    ));
    let greater = gpui_kit::ElementId::from((list, gpui_kit::SharedString::from("option-2")));
    click_id(window, greater, cx);
    click_id(window, gpui_kit::ElementId::from("apply-filter"), cx);
    assert_eq!(hidden(cx), [1, 2, 3, 5]);
    // 清除 shows every row; Ctrl+Z puts the conditions back.
    click_label(window, "数据", cx);
    click_id(window, gpui_kit::ElementId::from("clear-filter"), cx);
    assert!(hidden(cx).is_empty());
    assert_eq!(filter_said(&book, cx), None);
    press(window, "ctrl-z", cx);
    assert_eq!(hidden(cx), [1, 2, 3, 5]);
    click_id(window, gpui_kit::ElementId::from("toggle-filter"), cx);
    assert!(hidden(cx).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

fn range_of(a1: &str) -> CellRange {
    a1.parse().unwrap()
}

// ----- 第 9 步: formulas ------------------------------------------------------

fn begin_typing(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    text: &str,
    cx: &mut TestAppContext,
) {
    let text = gpui_kit::SharedString::from(text.to_owned());
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |book, cx| {
            book.grid.update(cx, |grid, cx| {
                grid.begin_edit(Some(text), window, cx);
            })
        })
    })
    .expect("window is open");
    settle(window, cx);
}

fn typed(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| {
        let edit = book.read(cx).grid.read(cx).edit();
        let edit = edit.read(cx);
        edit.is_editing().then(|| edit.text(cx).to_string())
    })
}

#[gpui_kit::test]
async fn references_are_outlined_and_the_function_typed_shows_its_arguments(
    cx: &mut TestAppContext,
) {
    let dir = folder("formula-hint", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "B10", cx);
    begin_typing(window, &book, "=SUM(B2:D2)+汇总!B1+ROUND(B8,", cx);
    let found = cx.update(|cx| {
        let edit = book.read(cx).grid.read(cx).edit();
        edit.read(cx)
            .references()
            .iter()
            .map(|found| (found.span.clone(), found.this_sheet))
            .collect::<Vec<_>>()
    });
    // B2:D2 and B8 are on this sheet and drawn on it; 汇总!B1 is not.
    assert_eq!(found.len(), 3);
    assert_eq!(found[0], (5..10, true));
    assert!(!found[1].1);
    assert!(found[2].1);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("function-hint").is_some());
    })
    .expect("window is open");
    // Closed, the call needs no hint.
    press(window, "escape", cx);
    begin_typing(window, &book, "=ROUND(B8,1)", cx);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("function-hint").is_none());
    })
    .expect("window is open");
    press(window, "escape", cx);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn insert_function_finds_a_function_by_what_it_does(cx: &mut TestAppContext) {
    let dir = folder("insert-function", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    go_to(window, &book, "B10", cx);
    press(window, "shift-f3", cx);
    click_label(window, "搜索函数", cx);
    type_text(window, "四舍五入", cx);
    click_id(window, gpui_kit::ElementId::from("apply-function"), cx);
    // Its arguments are asked for, one in each box.
    type_text(window, "B8", cx);
    press(window, "tab", cx);
    type_text(window, "2", cx);
    press(window, "enter", cx);
    assert_eq!(formula_at(&book, "B10", cx), "ROUND(B8,2)");
    assert_eq!(shown(&book, "B10", cx), "13.0%", "as B8 is shown");
    // The 公式 tab's menus start a function too.
    go_to(window, &book, "C10", cx);
    click_label(window, "公式", cx);
    click_id(window, gpui_kit::ElementId::from("functions-text"), cx);
    click_menu_item(window, "CLEAN", cx);
    assert!(has_label(window, "函数参数", cx));
    press(window, "escape", cx);
    assert!(!has_label(window, "函数参数", cx));
    assert_eq!(shown(&book, "C10", cx), "");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn auto_sum_adds_up_what_is_above_and_show_formulas_shows_them(cx: &mut TestAppContext) {
    let dir = folder("auto-sum", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    // One cell: the formula is typed, for Enter to keep.
    go_to(window, &book, "C7", cx);
    press(window, "alt-=", cx);
    assert_eq!(typed(&book, cx).as_deref(), Some("=SUM(C2:C6)"));
    press(window, "enter", cx);
    assert_eq!(shown(&book, "C7", cx), "8920");
    // A range: the sums go below it at once.
    go_to(window, &book, "G2", cx);
    type_cell(window, "5", cx);
    go_to(window, &book, "G3", cx);
    type_cell(window, "7", cx);
    go_to(window, &book, "G2:G3", cx);
    press(window, "alt-=", cx);
    assert_eq!(formula_at(&book, "G4", cx), "SUM(G2:G3)");
    assert_eq!(shown(&book, "G4", cx), "12");
    // 显示公式, and back.
    press(window, "ctrl-`", cx);
    assert_eq!(shown_in_grid(&book, "E2", cx), "=SUM(B2:D2)");
    press(window, "ctrl-`", cx);
    assert_eq!(shown_in_grid(&book, "E2", cx), "4030");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the grid draws in a cell.
fn shown_in_grid(book: &Entity<WorkbookWindow>, a1: &str, cx: &mut TestAppContext) -> String {
    let at = super::grid::to_cell(a1.parse().unwrap());
    cx.update(|cx| {
        let grid = book.read(cx).grid.read(cx);
        grid.delegate()
            .cell(at, cx)
            .map(|view| view.text.to_string())
            .unwrap_or_default()
    })
}

/// Types `text` into the name box and presses Enter.
fn name_box(window: AnyWindowHandle, text: &str, cx: &mut TestAppContext) {
    let face = gpui_kit::ElementId::from((
        gpui_kit::ElementId::from("formula"),
        gpui_kit::SharedString::from("name-box"),
    ));
    let found = cx
        .update_window(window, |_, window, _| {
            window.try_find(face.clone()).is_some()
        })
        .expect("window is open");
    if found {
        click_id(window, face, cx);
    } else {
        click_label(window, "名称框", cx);
    }
    press(window, "ctrl-a", cx);
    type_text(window, text, cx);
    press(window, "enter", cx);
}

#[gpui_kit::test]
async fn names_name_cells_from_the_name_box_and_the_dialogs(cx: &mut TestAppContext) {
    let dir = folder("names", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    // A new name typed into the name box names the selection.
    go_to(window, &book, "B2:B5", cx);
    name_box(window, "一月", cx);
    let refers = |cx: &mut TestAppContext, name: &str| {
        cx.update(|cx| {
            book.read(cx)
                .sheet_grid(cx)
                .workbook
                .defined_name(name)
                .map(|defined| defined.refers_to.clone())
        })
    };
    assert_eq!(refers(cx, "一月").as_deref(), Some("销售!$B$2:$B$5"));
    // Formulas use it; the name box takes the selection back there.
    go_to(window, &book, "G1", cx);
    type_cell(window, "=SUM(一月)", cx);
    assert_eq!(shown(&book, "G1", cx), "4230");
    go_to(window, &book, "A1", cx);
    name_box(window, "一月", cx);
    assert_eq!(selected(&book, cx), range("B2:B5"));
    // 定义名称, from the 公式 tab: the heading above suggests the name.
    go_to(window, &book, "C2:C5", cx);
    click_label(window, "公式", cx);
    click_id(window, gpui_kit::ElementId::from("define-name"), cx);
    click_id(window, gpui_kit::ElementId::from("apply-name"), cx);
    assert_eq!(refers(cx, "二月").as_deref(), Some("销售!$C$2:$C$5"));
    // 名称管理器 deletes one; the formula then shows #NAME?.
    press(window, "ctrl-f3", cx);
    click_id(
        window,
        gpui_kit::ElementId::NamedInteger("delete-name".into(), 0),
        cx,
    );
    let left = cx.update(|cx| {
        book.read(cx)
            .sheet_grid(cx)
            .workbook
            .names()
            .map(|defined| defined.name.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(left.len(), 1);
    press(window, "escape", cx);
    let _ = std::fs::remove_dir_all(dir);
}

/// The fill handle let go of, as the grid tells the window: `from` dragged
/// to `to`.
fn drag_fill_handle(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    from: &str,
    to: &str,
    cx: &mut TestAppContext,
) {
    let (from, to) = (range(from), range(to));
    cx.update(|cx| {
        let grid = book.read(cx).grid.clone();
        grid.update(cx, |_, cx| {
            cx.emit(neo_ui::grid::GridEvent::FillRequested {
                from: super::grid::to_range(from),
                to: super::grid::to_range(to),
            })
        });
    });
    settle(window, cx);
}

#[gpui_kit::test]
async fn the_fill_handle_carries_series_on_and_cuts_back(cx: &mut TestAppContext) {
    let dir = folder("fill-handle", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path, cx);
    // 一月 to 三月 dragged right carries the months on.
    drag_fill_handle(window, &book, "B1:D1", "B1:G1", cx);
    assert_eq!(shown(&book, "E1", cx), "四月");
    assert_eq!(shown(&book, "G1", cx), "六月");
    // A formula dragged down moves with each copy.
    drag_fill_handle(window, &book, "E2", "E2:E3", cx);
    assert_eq!(formula_at(&book, "E3", cx), "SUM(B3:D3)");
    // Numbers in a column carry on by their step.
    go_to(window, &book, "H2", cx);
    type_cell(window, "10", cx);
    type_cell(window, "20", cx);
    drag_fill_handle(window, &book, "H2:H3", "H2:H5", cx);
    assert_eq!(shown(&book, "H5", cx), "40");
    // Dragged back inside, what it no longer covers is emptied.
    drag_fill_handle(window, &book, "H2:H5", "H2:H3", cx);
    assert_eq!(shown(&book, "H4", cx), "");
    assert_eq!(shown(&book, "H3", cx), "20");
    // Each is one step back.
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "H5", cx), "40");
    let _ = std::fs::remove_dir_all(dir);
}

/// The app's own look has motion on, so a mouse wheel's notches scroll the
/// sheet eased: the path where the wheel once crashed the window, which the
/// other tests, with motion off, do not take.
#[gpui_kit::test]
async fn a_mouse_wheel_scrolls_the_sheet_with_motion_on(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    // Tests run with the system's reduced motion on; the app's users mostly
    // do not have it.
    cx.update(|cx| {
        cx.set_reduce_motion(false);
        neo_look::choose(Look::default().with_motion(Motion::Full), cx);
    });
    settle(window, cx);
    assert_eq!(cx.update(|cx| neo_look::motion(cx)), Motion::Full);
    let a1 = |cx: &mut TestAppContext| {
        cx.update(|cx| book.read(cx).grid.read(cx).cell_bounds(GridCell::new(0, 0)))
    };
    let before = a1(cx).expect("A1 shows");
    // Three notches down, as a mouse wheel sends them: in lines.
    cx.update_window(window, |_, window, cx| {
        window.scroll(
            "sheet-area",
            gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., -3.)),
            cx,
        )
    })
    .expect("window is open");
    for _ in 0..20 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        settle(window, cx);
    }
    let after = a1(cx);
    assert!(
        after.is_none_or(|after| after.origin.y < before.origin.y),
        "the sheet scrolled: {before:?} then {after:?}"
    );
}

#[gpui_kit::test]
async fn an_unsaved_workbook_is_copied_and_offered_back_after_a_crash(cx: &mut TestAppContext) {
    use crate::recovery::{Autosave, RecoveryDir};
    let dir = folder("recover", cx);
    let path = write_sample(&dir, "报表.kns", WorkbookFormat::Native);
    let (window, book) = open_book(cx).await;
    load(window, &book, path.clone(), cx);
    let recovery = dir.join("recovery");
    let kept = recovery.clone();
    act_book(window, &book, cx, move |this, _, _| {
        this.autosave = Autosave::start(Some(RecoveryDir::at(kept)));
    });
    go_to(window, &book, "A2", cx);
    type_cell(window, "香蕉", cx);
    act_book(window, &book, cx, |this, _, cx| this.autosave(cx));
    act_book(window, &book, cx, |this, _, _| {
        if let Some(autosave) = this.autosave.take() {
            autosave.abandon();
        }
    });
    let (second, other) = open_book(cx).await;
    let kept = recovery.clone();
    act_book(second, &other, cx, move |this, window, cx| {
        this.autosave = Autosave::start(Some(RecoveryDir::at(kept)));
        this.offer_recovery(window, cx);
    });
    cx.update_window(second, |_, window: &mut Window, cx| {
        let at = window.find_by_label("恢复").bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .expect("window is open");
    settle(second, cx);
    assert_eq!(shown(&other, "A2", cx), "香蕉");
    cx.update(|cx| {
        let this = other.read(cx);
        assert!(this.is_modified(cx), "a recovered workbook is unsaved");
        assert_eq!(this.file.as_ref().map(|file| file.path.clone()), Some(path));
    });
    let _ = std::fs::remove_dir_all(dir);
}

fn act_book(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut WorkbookWindow, &mut Window, &mut gpui_kit::Context<WorkbookWindow>),
) {
    cx.update_window(window, |_, window, cx| {
        book.update(cx, |this, cx| f(this, window, cx))
    })
    .expect("window is open");
    settle(window, cx);
}

/// The text the formula bar has for the active cell.
fn bar_text(book: &Entity<WorkbookWindow>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        let grid = book.read(cx).grid.read(cx);
        grid.edit().read(cx).text(cx).to_string()
    })
}

fn has_label(window: AnyWindowHandle, label: &str, cx: &mut TestAppContext) -> bool {
    cx.update_window(window, |_, window: &mut Window, _| {
        !window.find_all_by_label(label).is_empty()
    })
    .expect("window is open")
}

fn select_range(
    window: AnyWindowHandle,
    book: &Entity<WorkbookWindow>,
    a1: &str,
    cx: &mut TestAppContext,
) {
    let range = range(a1);
    select_lines(
        window,
        book,
        Some((range.start.row, range.end.row)),
        Some((range.start.col, range.end.col)),
        cx,
    );
}

#[gpui_kit::test]
async fn ctrl_shift_enter_fills_the_cells_selected_with_one_formula(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    for (at, text) in [("A1", "1"), ("A2", "2"), ("A3", "3")] {
        go_to(window, &book, at, cx);
        type_cell(window, text, cx);
    }
    select_range(window, &book, "C1:C4", cx);
    begin_typing(window, &book, "=A1:A3*10", cx);
    press(window, "ctrl-shift-enter", cx);
    assert_eq!(typed(&book, cx), None);
    let column = |cx: &mut TestAppContext| {
        ["C1", "C2", "C3", "C4"]
            .map(|at| shown(&book, at, cx))
            .join(" ")
    };
    assert_eq!(column(cx), "10 20 30 #N/A");
    assert_eq!(selected(&book, cx), range("C1:C4"));
    // Each of its cells shows it, in braces.
    for at in ["C1", "C3", "C4"] {
        go_to(window, &book, at, cx);
        assert_eq!(bar_text(&book, cx), "{=A1:A3*10}", "{at}");
    }
    // Looked at and left, it stays as it is.
    press(window, "f2 enter", cx);
    assert_eq!(column(cx), "10 20 30 #N/A");

    // A part of it cannot be typed over, cleared, or cut out of its rows.
    go_to(window, &book, "C2", cx);
    begin_typing(window, &book, "5", cx);
    press(window, "enter", cx);
    assert_eq!(
        typed(&book, cx).as_deref(),
        Some("5"),
        "still open, saying why"
    );
    press(window, "escape", cx);
    select_range(window, &book, "C2:D3", cx);
    press(window, "delete", cx);
    let told = cx.update_window(window, |_, window, cx| {
        gpui_kit::component::WindowExt::notifications(window, cx).len()
    });
    assert_eq!(told.expect("window is open"), 1, "says why not");
    assert_eq!(column(cx), "10 20 30 #N/A");
    assert!(!cx.update(|cx| book.read(cx).grid.read(cx).delegate().can_redo()));

    // Entered anew from any of its cells, with or without the braces.
    go_to(window, &book, "C3", cx);
    begin_typing(window, &book, "=A1:A3+1", cx);
    press(window, "ctrl-shift-enter", cx);
    assert_eq!(column(cx), "2 3 4 #N/A");
    begin_typing(window, &book, "{=SUM(A1:A3)}", cx);
    press(window, "ctrl-shift-enter", cx);
    assert_eq!(column(cx), "6 6 6 6");
    press(window, "ctrl-z", cx);
    assert_eq!(column(cx), "2 3 4 #N/A");

    // Nothing else takes a part of it either: a paste, a fill, a row put in
    // or taken out, a sort.
    let steps =
        |cx: &mut TestAppContext| cx.update(|cx| book.read(cx).grid.read(cx).delegate().revision());
    let made = steps(cx);
    select_range(window, &book, "A1:B2", cx);
    press(window, "ctrl-c", cx);
    go_to(window, &book, "B3", cx);
    press(window, "ctrl-v", cx);
    select_range(window, &book, "C2:C6", cx);
    press(window, "ctrl-d", cx);
    select_lines(window, &book, Some((2, 2)), None, cx);
    act_book(window, &book, cx, |book, window, cx| {
        book.shift_lines(super::lines::Axis::Rows, true, window, cx);
        book.shift_lines(super::lines::Axis::Rows, false, window, cx);
        book.sort_with(range("A1:D4"), Default::default(), window, cx);
    });
    assert_eq!(column(cx), "2 3 4 #N/A");
    assert_eq!(steps(cx), made);

    // Neither does an AI tool.
    let refused = cx.update(|cx| {
        book.read(cx).grid.clone().update(cx, |grid, _| {
            let grid = grid.delegate_mut();
            let sheet = grid.sheet;
            let by = crate::file_window::By::Agent("AI".into());
            grid.edit_by(by, |tx| tx.set_input(sheet, "C2".parse().unwrap(), "5"))
        })
    });
    assert!(refused.is_err());
    assert_eq!(column(cx), "2 3 4 #N/A");
    assert_eq!(steps(cx), made);

    // All of it at once can go, and come back.
    select_range(window, &book, "C1:C4", cx);
    press(window, "delete", cx);
    assert_eq!(column(cx), "   ");
    press(window, "ctrl-z", cx);
    assert_eq!(column(cx), "2 3 4 #N/A");

    // Text typed with Ctrl+Shift+Enter is text.
    go_to(window, &book, "E1", cx);
    begin_typing(window, &book, "一", cx);
    press(window, "ctrl-shift-enter", cx);
    assert_eq!(shown(&book, "E1", cx), "一");
    // One cell: an array formula of one value.
    go_to(window, &book, "E2", cx);
    begin_typing(window, &book, "=SUM(A1:A3*A1:A3)", cx);
    press(window, "ctrl-shift-enter", cx);
    assert_eq!(shown(&book, "E2", cx), "14");
    assert_eq!(bar_text(&book, cx), "{=SUM(A1:A3*A1:A3)}");
    // Typed without them, it is an ordinary formula again.
    begin_typing(window, &book, "=SUM(A1:A3)", cx);
    press(window, "enter", cx);
    go_to(window, &book, "E2", cx);
    assert_eq!(bar_text(&book, cx), "=SUM(A1:A3)");
}

#[gpui_kit::test]
async fn arrays_spill_over_the_cells_around_their_formula(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "B2", cx);
    type_cell(window, "=SEQUENCE(3,2)", cx);
    assert_eq!(shown(&book, "B2", cx), "1");
    assert_eq!(shown(&book, "C4", cx), "6");
    // Its cells show where the array ends while one of them is active, and
    // the formula it is from.
    let edges = |a1: &str, cx: &mut TestAppContext| {
        let at = super::grid::to_cell(a1.parse().unwrap());
        cx.update(|cx| {
            let grid = book.read(cx).grid.read(cx);
            let look = grid.delegate().cell(at, cx).and_then(|view| view.look);
            look.map_or([false; 4], |look| {
                let borders = &look.borders;
                [borders.left, borders.top, borders.right, borders.bottom]
                    .map(|line| line.is_some())
            })
        })
    };
    go_to(window, &book, "C3", cx);
    assert_eq!(edges("C3", cx), [false, false, true, false]);
    assert_eq!(edges("B2", cx), [true, true, false, false]);
    assert_eq!(bar_text(&book, cx), "=SEQUENCE(3,2)");
    // Looking at that formula there does not put it there.
    press(window, "f2 enter", cx);
    assert_eq!(shown(&book, "B2", cx), "1");
    go_to(window, &book, "A1", cx);
    assert_eq!(edges("C3", cx), [false; 4]);
    // Something typed in the way.
    go_to(window, &book, "C3", cx);
    type_cell(window, "x", cx);
    assert_eq!(shown(&book, "B2", cx), "#SPILL!");
    assert_eq!(shown(&book, "C4", cx), "");
    press(window, "ctrl-z", cx);
    assert_eq!(shown(&book, "C4", cx), "6");
    // The status bar counts what was spilled too.
    cx.update(|cx| {
        let grid = book.read(cx).grid.read(cx);
        let all = super::grid::to_range(range("B2:C4"));
        let all = neo_ui::grid::GridSelection::range(all.start, all.end);
        let summary = grid.delegate().summary(&all);
        assert_eq!((summary.count, summary.sum), (6, 21.));
    });
}

#[gpui_kit::test]
async fn formulas_wait_for_f9_if_told_to(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "A1", cx);
    type_cell(window, "1", cx);
    go_to(window, &book, "B1", cx);
    type_cell(window, "=A1*2", cx);
    click_label(window, "公式", cx);
    click_label(window, "计算选项", cx);
    click_menu_item(window, "手动", cx);
    go_to(window, &book, "A1", cx);
    type_cell(window, "5", cx);
    assert_eq!(shown(&book, "B1", cx), "2");
    assert!(cx.update(|cx| book.read(cx).sheet_grid(cx).workbook.is_stale()));
    press(window, "f9", cx);
    assert_eq!(shown(&book, "B1", cx), "10");
    go_to(window, &book, "A1", cx);
    type_cell(window, "6", cx);
    // The status bar says so, and calculates too.
    click_id(window, "status-stale".into(), cx);
    assert_eq!(shown(&book, "B1", cx), "12");
    // What is saved has been calculated.
    go_to(window, &book, "A1", cx);
    type_cell(window, "7", cx);
    act_book(window, &book, cx, |this, _, cx| {
        this.calculate_before_saving(cx)
    });
    assert_eq!(shown(&book, "B1", cx), "14");
    let saved = cx.update(|cx| book.read(cx).sheet_grid(cx).workbook_to_save());
    assert!(saved.calculation().manual);
}

#[gpui_kit::test]
async fn a_file_that_comes_out_wrong_leaves_a_copy_and_says_where(cx: &mut TestAppContext) {
    use crate::recovery::{Autosave, RecoveryDir};
    let dir = folder("wrong", cx);
    let path = write_sample(&dir, "报表.xlsx", WorkbookFormat::Xlsx);
    let (window, book) = open_book(cx).await;
    load(window, &book, path.clone(), cx);
    let recovery = dir.join("recovery");
    let kept = recovery.clone();
    act_book(window, &book, cx, move |this, _, _| {
        this.autosave = Autosave::start(Some(RecoveryDir::at(kept)));
    });
    go_to(window, &book, "A2", cx);
    type_cell(window, "香蕉", cx);
    go_to(window, &book, "D9", cx);
    act_book(window, &book, cx, |this, window, cx| {
        let fault = kernova_format::XlsxFault {
            sheet: Some(this.sheet_grid(cx).current_sheet().name().to_owned()),
            cell: Some("A2".parse().unwrap()),
            detail: "cell".into(),
        };
        let error = kernova_format::XlsxError::Check(fault).into();
        let file = this.file.clone().unwrap();
        this.could_not_save(error, &file, false, window, cx);
    });
    assert!(has_label(
        window,
        "“报表.xlsx”没有存上，原来的文件没有动",
        cx
    ));
    click_label(window, "去看这一格", cx);
    assert_eq!(bar_text(&book, cx), "香蕉");
    act_book(window, &book, cx, |this, _, _| {
        if let Some(autosave) = this.autosave.take() {
            autosave.abandon();
        }
    });
    let orphans = RecoveryDir::at(recovery).orphans();
    let sheet = |book: &Workbook| book.sheets()[0].id();
    let copy = orphans[0].load_workbook().unwrap();
    assert_eq!(copy.display(sheet(&copy), "A2".parse().unwrap()), "香蕉");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui_kit::test]
async fn a_circle_is_said_and_can_be_iterated(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "C3", cx);
    type_cell(window, "=C3+1", cx);
    assert_eq!(shown(&book, "C3", cx), "#CIRC!");
    assert!(has_label(window, "循环引用：C3", cx));
    go_to(window, &book, "A1", cx);
    click_id(window, "status-circle".into(), cx);
    assert_eq!(cx.update(|cx| book.read(cx).active_cell(cx)), "C3");
    click_label(window, "公式", cx);
    click_label(window, "计算选项", cx);
    click_menu_item(window, "迭代计算…", cx);
    click_id(window, "iterate".into(), cx);
    click_id(window, "apply-iteration".into(), cx);
    assert_eq!(shown(&book, "C3", cx), "100");
    assert!(!has_label(window, "循环引用：C3", cx));
    press(window, "f9", cx);
    assert_eq!(shown(&book, "C3", cx), "200");
    assert!(modified(&book, cx));
}

#[gpui_kit::test]
async fn colours_picked_from_the_theme_change_with_it(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "B2", cx);
    type_cell(window, "字", cx);
    go_to(window, &book, "B2", cx);
    click_label(window, "填充颜色选项", cx);
    click_label(window, "着色 1，淡色 80%", cx);
    let fill = |cx: &mut TestAppContext| style_at(&book, "B2", cx).fill.expect("a fill");
    let first = fill(cx);
    let theme = first.theme_color().expect("a colour of the theme");
    assert_eq!(theme.slot, kernova_sheet::ThemeSlot::Accent1);
    // The button does the same again, and says so.
    go_to(window, &book, "B3", cx);
    click_label(window, "填充颜色", cx);
    assert_eq!(style_at(&book, "B3", cx).fill, Some(first));
    // With another theme it is another colour, in the grid too.
    let looked = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let grid = book.read(cx).grid.read(cx);
            let at = super::grid::to_cell("B2".parse().unwrap());
            grid.delegate()
                .cell(at, cx)
                .and_then(|view| view.look.as_ref()?.fill)
        })
    };
    let before = looked(cx);
    act_book(window, &book, cx, |book, _, cx| {
        book.grid.update(cx, |grid, cx| {
            // Whatever fonts this computer has.
            grid.delegate_mut().set_letters(std::rc::Rc::default());
            let mut theme = kernova_sheet::Theme::default();
            theme.colors.accents[0] = kernova_sheet::Color::rgb(0xC0, 0x10, 0x10);
            theme.fonts.body.latin = "Georgia".to_owned();
            theme.fonts.body.east_asian = "宋体".to_owned();
            let sheet = grid.delegate().sheet;
            grid.delegate_mut()
                .edit(|tx| {
                    tx.set_theme(theme)?;
                    tx.update_style(sheet, range("B2:B3"), |style| {
                        style.font = Some(kernova_sheet::ThemeFonts::BODY_LATIN.to_owned());
                    })
                })
                .unwrap();
            cx.notify();
        })
    });
    assert_ne!(fill(cx).to_hex(), first.to_hex());
    assert_ne!(looked(cx), before);
    // One of the theme's fonts is two: Chinese has its own.
    let font = |a1: &str, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let grid = book.read(cx).grid.read(cx);
            let at = super::grid::to_cell(a1.parse().unwrap());
            let look = grid.delegate().cell(at, cx).and_then(|view| view.look);
            look.and_then(|look| look.font.clone())
                .map(|name| name.to_string())
        })
    };
    assert_eq!(font("B2", cx).as_deref(), Some("宋体"));
    assert_eq!(font("B3", cx).as_deref(), Some("Georgia"));
}

#[gpui_kit::test]
async fn the_grid_has_the_keys_again_after_a_dialog_from_a_menu(cx: &mut TestAppContext) {
    let (window, book) = open_book(cx).await;
    go_to(window, &book, "B2", cx);
    click_label(window, "公式", cx);
    click_label(window, "计算选项", cx);
    click_menu_item(window, "迭代计算…", cx);
    assert!(has_label(window, "最多迭代次数", cx));
    press(window, "escape", cx);
    assert!(!has_label(window, "最多迭代次数", cx));
    press(window, "down right", cx);
    assert_eq!(active(&book, cx), "C3".parse().unwrap());
}

// ----- A big sheet -------------------------------------------------------------

/// How long things take in a sheet of a million cells: run in release with
/// `cargo test --release --bin kernova a_million -- --ignored --nocapture`.
#[ignore = "for reading how long it takes"]
#[gpui_kit::test]
async fn a_million_cells_in_the_window(cx: &mut TestAppContext) {
    use std::time::Instant;
    let (window, book) = open_book(cx).await;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    act_book(window, &book, cx, |book, _, cx| {
        book.grid.update(cx, |grid, cx| {
            let grid = grid.delegate_mut();
            let sheet = grid.sheet;
            grid.edit(|tx| {
                for row in 0..100_000u32 {
                    let mixed = row.wrapping_mul(2_654_435_761) >> 7;
                    let words = ["北京", "上海", "广州", "深圳", "成都", "杭州", "武汉"];
                    let texts = [
                        row.to_string(),
                        words[(mixed % 7) as usize].to_owned(),
                        (mixed % 100_000).to_string(),
                        format!("{}.{:02}", mixed % 900, mixed % 97),
                        format!("2026-{:02}-{:02}", mixed % 12 + 1, mixed % 28 + 1),
                        format!("客户 {}", mixed % 5000),
                        format!("=C{0}*D{0}", row + 1),
                        (mixed % 3).to_string(),
                        "x".to_owned(),
                        (row % 50).to_string(),
                    ];
                    for (col, text) in texts.iter().enumerate() {
                        tx.set_input(sheet, CellRef::new(row, col as u32), text)?;
                    }
                }
                Ok(())
            })
            .unwrap();
            cx.notify();
        })
    });
    println!("filled in {:.0} ms", ms(start));
    let draw = |cx: &mut TestAppContext| {
        let start = Instant::now();
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .expect("window is open");
        ms(start)
    };
    let mut frames = Vec::new();
    for step in 0..40u32 {
        cx.update(|cx| {
            book.read(cx).grid.clone().update(cx, |grid, cx| {
                grid.scroll_to(GridCell::new(step * 2_477, 0), cx);
            })
        });
        frames.push(draw(cx));
    }
    frames.sort_by(f64::total_cmp);
    println!(
        "a frame while scrolling: {:.1} ms, the slowest {:.1}",
        frames[20], frames[39]
    );
    select_range(window, &book, "A1:J100000", cx);
    println!(
        "a frame with all selected: {:.1} ms",
        draw(cx).min(draw(cx))
    );
    go_to(window, &book, "C5", cx);
    let timed = |what: &str,
                 cx: &mut TestAppContext,
                 f: &dyn Fn(
        &mut WorkbookWindow,
        &mut Window,
        &mut gpui_kit::Context<WorkbookWindow>,
    )| {
        let start = Instant::now();
        cx.update_window(window, |_, window, cx| {
            book.update(cx, |this, cx| f(this, window, cx))
        })
        .expect("window is open");
        let done = ms(start);
        cx.run_until_parked();
        let settled = ms(start);
        println!(
            "{what}: {done:.1} ms, with what follows {settled:.1}, then a frame {:.1}",
            draw(cx)
        );
    };
    let key = |line, descending| kernova_sheet::SortOptions {
        keys: vec![kernova_sheet::SortKey { line, descending }],
        ..Default::default()
    };
    timed("sorting by numbers", cx, &|book, window, cx| {
        book.sort_with(range("A1:J100000"), key(2, false), window, cx)
    });
    timed("sorting by text", cx, &|book, window, cx| {
        book.sort_with(range("A1:J100000"), key(5, true), window, cx)
    });
    timed("taking it back", cx, &|book, window, cx| {
        book.undo(&super::UndoEdit, window, cx)
    });
    go_to(window, &book, "B5", cx);
    timed("filtering by a value", cx, &|book, window, cx| {
        book.filter_by_active_value(window, cx)
    });
    timed("the list of a column", cx, &|book, window, cx| {
        book.ask_column_filter(window, cx)
    });
    press(window, "escape", cx);
    timed("all of it again", cx, &|book, window, cx| {
        book.toggle_filter(window, cx)
    });
    select_lines(window, &book, Some((50, 50)), None, cx);
    timed("a row in", cx, &|book, window, cx| {
        book.shift_lines(super::lines::Axis::Rows, true, window, cx)
    });
    timed("a row out", cx, &|book, window, cx| {
        book.shift_lines(super::lines::Axis::Rows, false, window, cx)
    });
    select_range(window, &book, "A1:J20000", cx);
    timed("bold", cx, &|book, window, cx| {
        book.restyle(window, cx, |style| style.bold = true)
    });
    go_to(window, &book, "C5", cx);
    timed("one number", cx, &|book, _, cx| {
        book.grid.update(cx, |grid, cx| {
            let sheet = grid.delegate().sheet;
            let at = CellRef::new(4, 2);
            let grid = grid.delegate_mut();
            grid.edit(|tx| tx.set_input(sheet, at, "77")).unwrap();
            cx.notify();
        })
    });
    let start = Instant::now();
    type_cell(window, "12345", cx);
    println!("typing a number: {:.1} ms", ms(start));
}

#[gpui_kit::test]
async fn recovered_copy_never_overwrites_a_changed_source(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("external.kns");
    let orphan = crate::recovery::abandoned_copy(&path, crate::recovery::CopyKind::Workbook);
    write_sample(
        dir.path(),
        path.file_name().unwrap().to_str().unwrap(),
        WorkbookFormat::Native,
    );
    let before = std::fs::read(&path).unwrap();
    let (win, v) = open_book(cx).await;
    act_book(win, &v, cx, move |s, w, cx| s.recover_one(orphan, w, cx));
    press(win, "ctrl-s", cx);
    cx.simulate_new_path_selection(|_| None);
    settle(win, cx);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    press(win, "ctrl-s", cx);
    let recovered = path.with_file_name(format!(
        "copy.{}",
        path.extension().unwrap().to_str().unwrap()
    ));
    cx.simulate_new_path_selection(|_| Some(recovered.clone()));
    settle(win, cx);
    assert!(recovered.is_file());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[gpui_kit::test]
async fn csv_warns_when_only_a_note_would_be_lost(cx: &mut TestAppContext) {
    let dir = folder("note-to-csv", cx);
    let mut wb = Workbook::new();
    let id = wb.active();
    wb.edit(Origin::User, |tx| {
        tx.set_input(id, CellRef::new(0, 0), "draft")?;
        tx.set_note(
            id,
            CellRef::new(0, 0),
            Some(kernova_sheet::Note {
                author: "Ada".into(),
                text: kernova_slides::TextBody::from_text("This note should survive"),
                ..Default::default()
            }),
        )?;
        Ok(())
    })
    .unwrap();
    let path = dir.join("note.kns");
    let csv = dir.join("out.csv");
    kernova_format::workbook::save(&path, WorkbookFormat::Native, &wb).unwrap();
    let (w, b) = open_book(cx).await;
    load(w, &b, path, cx);
    let n = cx.read(|cx| {
        b.read(cx).sheet_grid(cx).workbook.sheets()[0]
            .props()
            .notes
            .len()
    });
    press(w, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(csv.clone()));
    settle(w, cx);
    assert_eq!(n, 1);
    assert!(kernova_format::workbook::loses_in_csv(&wb));
    assert!(!csv.exists());
    press(w, "escape", cx);
    assert!(!csv.exists());
}

#[gpui_kit::test]
async fn completed_output_names_require_overwrite_consent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (w, v) = open_book(cx).await;
    type_cell(w, "new book", cx);
    let dest = dir.path().join("budget.v2.kns");
    let noext = dir.path().join("budget.v2");
    std::fs::write(&dest, b"existing-data").unwrap();
    let existing = dir.path().join("budget.kns");
    std::fs::write(&existing, b"existing-data").unwrap();
    press(w, "f12", cx);
    cx.simulate_new_path_selection(|_| Some(noext.clone()));
    settle(w, cx);
    assert_eq!(std::fs::read(&existing).unwrap(), b"existing-data");
    assert_eq!(std::fs::read(&dest).unwrap(), b"existing-data");
    assert!(!noext.exists());
    press(w, "escape", cx);
    let pdf = dir.path().join("other.pdf");
    std::fs::write(&pdf, b"existing-pdf").unwrap();
    act_book(w, &v, cx, |s, w, cx| s.export_pdf(w, cx));
    cx.simulate_new_path_selection(|_| Some(dir.path().join("other")));
    settle(w, cx);
    assert_eq!(std::fs::read(&pdf).unwrap(), b"existing-pdf");
    press(w, "escape", cx);
    assert_eq!(std::fs::read(&pdf).unwrap(), b"existing-pdf");
}

#[gpui_kit::test]
async fn cut_preserves_subsequent_input(cx: &mut TestAppContext) {
    paste_snapshot("ctrl-x", cx).await;
}
#[gpui_kit::test]
async fn copy_pastes_the_original_value(cx: &mut TestAppContext) {
    paste_snapshot("ctrl-c", cx).await;
}
async fn paste_snapshot(key: &str, cx: &mut TestAppContext) {
    let _d = folder(key, cx);
    let (w, b) = open_book(cx).await;
    go_to(w, &b, "A1", cx);
    type_cell(w, "before", cx);
    assert_eq!(shown(&b, "A1", cx), "before");
    go_to(w, &b, "A1", cx);
    press(w, key, cx);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|v| v.text()));
    go_to(w, &b, "A1", cx);
    type_cell(w, "after", cx);
    assert_eq!(shown(&b, "A1", cx), "after");
    go_to(w, &b, "C2", cx);
    let pasted = cx.update(|cx| cx.read_from_clipboard().and_then(|v| v.text()));
    press(w, "ctrl-v", cx);
    assert_eq!(copied.as_deref(), Some("before\r\n"));
    assert_eq!(pasted, copied);
    assert_eq!(shown(&b, "A1", cx), "after");
    assert_eq!(shown(&b, "C2", cx), "before");
}

#[gpui_kit::test]
async fn identical_external_text_cannot_move_the_cut_range(cx: &mut TestAppContext) {
    let _dir = folder("foreign-clipboard", cx);
    let (w, b) = open_book(cx).await;
    type_cell(w, "same", cx);
    go_to(w, &b, "A1", cx);
    press(w, "ctrl-x", cx);
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("same\r\n".into())));
    go_to(w, &b, "C2", cx);
    press(w, "ctrl-v", cx);
    assert_eq!(shown(&b, "A1", cx), "same");
    assert_eq!(shown(&b, "C2", cx), "same");
}
