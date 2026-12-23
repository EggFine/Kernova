//! 插入图表 and 更改图表类型, written once for every window that shows
//! charts: the buttons of the ribbon with a gallery each, what a chart would
//! look like before it is put in, and the dialog with all the kinds.
//!
//! A window says what is particular to its files with [`ChartHost`]: which
//! data a new chart shows, the theme, and how a chart is put in.

mod dialog;
mod gallery;
mod names;
mod parts;
mod pick;
mod tiles;

pub(crate) use gallery::{ChartMenus, group};
use gpui_kit::*;
use kernova_chart::combo::Part;
use kernova_chart::model::{Group, Kind};
use kernova_chart::{Chart, ChartKind, Family};
use kernova_drawing::{Color, ThemeColors};
use kernova_editor::chart_view::ChartSketch;
use kernova_editor::fonts::FontBook;
pub(crate) use parts::{part_name, part_tip};
pub(crate) use pick::{PartDrag, Press, chart_view, hitboxes, paint, press, under};
use std::rc::Rc;
use std::time::Duration;

/// Charts that take longer to draw than one of so many numbers in a line
/// are not drawn before they are put in: it would hold up the menu.
pub(crate) const MOST_TRIED: usize = 20_000;

/// How long the pointer rests on a kind before it is tried.
const REST: Duration = Duration::from_millis(150);

/// Whether a chart is put in, or the one selected becomes another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Insert,
    Change,
}

/// The chart asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    pub(crate) kind: ChartKind,
    /// 自定义组合: how each series is drawn. Empty for the kind as it is.
    pub(crate) parts: Vec<Part>,
    /// Whether the other side of the table makes the series than it would
    /// by itself.
    pub(crate) turned: bool,
}

impl Choice {
    pub(crate) fn of(kind: ChartKind) -> Self {
        Choice {
            kind,
            parts: Vec::new(),
            turned: false,
        }
    }

    /// A chart of the data, drawn as is chosen.
    pub(crate) fn dress(&self, chart: Chart) -> Chart {
        match self.parts.is_empty() {
            true => chart.as_kind(self.kind),
            false => chart.combined(&self.parts),
        }
    }
}

/// What charts take from the file they are in.
#[derive(Clone)]
pub(crate) struct ChartLook {
    pub(crate) colors: ThemeColors,
    /// The theme's body fonts, Latin and East Asian.
    pub(crate) family: (String, String),
    pub(crate) fonts: Rc<FontBook>,
    /// How large a chart is, in pixels at 100%: a new one, or the one to
    /// change.
    pub(crate) size: (f32, f32),
}

impl ChartLook {
    pub(crate) fn sketch(&self, chart: &Chart, window: &Window) -> ChartSketch {
        ChartSketch::new(
            chart,
            self.size,
            &self.colors.palette(false),
            (&self.family.0, &self.family.1),
            &self.fonts,
            window.text_system(),
        )
    }
}

/// A window whose files hold charts.
pub(crate) trait ChartHost: Sized + 'static {
    fn chart_menus(&mut self) -> &mut ChartMenus;

    fn chart_look(&self, purpose: Purpose, cx: &App) -> ChartLook;

    /// The chart asked for with what it would show; `None` where there is
    /// no number to show.
    fn make_chart(&self, purpose: Purpose, choice: &Choice, cx: &App) -> Option<Chart>;

    /// Puts the chart asked for in, or makes the one selected into it, as
    /// one step to undo.
    fn put_chart(
        &mut self,
        purpose: Purpose,
        choice: &Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    /// Shows a chart where it would go, without changing the file; `None`
    /// takes it away again.
    fn show_trial(&mut self, trial: Option<(Purpose, ChartSketch)>, cx: &mut Context<Self>);

    /// Says something in a corner of the window.
    fn say(&mut self, title: &str, text: &str, window: &mut Window, cx: &mut Context<Self>);

    /// What the chart to change is now.
    fn chart_now(&self, cx: &App) -> Option<Choice>;

    /// Whether a table's other side can make the series.
    fn can_turn(&self, purpose: Purpose) -> bool;
}

/// How long a chart takes to draw: how many numbers it shows, each side of
/// a body counting for itself.
pub(crate) fn size_of(chart: &Chart) -> usize {
    let series = chart.series();
    let numbers: usize = series.map(|(_, one)| one.values.values.len()).sum();
    let surface = |group: &Group| matches!(group.kind, Kind::Surface(_));
    numbers
        * match chart.view {
            _ if chart.groups.iter().any(surface) => 60,
            Some(_) => 6,
            None => 1,
        }
}

/// The choice as the data allows it: the table's other side makes the series
/// where only so there are as many as a kind needs. `Err` says what it
/// needs; `None` stands for data without a number.
fn fitting(
    choice: &Choice,
    can_turn: bool,
    make: &dyn Fn(&Choice) -> Option<Chart>,
) -> Option<Result<Choice, &'static str>> {
    let columns = |turned: bool| {
        make(&Choice {
            turned,
            ..Choice::of(ChartKind::ColumnClustered)
        })
    };
    let wanted = match lacks(choice, &columns(choice.turned)?) {
        None => return Some(Ok(choice.clone())),
        Some(wanted) => wanted,
    };
    let turned = Choice {
        turned: !choice.turned,
        ..choice.clone()
    };
    let other = columns(turned.turned).filter(|_| can_turn);
    let fits = other.is_some_and(|plain| lacks(choice, &plain).is_none());
    Some(if fits { Ok(turned) } else { Err(wanted) })
}

/// What a kind still needs of the data, where this has too little of it.
/// `plain` is the data as columns.
fn lacks(choice: &Choice, plain: &Chart) -> Option<&'static str> {
    if !choice.parts.is_empty() {
        return None;
    }
    let kind = choice.kind;
    use ChartKind::*;
    let series = plain.series().count();
    let points = plain.series().map(|(_, one)| one.values.values.len());
    let points = points.max().unwrap_or(0);
    let enough = match kind {
        StockHighLowClose => series == 3,
        StockOpenHighLowClose | StockVolumeHighLowClose => series == 4,
        StockVolumeOpenHighLowClose => series == 5,
        _ if kind.family() == Family::Surface => series > 1 && points > 1,
        _ if kind.family() == Family::Combo => series > 1,
        _ => true,
    };
    if enough {
        return None;
    }
    Some(match kind.family() {
        Family::Stock => names::kind_use(kind),
        Family::Combo => "组合图要两个以上的系列。",
        _ => "曲面图要两个以上的系列，每个系列两个以上的数。",
    })
}

/// Puts a chart of a kind in, or says why there is nothing to draw.
pub(crate) fn put<H: ChartHost>(
    host: &mut H,
    purpose: Purpose,
    choice: &Choice,
    window: &mut Window,
    cx: &mut Context<H>,
) {
    let make = |choice: &Choice| host.make_chart(purpose, choice, cx);
    match fitting(choice, host.can_turn(purpose), &make) {
        Some(Ok(choice)) => host.put_chart(purpose, &choice, window, cx),
        Some(Err(wanted)) => {
            let title = format!("这些数据画不成{}", names::kind_name(choice.kind));
            host.say(&title, wanted, window, cx);
        }
        None => host.say(
            "这里没有能画的数据",
            "先选中有数字的单元格，再插入图表。",
            window,
            cx,
        ),
    }
}

pub(crate) use dialog::{Start, open as open_dialog};

/// The colour a series is seen in, for a list of them.
fn series_color(chart: &Chart, at: usize) -> Color {
    let listed = chart.listed();
    listed
        .get(at)
        .map(|(group, series)| chart.shown_color(group, series))
        .unwrap_or(Color::BLACK)
}
