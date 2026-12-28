//! What a chart is: its data, and how each of its parts is to look.
//!
//! The model follows DrawingML's charts (`c:chartSpace`, and `cx:chartSpace`
//! for the newer kinds) piece by piece, so that a chart read from an Office
//! file goes back into one as it was. What a file leaves out is `None` here
//! and drawn as Office draws it by itself.

use kernova_drawing::style::{Effects, Fill, Outline};
use kernova_drawing::{Color, Share, ThemeSlot};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// A chart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Chart {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<Title>,
    /// The kinds of chart on the plot area, each with its series: one for
    /// most charts, more for a combination.
    pub groups: Vec<Group>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<Axis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legend: Option<Legend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_table: Option<DataTable>,
    /// The chart area: everything behind the chart.
    #[serde(skip_serializing_if = "is_default")]
    pub area: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub plot_area: Look,
    /// Where the plot area was put by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plot_place: Option<Place>,
    /// How all text is written that does not say otherwise.
    #[serde(skip_serializing_if = "is_default")]
    pub text: TextLook,
    /// The colours series take in turn; the theme's accents when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Color>,
    #[serde(skip_serializing_if = "is_default")]
    pub blanks: Blanks,
    /// Whether rows and columns hidden in the workbook are drawn all the
    /// same (显示隐藏行列中的数据).
    #[serde(skip_serializing_if = "is_default")]
    pub hidden_cells: bool,
    /// How the plot is turned, for charts in three dimensions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<View>,
    /// What stands around a chart in three dimensions.
    #[serde(skip_serializing_if = "is_default")]
    pub walls: Walls,
    #[serde(skip_serializing_if = "is_default")]
    pub rounded_corners: bool,
    /// Whether dates count from 1904 rather than 1900.
    #[serde(skip_serializing_if = "is_default")]
    pub date1904: bool,
}

impl Chart {
    /// The principal solid colour to use when exporting without the source
    /// theme. Prefer an explicit point or series style over the chart palette.
    pub fn series_ink(&self, group: &Group, series: &Series, point: Option<usize>) -> Color {
        let ink = |look: &Look| {
            if crate::look::is_linear(&group.kind) {
                look.line.as_ref()?.ink.color()
            } else {
                look.fill.as_ref()?.color()
            }
        };
        point
            .and_then(|i| series.points.get(&(i as u32)))
            .and_then(|p| ink(&p.look))
            .or_else(|| ink(&series.look))
            .unwrap_or_else(|| crate::look::own_color(self, group, series, point))
    }

    /// Every series with the group it is in, in the order they are drawn.
    pub fn series(&self) -> impl Iterator<Item = (&Group, &Series)> {
        self.groups
            .iter()
            .flat_map(|group| group.series.iter().map(move |series| (group, series)))
    }

    pub fn series_mut(&mut self) -> impl Iterator<Item = &mut Series> {
        self.groups.iter_mut().flat_map(|group| &mut group.series)
    }

    pub fn axis(&self, id: u32) -> Option<&Axis> {
        self.axes.iter().find(|axis| axis.id == id)
    }

    /// Goes through everything that comes from cells: what a formula such
    /// as `Sheet1!$B$2:$B$5` gives. What was typed in is left out.
    pub fn each_source(&mut self, f: &mut dyn FnMut(Sourced<'_>)) {
        let mut found = |sourced: Sourced<'_>| {
            if !sourced.formula().is_empty() {
                f(sourced);
            }
        };
        for series in self.groups.iter_mut().flat_map(|group| &mut group.series) {
            found(Sourced::Name(&mut series.name));
            found(Sourced::Categories(&mut series.categories));
            found(Sourced::Numbers(&mut series.values));
            found(Sourced::Numbers(&mut series.sizes));
            for bars in &mut series.errors {
                if let ErrorAmount::Custom { plus, minus } = &mut bars.amount {
                    found(Sourced::Numbers(plus));
                    found(Sourced::Numbers(minus));
                }
            }
            if let Some(labels) = &mut series.labels {
                found(Sourced::Labels(labels));
            }
        }
        let axes = self.axes.iter_mut().filter_map(|axis| axis.title.as_mut());
        for title in self.title.iter_mut().chain(axes) {
            if let Words::Linked { source, text } = &mut title.words {
                found(Sourced::Words { source, text });
            }
        }
    }
}

/// A part of a chart that shows what cells hold.
#[derive(Debug)]
pub enum Sourced<'a> {
    Name(&'a mut Name),
    Categories(&'a mut Categories),
    Numbers(&'a mut Numbers),
    /// The words of data labels taken from cells.
    Labels(&'a mut DataLabels),
    Words {
        source: &'a mut String,
        text: &'a mut String,
    },
}

impl Sourced<'_> {
    /// The formula that says where the cells are; empty where there is
    /// none.
    pub fn formula(&self) -> &str {
        match self {
            Sourced::Name(name) => &name.source,
            Sourced::Categories(Categories::Names { source, .. }) => source,
            Sourced::Categories(Categories::Numbers(numbers)) => &numbers.source,
            Sourced::Numbers(numbers) => &numbers.source,
            Sourced::Labels(labels) => &labels.source,
            Sourced::Words { source, .. } => source,
        }
    }

    pub fn formula_mut(&mut self) -> &mut String {
        match self {
            Sourced::Name(name) => &mut name.source,
            Sourced::Categories(Categories::Names { source, .. }) => source,
            Sourced::Categories(Categories::Numbers(numbers)) => &mut numbers.source,
            Sourced::Numbers(numbers) => &mut numbers.source,
            Sourced::Labels(labels) => &mut labels.source,
            Sourced::Words { source, .. } => source,
        }
    }

    /// Forgets what the cells held, which whoever draws the chart reads
    /// anew.
    pub fn clear(&mut self) {
        match self {
            Sourced::Name(name) => name.text.clear(),
            Sourced::Categories(Categories::Names { levels, .. }) => levels.clear(),
            Sourced::Categories(Categories::Numbers(numbers)) => numbers.values.clear(),
            Sourced::Numbers(numbers) => numbers.values.clear(),
            Sourced::Labels(labels) => labels.from_cells.clear(),
            Sourced::Words { text, .. } => text.clear(),
        }
    }
}

/// What is drawn for a point that has no value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Blanks {
    #[default]
    Gap,
    Zero,
    /// The line goes on from the point before to the point after.
    Span,
}

/// How a part of a chart is filled and outlined. `None` is as Office draws
/// it by itself; no fill or no line at all is [`Fill::None`], for a line as
/// its ink.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Look {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<Outline>,
    #[serde(skip_serializing_if = "is_default")]
    pub effects: Effects,
}

impl Look {
    /// Neither fill nor line.
    pub fn nothing() -> Self {
        Look {
            fill: Some(Fill::None),
            line: Some(no_line()),
            effects: Effects::default(),
        }
    }

    pub fn filled(fill: impl Into<Fill>) -> Self {
        Look {
            fill: Some(fill.into()),
            line: Some(no_line()),
            effects: Effects::default(),
        }
    }

    pub fn lined(line: Outline) -> Self {
        Look {
            fill: Some(Fill::None),
            line: Some(line),
            effects: Effects::default(),
        }
    }
}

/// A line that is not drawn.
pub fn no_line() -> Outline {
    Outline::new(Fill::None, 0)
}

/// How text is written. `None` is as the chart's text, or as Office writes
/// it by itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TextLook {
    /// The font for Latin letters; the theme's body font by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub east_asian: Option<String>,
    /// In points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Turned clockwise, in degrees from -90 to 90.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f32>,
}

impl TextLook {
    pub fn sized(size: f32) -> Self {
        TextLook {
            size: Some(size),
            ..TextLook::default()
        }
    }

    /// This look, with what it does not say taken from `under`.
    pub fn over(&self, under: &TextLook) -> TextLook {
        TextLook {
            family: self.family.clone().or_else(|| under.family.clone()),
            east_asian: self.east_asian.clone().or_else(|| under.east_asian.clone()),
            size: self.size.or(under.size),
            bold: self.bold.or(under.bold),
            italic: self.italic.or(under.italic),
            color: self.color.or(under.color),
            rotation: self.rotation.or(under.rotation),
        }
    }
}

/// A place given by hand, as shares of the chart's width and height. What
/// is `None` stays where it is by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Place {
    /// From the chart's left edge; or, when `moved`, from where it would
    /// be by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Whether `x` and `y` move it from its own place.
    #[serde(skip_serializing_if = "is_default")]
    pub moved: bool,
    /// For the plot area: whether the place is without the axes' labels.
    #[serde(skip_serializing_if = "is_default")]
    pub inner: bool,
}

// ----- Text ----------------------------------------------------------------

/// A piece of a title in one format. Line breaks are `\n`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Run {
    pub text: String,
    #[serde(skip_serializing_if = "is_default")]
    pub look: TextLook,
}

/// What a title says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Words {
    /// The only series' name, or else the words Office puts there to be
    /// typed over.
    #[default]
    Auto,
    Typed(Vec<Run>),
    /// What a cell says, and where the cell is.
    Linked {
        source: String,
        text: String,
    },
}

/// The title of a chart or of an axis.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Title {
    pub words: Words,
    /// Over the plot area, rather than above it.
    #[serde(skip_serializing_if = "is_default")]
    pub overlay: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub text: TextLook,
}

impl Title {
    pub fn typed(text: impl Into<String>) -> Self {
        Title {
            words: Words::Typed(vec![Run {
                text: text.into(),
                look: TextLook::default(),
            }]),
            ..Title::default()
        }
    }

    /// The same in the plain weight Office gives the titles one adds to a
    /// new chart; by themselves they are bold.
    pub fn plain(text: impl Into<String>) -> Self {
        Title {
            text: TextLook {
                bold: Some(false),
                ..TextLook::default()
            },
            ..Title::typed(text)
        }
    }
}

// ----- Data ----------------------------------------------------------------

/// Numbers of a series, with the cells they came from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Numbers {
    /// Such as `Sheet1!$B$2:$B$5`; empty for numbers typed in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// How they are written, as a number format code; empty for General.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub format: String,
    /// `None` for an empty cell.
    pub values: Vec<Option<f64>>,
}

impl Numbers {
    pub fn new(values: impl IntoIterator<Item = f64>) -> Self {
        Numbers {
            values: values.into_iter().map(Some).collect(),
            ..Numbers::default()
        }
    }

    pub fn get(&self, index: usize) -> Option<f64> {
        self.values
            .get(index)
            .copied()
            .flatten()
            .filter(|value| value.is_finite())
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// What a series' points are named by along the category axis, or, for a
/// scatter chart, its x values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Categories {
    /// Names, in one level or more: the first level is the one next to the
    /// axis, those after it group it.
    Names {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        source: String,
        levels: Vec<Vec<Option<String>>>,
    },
    Numbers(Numbers),
}

impl Default for Categories {
    fn default() -> Self {
        Categories::Names {
            source: String::new(),
            levels: Vec::new(),
        }
    }
}

impl Categories {
    pub fn names<T: Into<String>>(names: impl IntoIterator<Item = T>) -> Self {
        Categories::Names {
            source: String::new(),
            levels: vec![names.into_iter().map(|name| Some(name.into())).collect()],
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Categories::Names { levels, .. } => levels.iter().map(Vec::len).max().unwrap_or(0),
            Categories::Numbers(numbers) => numbers.values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The number at `index`, where the categories are numbers.
    pub fn number(&self, index: usize) -> Option<f64> {
        match self {
            Categories::Names { .. } => None,
            Categories::Numbers(numbers) => numbers.get(index),
        }
    }
}

/// A series' name, and the cell it came from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Name {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub text: String,
}

impl<T: Into<String>> From<T> for Name {
    fn from(text: T) -> Self {
        Name {
            source: String::new(),
            text: text.into(),
        }
    }
}

/// One row of data, and how it is drawn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Series {
    /// Which of the chart's colours it takes by itself (`c:idx`).
    pub id: u32,
    pub name: Name,
    pub categories: Categories,
    pub values: Numbers,
    /// How large each bubble of a bubble chart is.
    #[serde(skip_serializing_if = "Numbers::is_empty")]
    pub sizes: Numbers,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub marker: Marker,
    /// Drawn as one curve rather than straight from point to point.
    #[serde(skip_serializing_if = "is_default")]
    pub smooth: bool,
    /// The colour of bars below zero, when not that of the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inverted: Option<Color>,
    /// How far a pie's slices are pulled out, as a share of its radius.
    #[serde(skip_serializing_if = "is_default")]
    pub explosion: f32,
    /// Points that look unlike the rest, by their index.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub points: BTreeMap<u32, Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<DataLabels>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trendlines: Vec<Trendline>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ErrorBars>,
}

/// How one point differs from its series.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Point {
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker: Option<Marker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explosion: Option<f32>,
    /// For a waterfall: a column from zero, rather than from the one
    /// before.
    #[serde(skip_serializing_if = "is_default")]
    pub total: bool,
}

/// A marker at each point of a line or scatter chart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Marker {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<Symbol>,
    /// In points, from 2 to 72.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
}

impl Marker {
    pub fn none() -> Self {
        Marker {
            symbol: Some(Symbol::None),
            ..Marker::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Symbol {
    None,
    Circle,
    Dash,
    Diamond,
    Dot,
    Plus,
    Square,
    Star,
    Triangle,
    X,
}

impl Symbol {
    /// Those that series take in turn by themselves.
    pub const AUTO: [Symbol; 9] = [
        Symbol::Diamond,
        Symbol::Square,
        Symbol::Triangle,
        Symbol::X,
        Symbol::Star,
        Symbol::Circle,
        Symbol::Plus,
        Symbol::Dot,
        Symbol::Dash,
    ];
}

// ----- Kinds of chart ------------------------------------------------------

/// Series drawn in one way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Group {
    pub kind: Kind,
    pub series: Vec<Series>,
    /// The axes it is drawn against: the category (or x) axis, then the
    /// value axis; for charts with depth the series axis third. Empty for
    /// pies and other charts without axes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<u32>,
    /// Whether the points of an only series take a colour each.
    #[serde(skip_serializing_if = "is_default")]
    pub vary_colors: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<DataLabels>,
}

impl Kind {
    /// Whether a chart of this kind shows its first series alone, as
    /// Office's do, whatever others the data has.
    pub fn shows_one(&self) -> bool {
        matches!(
            self,
            Kind::Waterfall { .. }
                | Kind::Funnel { .. }
                | Kind::Treemap { .. }
                | Kind::Sunburst
                | Kind::Histogram(_)
                | Kind::Pareto(_)
        )
    }
}

/// How series that share a category stand to each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Grouping {
    /// Side by side for bars, one before the other for lines and areas.
    #[default]
    Standard,
    Stacked,
    /// Stacked, each stack as high as the whole.
    Percent,
}

/// What a kind of chart is and what only it has.
// There are one or two to a chart, so their size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Bar(Bars),
    Line(Lines),
    Area(Areas),
    Pie(Pie),
    /// A pie whose smallest slices are drawn apart, as a second pie or as a
    /// stack.
    PieOfPie(PieOfPie),
    Scatter,
    Bubble(Bubbles),
    Radar {
        filled: bool,
    },
    Surface(Surface),
    Treemap {
        parents: ParentLabels,
    },
    Sunburst,
    Histogram(Bins),
    /// A histogram in falling order with a line that adds the columns up;
    /// over categories, or over bins.
    Pareto(Option<Bins>),
    Boxes(Boxes),
    Waterfall {
        /// Lines from each column to the next.
        connectors: bool,
    },
    Funnel {
        /// The room between bars, as a share of a bar.
        gap: f32,
    },
}

impl Default for Kind {
    fn default() -> Self {
        Kind::Bar(Bars::default())
    }
}

/// The body of a column in three dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Body {
    #[default]
    Box,
    Cylinder,
    Cone,
    Pyramid,
    /// Cut off where its value ends, on the way to the end of the axis.
    ConeToMax,
    PyramidToMax,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bars {
    /// From left to right, rather than upwards.
    #[serde(skip_serializing_if = "is_default")]
    pub sideways: bool,
    pub grouping: Grouping,
    /// The room between categories, as a share of a bar's width.
    pub gap: f32,
    /// How much of its neighbour each bar covers, from -1 to 1.
    pub overlap: f32,
    /// Lines between the tops of stacked bars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_lines: Option<Look>,
    /// In three dimensions, with bodies of this form; the room behind them
    /// is `gap_depth`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
    /// One series behind another, on an axis of their own.
    #[serde(skip_serializing_if = "is_default")]
    pub deep: bool,
    pub gap_depth: f32,
}

impl Default for Bars {
    fn default() -> Self {
        Bars {
            sideways: false,
            grouping: Grouping::Standard,
            gap: 1.5,
            overlap: 0.0,
            series_lines: None,
            body: None,
            deep: false,
            gap_depth: 1.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Lines {
    pub grouping: Grouping,
    /// Lines from each point down to the axis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_lines: Option<Look>,
    /// Lines from the highest series to the lowest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high_low_lines: Option<Look>,
    /// Bars from the first series to the last, as stock charts have them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub up_down_bars: Option<UpDownBars>,
    /// Whether it is a stock chart (`c:stockChart`).
    #[serde(skip_serializing_if = "is_default")]
    pub stock: bool,
    /// Ribbons in three dimensions.
    #[serde(skip_serializing_if = "is_default")]
    pub deep: bool,
    /// The room between ribbons, as a share of one's width.
    pub gap_depth: f32,
}

impl Default for Lines {
    fn default() -> Self {
        Lines {
            grouping: Grouping::Standard,
            drop_lines: None,
            high_low_lines: None,
            up_down_bars: None,
            stock: false,
            deep: false,
            gap_depth: 1.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpDownBars {
    pub gap: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub up: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub down: Look,
}

impl Default for UpDownBars {
    fn default() -> Self {
        UpDownBars {
            gap: 1.5,
            up: Look::default(),
            down: Look::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Areas {
    pub grouping: Grouping,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_lines: Option<Look>,
    /// In three dimensions, one behind another when not stacked.
    #[serde(skip_serializing_if = "is_default")]
    pub deep: bool,
    /// The room between them, as a share of one's depth.
    pub gap_depth: f32,
}

impl Default for Areas {
    fn default() -> Self {
        Areas {
            grouping: Grouping::Standard,
            drop_lines: None,
            deep: false,
            gap_depth: 1.5,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pie {
    /// Where the first slice starts, in degrees clockwise from the top.
    #[serde(skip_serializing_if = "is_default")]
    pub start: f32,
    /// A doughnut's hole as a share of its whole; zero for a pie.
    #[serde(skip_serializing_if = "is_default")]
    pub hole: f32,
    /// Lying down in three dimensions.
    #[serde(skip_serializing_if = "is_default")]
    pub deep: bool,
}

/// Which slices go into the second pie.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Split {
    /// Office's own choice: the last third.
    #[default]
    Auto,
    /// The last so many.
    Position(u32),
    /// Those below a value.
    Value(f64),
    /// Those below a share of the whole.
    Percent(f64),
    /// These.
    Points(Vec<u32>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PieOfPie {
    /// The second one a stacked bar rather than a pie.
    pub bar: bool,
    pub split: Split,
    /// The second one's size as a share of the first's.
    pub second_size: f32,
    /// The room between them, as a share of the second one's radius.
    pub gap: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_lines: Option<Look>,
}

impl Default for PieOfPie {
    fn default() -> Self {
        PieOfPie {
            bar: false,
            split: Split::Auto,
            second_size: 0.75,
            gap: 1.0,
            series_lines: Some(Look::default()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bubbles {
    /// How large the largest is against a quarter of the plot's shorter
    /// side.
    pub scale: f32,
    /// Whether the size is a bubble's width, rather than its area.
    #[serde(skip_serializing_if = "is_default")]
    pub by_width: bool,
    /// Whether sizes below zero are drawn, as empty circles.
    #[serde(skip_serializing_if = "is_default")]
    pub show_negative: bool,
    /// Shaded like balls.
    #[serde(skip_serializing_if = "is_default")]
    pub deep: bool,
}

impl Default for Bubbles {
    fn default() -> Self {
        Bubbles {
            scale: 1.0,
            by_width: false,
            show_negative: false,
            deep: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Surface {
    /// Seen from above, rather than from the side.
    pub contour: bool,
    /// Lines only.
    pub wireframe: bool,
    /// Its bands in one colour from light to dark, rather than in the
    /// colours series take in turn.
    #[serde(skip_serializing_if = "is_default")]
    pub graded: bool,
    /// How its bands look, from the lowest, where they say so themselves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<Look>,
}

/// Where a treemap writes the names of its branches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParentLabels {
    None,
    #[default]
    Overlapping,
    Banner,
}

/// How a histogram's values are gathered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bins {
    #[serde(skip_serializing_if = "is_default")]
    pub by: BinBy,
    /// Everything above goes into one bin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overflow: Option<f64>,
    /// Everything up to it goes into one bin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underflow: Option<f64>,
    /// Whether a value on the edge of two bins is in the lower one.
    #[serde(skip_serializing_if = "is_default")]
    pub closed_left: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BinBy {
    /// By Scott's rule, as Excel.
    #[default]
    Auto,
    Width(f64),
    Count(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Boxes {
    /// Every point inside the whiskers as well.
    pub inner_points: bool,
    pub outliers: bool,
    pub mean_marker: bool,
    /// A line through the means of a series.
    pub mean_line: bool,
    /// Whether the median counts for the quartiles.
    pub inclusive: bool,
    pub gap: f32,
}

impl Default for Boxes {
    fn default() -> Self {
        Boxes {
            inner_points: false,
            outliers: true,
            mean_marker: true,
            mean_line: false,
            inclusive: false,
            gap: 1.0,
        }
    }
}

/// How a chart in three dimensions is seen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct View {
    /// From above, in degrees.
    pub elevation: f32,
    /// Turned about the upright, in degrees.
    pub rotation: f32,
    /// The upright axis upright and square to the other two, however it is
    /// turned.
    pub right_angles: bool,
    /// For a view without right angles, as files have it: twice the angle
    /// the chart is seen in, in degrees.
    pub perspective: f32,
    /// The plot's height as a share of its width; what fills its room when
    /// `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Its depth as a share of its width.
    pub depth: f32,
}

impl Default for View {
    fn default() -> Self {
        View {
            elevation: 15.0,
            rotation: 20.0,
            right_angles: true,
            perspective: 30.0,
            height: None,
            depth: 1.0,
        }
    }
}

/// The planes a chart in three dimensions stands on and in front of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Walls {
    #[serde(skip_serializing_if = "is_default")]
    pub floor: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub side: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub back: Look,
}

// ----- Axes ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AxisKind {
    #[default]
    Value,
    /// Names one after another; dates in order where the categories are
    /// dates and `auto` is on.
    Category {
        /// Whether categories that are dates make it a date axis.
        auto: bool,
    },
    Date,
    /// The axis of depth, along the series.
    Series,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    #[default]
    Bottom,
    Left,
    Top,
    Right,
}

impl Side {
    /// Whether an axis there runs from left to right.
    pub fn is_across(self) -> bool {
        matches!(self, Side::Bottom | Side::Top)
    }
}

/// Where on another axis an axis crosses it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Crosses {
    /// At zero, or at the end nearest to it.
    #[default]
    Auto,
    Min,
    Max,
    At(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ticks {
    #[default]
    None,
    Inside,
    Outside,
    Cross,
}

/// Where an axis's labels are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AxisLabels {
    None,
    #[default]
    NextToAxis,
    /// At the low end of the other axis, wherever this one crosses it.
    Low,
    High,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimeUnit {
    #[default]
    Days,
    Months,
    Years,
}

/// Values shown in hundreds, thousands and so on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayUnits {
    /// What each value is divided by.
    pub by: f64,
    /// The label that says so beside the axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Title>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Axis {
    pub id: u32,
    pub kind: AxisKind,
    pub side: Side,
    /// The axis it crosses, and where on that one.
    pub across: u32,
    #[serde(skip_serializing_if = "is_default")]
    pub crosses: Crosses,
    /// Not drawn, though the chart is still measured by it.
    #[serde(skip_serializing_if = "is_default")]
    pub deleted: bool,
    /// From its end to its start.
    #[serde(skip_serializing_if = "is_default")]
    pub reversed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub major: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor: Option<f64>,
    /// The base of a logarithmic axis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<f64>,
    /// For a category axis: whether points are in the middle of their
    /// categories, rather than the first and the last on the ends
    /// (`c:crossBetween`).
    pub between: bool,
    /// Every how many categories a label or a tick is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_every: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick_every: Option<u32>,
    /// How far labels are from the axis, as a share of the usual.
    pub label_offset: f32,
    /// For a date axis, what one step along it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_unit: Option<TimeUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub major_unit: Option<TimeUnit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor_unit: Option<TimeUnit>,
    /// The number format of its labels; `None` for the data's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub major_ticks: Ticks,
    #[serde(skip_serializing_if = "is_default")]
    pub minor_ticks: Ticks,
    #[serde(skip_serializing_if = "is_default")]
    pub labels: AxisLabels,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub major_gridlines: Option<Look>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minor_gridlines: Option<Look>,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub text: TextLook,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<Title>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub units: Option<DisplayUnits>,
    /// Whether categories of several levels are written in one line.
    #[serde(skip_serializing_if = "is_default")]
    pub flat_levels: bool,
}

impl Default for Axis {
    fn default() -> Self {
        Axis {
            id: 0,
            kind: AxisKind::default(),
            side: Side::default(),
            across: 0,
            crosses: Crosses::default(),
            deleted: false,
            reversed: false,
            min: None,
            max: None,
            major: None,
            minor: None,
            log: None,
            between: true,
            label_every: None,
            tick_every: None,
            label_offset: 1.0,
            base_unit: None,
            major_unit: None,
            minor_unit: None,
            format: None,
            major_ticks: Ticks::None,
            minor_ticks: Ticks::None,
            labels: AxisLabels::NextToAxis,
            major_gridlines: None,
            minor_gridlines: None,
            look: Look::default(),
            text: TextLook::default(),
            title: None,
            units: None,
            flat_levels: false,
        }
    }
}

// ----- What goes with the data ---------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LegendSide {
    #[default]
    Right,
    Bottom,
    Left,
    Top,
    TopRight,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Legend {
    pub side: LegendSide,
    #[serde(skip_serializing_if = "is_default")]
    pub overlay: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub text: TextLook,
    /// The entries that were taken out, by their place among all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<u32>,
}

/// The table of the data under the chart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DataTable {
    pub horizontal: bool,
    pub vertical: bool,
    pub outline: bool,
    /// The series' legend keys beside their names.
    pub keys: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub text: TextLook,
}

impl Default for DataTable {
    fn default() -> Self {
        DataTable {
            horizontal: true,
            vertical: true,
            outline: true,
            keys: true,
            look: Look::default(),
            text: TextLook::default(),
        }
    }
}

/// Where a label is by its point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LabelSide {
    /// For a pie: inside where it fits, or else outside.
    BestFit,
    Center,
    InsideEnd,
    InsideBase,
    OutsideEnd,
    Left,
    Right,
    Above,
    Below,
}

/// What labels say and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LabelLook {
    pub value: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub category: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub series: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub percent: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub size: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub key: bool,
    /// Between the things it says; by itself when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separator: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<LabelSide>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub text: TextLook,
}

impl Default for LabelLook {
    fn default() -> Self {
        LabelLook {
            value: true,
            category: false,
            series: false,
            percent: false,
            size: false,
            key: false,
            separator: None,
            side: None,
            format: None,
            look: Look::default(),
            text: TextLook::default(),
        }
    }
}

/// One point's label where it is not as the others.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PointLabel {
    #[serde(skip_serializing_if = "is_default")]
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<LabelLook>,
    /// Words typed in place of the value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Run>,
    /// Moved from where it would be, as shares of the chart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DataLabels {
    pub look: LabelLook,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub points: BTreeMap<u32, PointLabel>,
    /// Lines from labels moved away to their points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leader_lines: Option<Look>,
    /// Words from cells, one to a point (`c15:datalabelsRange`), and the
    /// formula that gives them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub from_cells: Vec<Option<String>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trend {
    #[default]
    Linear,
    Exponential,
    Logarithmic,
    Power,
    /// Of an order from 2 to 6.
    Polynomial(u32),
    /// The average of so many points.
    MovingAverage(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Trendline {
    pub trend: Trend,
    /// Its name in the legend; by itself when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How far it goes on after the last point and before the first, in
    /// categories or in the x axis's own measure.
    #[serde(skip_serializing_if = "is_default")]
    pub forward: f64,
    #[serde(skip_serializing_if = "is_default")]
    pub backward: f64,
    /// Where it is made to cross the value axis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intercept: Option<f64>,
    #[serde(skip_serializing_if = "is_default")]
    pub show_equation: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub show_r_squared: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "is_default")]
    pub text: TextLook,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_place: Option<Place>,
}

/// How long error bars are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorAmount {
    Fixed(f64),
    /// Of each value, in percent.
    Percent(f64),
    /// So many standard deviations about the mean.
    Deviations(f64),
    StandardError,
    /// Up (or right) and down (or left), point by point.
    Custom {
        plus: Numbers,
        minus: Numbers,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorSide {
    #[default]
    Both,
    Plus,
    Minus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBars {
    /// Along the x axis, for scatter and bubble charts.
    #[serde(default, skip_serializing_if = "is_default")]
    pub along_x: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub side: ErrorSide,
    pub amount: ErrorAmount,
    /// Without the short line at each end.
    #[serde(default, skip_serializing_if = "is_default")]
    pub no_caps: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub look: Look,
}

/// The text colour of a theme, `share` as strong: what quiet lines and
/// text are drawn in. Seen through rather than lightened, it is the grey
/// Office's chart styles have on a white page, and as quiet on a dark one.
pub fn soft_text(share: f64) -> Color {
    Color::theme(ThemeSlot::Text1).with_alpha(Share::of(share))
}
