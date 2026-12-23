//! Charts put into a sheet as a person does it: from the ribbon, the
//! keyboard and the dialog.

use super::super::WorkbookWindow;
use super::super::grid::SheetGrid;
use super::super::tests::{click_label, go_to, open_book, press, settle};
use super::{CHART_DESIGN, INSERT};
use crate::charts::{self, Choice, Purpose, Start};
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kernova_chart::ChartKind;
use kernova_sheet::{Object, Origin, Workbook};
use std::time::Duration;

struct Test {
    window: AnyWindowHandle,
    book: Entity<WorkbookWindow>,
}

/// Four products over the quarters, a share price, and words alone.
const TABLES: [(&str, &str); 3] = [
    (
        "A1",
        "产品 一季度 二季度 三季度 四季度\n手机 1250 1460 1380 1720\n平板 680 720 810 940\n手表 320 410 530 610\n耳机 540 590 620 780\n音箱 130 160 150 210",
    ),
    (
        "A10",
        "日期 量 开 高 低 收\n2026/3/2 90 10 12 9 11\n2026/3/3 80 14 15 10 12\n2026/3/4 99 12 12 8 9",
    ),
    ("A20", "只有 字\n没有 数"),
];

impl Test {
    async fn open(cx: &mut TestAppContext) -> Self {
        let mut workbook = Workbook::new();
        let sheet = workbook.active();
        workbook
            .edit(Origin::User, |tx| {
                for (corner, text) in TABLES {
                    let corner: kernova_sheet::CellRef = corner.parse().unwrap();
                    for (row, line) in text.lines().enumerate() {
                        for (col, cell) in line.split(' ').enumerate() {
                            let at = kernova_sheet::CellRef::new(
                                corner.row + row as u32,
                                corner.col + col as u32,
                            );
                            tx.set_input(sheet, at, cell)?;
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
        let (window, book) = open_book(cx).await;
        cx.update_window(window, |_, _, cx| {
            book.update(cx, |book, cx| {
                book.grid.update(cx, |grid, cx| {
                    *grid.delegate_mut() = SheetGrid::new(workbook);
                    SheetGrid::push_shape(grid, cx);
                    grid.refresh(cx);
                });
                cx.notify();
            })
        })
        .unwrap();
        settle(window, cx);
        Test { window, book }
    }

    fn select(&self, a1: &str, cx: &mut TestAppContext) {
        go_to(self.window, &self.book, a1, cx);
    }

    fn objects(&self, cx: &mut TestAppContext) -> Vec<Object> {
        cx.update(|cx| {
            let sheet = self.book.read(cx).sheet_grid(cx).current_sheet();
            sheet.objects().into_iter().cloned().collect()
        })
    }

    /// The kinds of the charts on the sheet.
    fn kinds(&self, cx: &mut TestAppContext) -> Vec<Option<ChartKind>> {
        let objects = self.objects(cx);
        let charts = objects.iter().filter_map(|object| object.chart());
        charts.map(|chart| chart.kind()).collect()
    }

    fn put(&self, purpose: Purpose, choice: &Choice, cx: &mut TestAppContext) {
        cx.update_window(self.window, |_, window, cx| {
            self.book.update(cx, |book, cx| {
                charts::put(book, purpose, choice, window, cx)
            })
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn undo(&self, cx: &mut TestAppContext) {
        cx.update(|cx| {
            self.book.update(cx, |book, cx| {
                book.grid
                    .update(cx, |grid, _| assert!(grid.delegate_mut().undo()))
            })
        });
    }

    fn point_at(&self, label: &str, cx: &mut TestAppContext) {
        cx.update_window(self.window, |_, window, cx| {
            let at = window.find_by_label(label).bounds().center();
            window.pointer_move(at, None, cx);
        })
        .unwrap();
        settle(self.window, cx);
    }

    fn tried(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| self.book.read(cx).objects.trial.is_some())
    }

    fn dialog_open(&self, cx: &mut TestAppContext) -> bool {
        cx.update_window(self.window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    }
}

#[gpui_kit::test]
async fn every_kind_goes_in_and_becomes_others_a_step_each(cx: &mut TestAppContext) {
    let test = Test::open(cx).await;
    let mut selected = "";
    for (at, kind) in ChartKind::ALL.iter().enumerate() {
        // A price needs its own columns.
        let cells = match kind {
            ChartKind::StockHighLowClose => "D10:F13",
            ChartKind::StockOpenHighLowClose => "C10:F13",
            ChartKind::StockVolumeOpenHighLowClose => "A10:F13",
            _ => "A1:E6",
        };
        if cells != selected {
            test.select(cells, cx);
            selected = cells;
        }
        test.put(Purpose::Insert, &Choice::of(*kind), cx);
        assert_eq!(test.kinds(cx), [Some(*kind)], "{kind:?}");
        let chosen = cx.update(|cx| test.book.read(cx).chosen_chart(cx));
        assert_eq!(chosen, Some(test.objects(cx)[0].id));
        // Into one further on, where the data has enough series for it.
        let other = ChartKind::ALL[(at + 13) % ChartKind::ALL.len()];
        let before = test.objects(cx);
        test.put(Purpose::Change, &Choice::of(other), cx);
        let now = test.kinds(cx)[0];
        assert!(
            now == Some(other) || now == Some(*kind),
            "{kind:?} {other:?} {now:?}"
        );
        if now != Some(*kind) {
            test.undo(cx);
        }
        assert_eq!(test.objects(cx), before, "{kind:?} {other:?}");
        test.undo(cx);
        assert_eq!(test.objects(cx), [], "{kind:?}");
    }
}

#[gpui_kit::test]
async fn a_kind_the_pointer_rests_on_is_shown_and_not_put_in(cx: &mut TestAppContext) {
    let test = Test::open(cx).await;
    test.select("B2", cx);
    click_label(test.window, "插入", cx);
    assert_eq!(cx.update(|cx| test.book.read(cx).home.tab), INSERT);
    click_label(test.window, "柱形图", cx);
    let changes = cx.update(|cx| test.book.read(cx).sheet_grid(cx).changes());
    test.point_at("堆积柱形图", cx);
    assert!(!test.tried(cx), "only once it rests there");
    cx.background_executor
        .advance_clock(Duration::from_millis(200));
    settle(test.window, cx);
    assert!(test.tried(cx));
    let shown = cx.update(|cx| test.book.read(cx).objects.trial.as_ref().unwrap().frame);
    let after = cx.update(|cx| test.book.read(cx).sheet_grid(cx).changes());
    assert_eq!((test.objects(cx), after), (vec![], changes));
    // On to the next one: that is shown in its place, and a click puts it
    // where it was shown.
    test.point_at("簇状柱形图", cx);
    cx.background_executor
        .advance_clock(Duration::from_millis(200));
    settle(test.window, cx);
    assert!(test.tried(cx));
    click_label(test.window, "簇状柱形图", cx);
    assert!(!test.tried(cx));
    assert_eq!(test.kinds(cx), [Some(ChartKind::ColumnClustered)]);
    let frame = cx.update(|cx| {
        let sheet = test.book.read(cx).sheet_grid(cx).current_sheet();
        sheet.object_frame(sheet.objects()[0])
    });
    assert_eq!(frame, shown);
}

#[gpui_kit::test]
async fn alt_f1_draws_the_cells_round_the_one_selected(cx: &mut TestAppContext) {
    let test = Test::open(cx).await;
    test.select("C3", cx);
    press(test.window, "alt-f1", cx);
    assert_eq!(test.kinds(cx), [Some(ChartKind::ColumnClustered)]);
    let chart = test.objects(cx)[0].chart().unwrap().clone();
    let mut sources = Vec::new();
    chart
        .clone()
        .each_source(&mut |one| sources.push(one.formula().to_owned()));
    assert!(
        sources.contains(&"Sheet1!$B$2:$B$6".to_owned()),
        "{sources:?}"
    );
    // 图表设计 comes with the chart selected, and goes with it.
    click_label(test.window, "图表设计", cx);
    assert_eq!(cx.update(|cx| test.book.read(cx).home.tab), CHART_DESIGN);
    press(test.window, "escape", cx);
    assert_ne!(cx.update(|cx| test.book.read(cx).home.tab), CHART_DESIGN);
    // Words alone are nothing to draw.
    test.select("A20", cx);
    press(test.window, "alt-f1", cx);
    assert_eq!(test.objects(cx).len(), 1);
}

#[gpui_kit::test]
async fn the_dialog_puts_in_what_is_chosen_in_it(cx: &mut TestAppContext) {
    let test = Test::open(cx).await;
    test.select("A1", cx);
    let open = |purpose: Purpose, start: Start, cx: &mut TestAppContext| {
        cx.update_window(test.window, |_, window, cx| {
            test.book.update(cx, |book, cx| {
                charts::open_dialog(book, purpose, start, window, cx)
            })
        })
        .unwrap();
        settle(test.window, cx);
    };
    // The one recommended first is chosen, and Enter takes it.
    open(Purpose::Insert, Start::Recommended, cx);
    press(test.window, "enter", cx);
    assert!(!test.dialog_open(cx));
    assert_eq!(test.kinds(cx), [Some(ChartKind::ColumnClustered)]);
    // 更改图表类型 starts at what it is, and changes it alone.
    open(Purpose::Change, Start::Now, cx);
    click_label(test.window, "折线图", cx);
    click_label(test.window, "带数据标记的折线图", cx);
    click_label(test.window, "更改", cx);
    assert_eq!(test.kinds(cx), [Some(ChartKind::LineMarkers)]);
    // What the data has not enough of cannot be taken.
    open(Purpose::Change, Start::Now, cx);
    click_label(test.window, "股价图", cx);
    click_label(test.window, "更改", cx);
    assert!(test.dialog_open(cx));
    press(test.window, "escape", cx);
    assert_eq!(test.kinds(cx), [Some(ChartKind::LineMarkers)]);
}
