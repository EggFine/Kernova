//! Charts in a workbook: the 插入 tab with its 图表 group, 图表设计 for the
//! chart selected, and Alt+F1, which draws the cells selected as columns at
//! once.
//!
//! A new chart shows the cells selected, or the block of filled cells round
//! the one selected.

#[cfg(test)]
mod tests;

use super::objects::Trial;
use super::{WorkbookWindow, find, grid};
use crate::charts::{self, ChartHost, ChartLook, ChartMenus, Choice, Purpose, Start};
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_chart::{Chart, ChartKind};
use kernova_editor::chart_view::ChartSketch;
use kernova_sheet::{Anchor, CellRange, Frame, Object, ObjectId, ObjectKind, SeriesIn};
use neo_ui::Toast;
use neo_ui::ribbon::{RibbonButton, RibbonGroup};
use std::collections::HashMap;

actions!(kernova_workbook_charts, [InsertChartNow, ChangeChartKind]);

pub(super) const INSERT: &str = "insert";
pub(super) const CHART_DESIGN: &str = "chart-design";

/// How large a new chart is, in pixels at 100%, as Excel makes it.
const NEW_CHART: (f32, f32) = (480.0, 288.0);
/// And the size of its text, in points.
const CHART_TEXT: f32 = 9.0;

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "alt-f1",
        InsertChartNow,
        Some(super::CONTEXT),
    )]);
}

impl WorkbookWindow {
    /// The only object selected, if it is a chart.
    pub(super) fn chosen_chart(&self, cx: &App) -> Option<ObjectId> {
        let chosen = self.chosen_objects(cx);
        let [id] = chosen[..] else {
            return None;
        };
        let sheet = self.sheet_grid(cx).current_sheet();
        sheet.object(id)?.chart().map(|_| id)
    }

    /// The table a new chart shows: the cells selected, or the block of
    /// filled cells round the one selected.
    fn chart_cells(&self, cx: &App) -> CellRange {
        let grid = self.sheet_grid(cx);
        let selected = self.grid.read(cx).selection().last();
        match selected.is_cell() {
            true => find::current_region(grid.current_sheet(), grid::to_ref(selected.start)),
            false => grid::to_cell_range(selected),
        }
    }

    /// The chart asked for, as it is kept in the file.
    fn drawn_as(&self, purpose: Purpose, choice: &Choice, cx: &App) -> Option<Chart> {
        let grid = self.sheet_grid(cx);
        let book = &grid.workbook;
        match purpose {
            Purpose::Insert => {
                let cells = self.chart_cells(cx);
                let first = match choice.parts.is_empty() {
                    true => choice.kind,
                    false => ChartKind::ColumnClustered,
                };
                let mut of = book.chart_range(grid.sheet, cells, first)?;
                if choice.turned {
                    of.series_in = match of.series_in {
                        SeriesIn::Rows => SeriesIn::Columns,
                        SeriesIn::Columns => SeriesIn::Rows,
                    };
                }
                let chart = book.new_chart(&of, first, CHART_TEXT)?;
                Some(choice.dress(chart))
            }
            Purpose::Change => {
                let sheet = grid.current_sheet();
                let mut chart = sheet.object(self.chosen_chart(cx)?)?.chart()?.clone();
                // Some kinds go by the values.
                book.fill_chart(&mut chart, sheet.id());
                Some(choice.dress(chart))
            }
        }
    }

    /// The groups of 插入.
    pub(super) fn insert_groups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        let quick = RibbonGroup::new("quick-chart", "推荐图表")
            .icon(IconName::ChartNoAxesCombined)
            .child(
                RibbonButton::new("suggest-chart", IconName::ChartNoAxesCombined, "智能选图")
                    .tooltip("根据选区的数据类型选择散点图、折线图、条形图或柱形图")
                    .on_click(cx.listener(|this, _, w, cx| {
                        let area = this.chart_cells(cx);
                        let book = this.sheet_grid(cx);
                        let kind = recommended(&book.workbook, book.sheet, area);
                        charts::put(this, Purpose::Insert, &Choice::of(kind), w, cx);
                    })),
            );
        vec![charts::group(self, window, cx), quick]
    }

    /// The groups of 图表设计.
    pub(super) fn chart_design_groups(&mut self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let change = RibbonButton::new(
            "change-chart-kind",
            IconName::ChartNoAxesCombined,
            "更改图表类型",
        )
        .tooltip("更改图表类型：标题、颜色和数据都留着，只换画法")
        .on_click(
            cx.listener(|this, _, window, cx| this.change_chart_kind(&ChangeChartKind, window, cx)),
        );
        vec![
            RibbonGroup::new("chart-kind", "类型")
                .icon(IconName::ChartNoAxesCombined)
                .child(change),
        ]
    }

    pub(super) fn change_chart_kind(
        &mut self,
        _: &ChangeChartKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chosen_chart(cx).is_some() {
            charts::open_dialog(self, Purpose::Change, Start::Now, window, cx);
        }
    }

    fn insert_chart_now(
        &mut self,
        _: &InsertChartNow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let columns = Choice::of(ChartKind::ColumnClustered);
        charts::put(self, Purpose::Insert, &columns, window, cx);
    }

    pub(super) fn chart_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(Self::insert_chart_now))
            .on_action(cx.listener(Self::change_chart_kind))
    }
}

impl ChartHost for WorkbookWindow {
    fn chart_menus(&mut self) -> &mut ChartMenus {
        &mut self.chart_menus
    }

    fn chart_look(&self, purpose: Purpose, cx: &App) -> ChartLook {
        let grid = self.sheet_grid(cx);
        let theme = grid.workbook.theme();
        let sheet = grid.current_sheet();
        let changed = (purpose == Purpose::Change)
            .then(|| sheet.object(self.chosen_chart(cx)?))
            .flatten();
        let size = changed.map_or(NEW_CHART, |object| {
            let frame = super::objects::frame_box(&sheet.object_frame(object));
            (frame.width.max(1.0) as f32, frame.height.max(1.0) as f32)
        });
        ChartLook {
            colors: theme.colors.clone(),
            family: (
                theme.fonts.body.latin.clone(),
                theme.fonts.body.east_asian.clone(),
            ),
            fonts: self.objects.fonts(),
            size,
        }
    }

    fn make_chart(&self, purpose: Purpose, choice: &Choice, cx: &App) -> Option<Chart> {
        let mut chart = self.drawn_as(purpose, choice, cx)?;
        let grid = self.sheet_grid(cx);
        grid.workbook.dress_chart(&mut chart, grid.sheet);
        Some(chart)
    }

    fn put_chart(
        &mut self,
        purpose: Purpose,
        choice: &Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_typing(window, cx);
        self.show_trial(None, cx);
        let Some(chart) = self.drawn_as(purpose, choice, cx) else {
            return;
        };
        if purpose == Purpose::Change {
            if let Some(id) = self.chosen_chart(cx) {
                self.edit_objects(window, cx, |tx| {
                    tx.update_object(id, |object| {
                        if let ObjectKind::Chart(own) = &mut object.kind {
                            **own = chart;
                        }
                        Ok(())
                    })
                });
                self.focus_sheet(window, cx);
            }
            return;
        }
        let frame = self.new_chart_frame();
        let anchor = Anchor::Cells {
            from: Default::default(),
            to: Default::default(),
        };
        let object = Object::new("", anchor, ObjectKind::Chart(Box::new(chart)));
        self.add_objects(vec![(object, frame)], HashMap::new(), window, cx);
    }

    fn show_trial(&mut self, trial: Option<(Purpose, ChartSketch)>, cx: &mut Context<Self>) {
        let trial = trial.and_then(|(purpose, sketch)| {
            let instead = match purpose {
                Purpose::Insert => None,
                Purpose::Change => Some(self.chosen_chart(cx)?),
            };
            Some(Trial {
                sketch,
                frame: self.new_chart_frame(),
                instead,
            })
        });
        if trial.is_some() || self.objects.trial.is_some() {
            self.objects.trial = trial;
            cx.notify();
        }
    }

    fn say(&mut self, title: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let toast = Toast::error(text.to_owned()).title(title.to_owned());
        self.notify(toast, window, cx);
    }

    fn chart_now(&self, cx: &App) -> Option<Choice> {
        let sheet = self.sheet_grid(cx).current_sheet();
        let chart = sheet.object(self.chosen_chart(cx)?)?.chart()?;
        Some(match chart.kind() {
            Some(kind) => Choice::of(kind),
            None => Choice {
                parts: chart.parts()?,
                ..Choice::of(ChartKind::ColumnLine)
            },
        })
    }

    fn can_turn(&self, purpose: Purpose) -> bool {
        purpose == Purpose::Insert
    }
}

impl WorkbookWindow {
    /// Where a new chart goes: in the middle of what is in view.
    fn new_chart_frame(&self) -> Frame {
        let (width, height) = NEW_CHART;
        self.in_view((f64::from(width), f64::from(height)))
    }
}

fn recommended(
    book: &kernova_sheet::Workbook,
    sheet: kernova_sheet::SheetId,
    area: CellRange,
) -> ChartKind {
    use kernova_sheet::{CellRef, Value};
    let mut numeric = 0;
    let mut lengthy = 0;
    let mut count = 0;
    for row in area.start.row.saturating_add(1)..=area.end.row.min(area.start.row + 64) {
        match book.value(sheet, CellRef::new(row, area.start.col)) {
            Value::Number(_) => {
                count += 1;
                numeric += 1;
            }
            Value::Text(text) => {
                count += 1;
                if text.chars().count() > 7 {
                    lengthy += 1;
                }
            }
            _ => {}
        }
    }
    if count > 1 && numeric == count && area.cols() == 2 {
        ChartKind::Scatter
    } else if lengthy > 1 {
        ChartKind::BarClustered
    } else if count > 7 {
        ChartKind::LineMarkers
    } else {
        ChartKind::ColumnClustered
    }
}
