//! The charts one can insert, dressed as Office's own chart styles dress
//! them, and the example data a new one starts with.

use crate::layout::Phrases;
use crate::look::POINT;
use crate::model::*;
use kernova_drawing::style::{Cap, Join, Outline};
use kernova_drawing::{Color, Share, ThemeSlot};

macro_rules! kinds {
    ($($group:ident: $($kind:ident,)*;)*) => {
        /// Every chart type of Office's 插入图表, one for each picture there.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum ChartKind {
            $($($kind,)*)*
        }

        /// The families they are listed in.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Family {
            $($group,)*
        }

        impl ChartKind {
            pub const ALL: &'static [ChartKind] = &[$($(ChartKind::$kind,)*)*];

            pub fn family(self) -> Family {
                match self {
                    $($(ChartKind::$kind)|* => Family::$group,)*
                }
            }
        }

        impl Family {
            pub const ALL: &'static [Family] = &[$(Family::$group,)*];
        }
    };
}

kinds! {
    Column: ColumnClustered, ColumnStacked, ColumnPercent, Column3dClustered,
        Column3dStacked, Column3dPercent, Column3d,;
    Line: Line, LineStacked, LinePercent, LineMarkers, LineMarkersStacked,
        LineMarkersPercent, Line3d,;
    Pie: Pie, Pie3d, PieOfPie, BarOfPie, Doughnut,;
    Bar: BarClustered, BarStacked, BarPercent, Bar3dClustered, Bar3dStacked,
        Bar3dPercent,;
    Area: Area, AreaStacked, AreaPercent, Area3d, Area3dStacked,
        Area3dPercent,;
    Scatter: Scatter, ScatterSmoothMarkers, ScatterSmooth,
        ScatterLinesMarkers, ScatterLines, Bubble, Bubble3d,;
    Stock: StockHighLowClose, StockOpenHighLowClose,
        StockVolumeHighLowClose, StockVolumeOpenHighLowClose,;
    Surface: Surface, SurfaceWireframe, Contour, ContourWireframe,;
    Radar: Radar, RadarMarkers, RadarFilled,;
    Treemap: Treemap,;
    Sunburst: Sunburst,;
    Histogram: Histogram, Pareto,;
    BoxWhisker: BoxWhisker,;
    Waterfall: Waterfall,;
    Funnel: Funnel,;
    Combo: ColumnLine, ColumnLineSecondary, AreaColumn,;
}

/// Rows of data for a new chart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub categories: Categories,
    pub series: Vec<(Name, Numbers)>,
}

const CATEGORY_AXIS: u32 = 1;
const VALUE_AXIS: u32 = 2;
pub(crate) const SECOND_CATEGORY_AXIS: u32 = 3;
pub(crate) const SECOND_VALUE_AXIS: u32 = 4;
const SERIES_AXIS: u32 = 5;

/// The grey of gridlines and axis lines.
pub(crate) fn hairline() -> Outline {
    Outline {
        cap: Cap::Flat,
        ..Outline::new(soft_text(0.15), 3 * POINT / 4)
    }
}

/// A title whose words are still to be typed, in Office's plain weight.
pub(crate) fn new_title(size: f32) -> Title {
    Title {
        text: TextLook {
            size: Some((size * 2.0).round() / 2.0),
            bold: Some(false),
            ..TextLook::default()
        },
        ..Title::default()
    }
}

/// The bars from the first series to the last, light where it rises.
pub(crate) fn up_down_bars() -> UpDownBars {
    let grey = Outline::new(soft_text(0.65), 3 * POINT / 4);
    let look = |fill: Color| Look {
        fill: Some(fill.into()),
        line: Some(grey.clone()),
        ..Look::default()
    };
    UpDownBars {
        gap: 1.5,
        up: look(paper()),
        down: look(Color::theme(ThemeSlot::Text1).lit(0.75, 0.25)),
    }
}

fn paper() -> Color {
    Color::theme(ThemeSlot::Background1)
}

fn axis(id: u32, across: u32, kind: AxisKind, side: Side) -> Axis {
    Axis {
        id,
        across,
        kind,
        side,
        ..Axis::default()
    }
}

/// The axis of names, with a hairline.
fn names(side: Side) -> Axis {
    Axis {
        look: Look::lined(hairline()),
        ..axis(
            CATEGORY_AXIS,
            VALUE_AXIS,
            AxisKind::Category { auto: true },
            side,
        )
    }
}

/// The axis of values: gridlines, and no line of its own.
fn values(side: Side) -> Axis {
    Axis {
        look: Look::nothing(),
        major_gridlines: Some(Look::lined(hairline())),
        ..axis(VALUE_AXIS, CATEGORY_AXIS, AxisKind::Value, side)
    }
}

/// The second value axis, on the other side.
pub(crate) fn second_values() -> [Axis; 2] {
    [
        Axis {
            look: Look::nothing(),
            crosses: Crosses::Max,
            ..axis(
                SECOND_VALUE_AXIS,
                SECOND_CATEGORY_AXIS,
                AxisKind::Value,
                Side::Right,
            )
        },
        Axis {
            deleted: true,
            ..axis(
                SECOND_CATEGORY_AXIS,
                SECOND_VALUE_AXIS,
                AxisKind::Category { auto: true },
                Side::Bottom,
            )
        },
    ]
}

/// How a kind's series are drawn.
#[derive(Clone, Copy)]
enum Dress {
    Body,
    /// Filled, with thin lines in the page's colour between neighbours.
    Parted,
    Line {
        width: i64,
        markers: bool,
        smooth: bool,
    },
    Markers,
    /// Seen through, so that what is behind can be made out.
    Clear,
    Nothing,
}

fn dressed(id: usize, name: Name, categories: Categories, values: Numbers, dress: Dress) -> Series {
    let color = Color::theme(ThemeSlot::ACCENTS[id % 6]);
    let mut series = Series {
        id: id as u32,
        name,
        categories,
        values,
        ..Series::default()
    };
    // Colours beyond the sixth are left to the chart's own order.
    let colored = id < 6;
    let marker = || Marker {
        symbol: Some(Symbol::Circle),
        size: Some(5.0),
        look: if colored {
            Look {
                fill: Some(color.into()),
                line: Some(Outline::new(color, 3 * POINT / 4)),
                ..Look::default()
            }
        } else {
            Look::default()
        },
    };
    let line = |width: i64| Outline {
        cap: Cap::Round,
        join: Join::Round,
        ..Outline::new(color, width)
    };
    match dress {
        Dress::Body => {
            if colored {
                series.look = Look::filled(color);
            }
        }
        Dress::Parted => {
            series.look = Look {
                fill: colored.then(|| color.into()),
                line: Some(Outline::new(paper(), 3 * POINT / 4)),
                ..Look::default()
            };
        }
        Dress::Line {
            width,
            markers,
            smooth,
        } => {
            if colored {
                series.look.line = Some(line(width));
            }
            series.marker = if markers { marker() } else { Marker::none() };
            series.smooth = smooth;
        }
        Dress::Markers => {
            series.look.line = Some(no_line());
            series.marker = marker();
        }
        Dress::Clear => {
            series.look = Look::filled(color.with_alpha(Share::of(0.75)));
        }
        Dress::Nothing => {
            series.look = Look::nothing();
            series.marker = Marker::none();
        }
    }
    series
}

impl Chart {
    /// A new chart of `kind`, as Office makes them: quiet greys around the
    /// data, a title above and the legend under it. `size` is the size of
    /// its text in points; Excel and Word write 9, PowerPoint 12.
    pub fn new(kind: ChartKind, table: &Table, size: f32) -> Chart {
        let all = |dress: Dress| -> Vec<Series> {
            table
                .series
                .iter()
                .enumerate()
                .map(|(i, (name, values))| {
                    dressed(
                        i,
                        name.clone(),
                        table.categories.clone(),
                        values.clone(),
                        dress,
                    )
                })
                .collect()
        };
        let group = |kind: Kind, dress: Dress| Group {
            kind,
            series: all(dress),
            axes: vec![CATEGORY_AXIS, VALUE_AXIS],
            ..Group::default()
        };
        let line = |markers: bool| Dress::Line {
            width: 9 * POINT / 4,
            markers,
            smooth: false,
        };
        let thin = |markers: bool, smooth: bool| Dress::Line {
            width: 3 * POINT / 2,
            markers,
            smooth,
        };
        let mut chart = Chart {
            title: Some(new_title(size * 14.0 / 9.0)),
            legend: Some(Legend {
                side: LegendSide::Bottom,
                ..Legend::default()
            }),
            area: Look {
                fill: Some(paper().into()),
                line: Some(hairline()),
                ..Look::default()
            },
            plot_area: Look::nothing(),
            text: TextLook {
                size: Some(size),
                color: Some(soft_text(0.65)),
                ..TextLook::default()
            },
            axes: vec![names(Side::Bottom), values(Side::Left)],
            ..Chart::default()
        };
        let stacking = |grouping: Grouping| match grouping {
            Grouping::Standard => Dress::Body,
            _ => Dress::Parted,
        };
        let columns = |grouping: Grouping| {
            let kind = Kind::Bar(Bars {
                grouping,
                gap: if grouping == Grouping::Standard {
                    2.19
                } else {
                    1.0
                },
                overlap: if grouping == Grouping::Standard {
                    -0.27
                } else {
                    1.0
                },
                ..Bars::default()
            });
            group(kind, stacking(grouping))
        };
        let solid = |grouping: Grouping, sideways: bool, deep: bool| {
            let kind = Kind::Bar(Bars {
                grouping,
                sideways,
                gap: if sideways && grouping == Grouping::Standard {
                    // Room for labels beside them.
                    0.8
                } else {
                    1.5
                },
                overlap: if grouping == Grouping::Standard {
                    0.0
                } else {
                    1.0
                },
                body: Some(Body::Box),
                deep,
                ..Bars::default()
            });
            group(kind, Dress::Body)
        };
        let lines = |grouping: Grouping, markers: bool| {
            let kind = Kind::Line(Lines {
                grouping,
                ..Lines::default()
            });
            group(kind, line(markers))
        };
        let areas = |grouping: Grouping, deep: bool| {
            let kind = Kind::Area(Areas {
                grouping,
                deep,
                ..Areas::default()
            });
            group(kind, Dress::Body)
        };
        let bars = |grouping: Grouping| {
            let kind = Kind::Bar(Bars {
                sideways: true,
                grouping,
                gap: if grouping == Grouping::Standard {
                    1.82
                } else {
                    0.8
                },
                overlap: if grouping == Grouping::Standard {
                    0.0
                } else {
                    1.0
                },
                ..Bars::default()
            });
            group(kind, stacking(grouping))
        };
        let pie = |kind: Kind| {
            let mut group = group(kind, Dress::Nothing);
            group.axes.clear();
            group.vary_colors = true;
            for series in &mut group.series {
                series.look = Look {
                    line: Some(Outline::new(paper(), 3 * POINT / 2)),
                    ..Look::default()
                };
            }
            group
        };
        use Grouping::{Percent, Stacked, Standard};
        let sideways = |chart: &mut Chart| {
            chart.axes = vec![names(Side::Left), values(Side::Bottom)];
        };
        // An area reaches the ends of its axis.
        let to_the_ends = |chart: &mut Chart| {
            if let Some(axis) = chart.axes.first_mut() {
                axis.between = false;
            }
        };
        let series_axis = |chart: &mut Chart| {
            chart.axes.push(Axis {
                look: Look::nothing(),
                ..axis(SERIES_AXIS, CATEGORY_AXIS, AxisKind::Series, Side::Bottom)
            });
            for group in &mut chart.groups {
                group.axes.push(SERIES_AXIS);
            }
        };
        // Something to stand on, or bodies would seem to float.
        let floor = Walls {
            floor: Look::filled(soft_text(0.06)),
            ..Walls::default()
        };
        let deep_view = View {
            elevation: 15.0,
            rotation: 20.0,
            right_angles: false,
            perspective: 30.0,
            ..View::default()
        };
        match kind {
            ChartKind::ColumnClustered => chart.groups = vec![columns(Standard)],
            ChartKind::ColumnStacked => chart.groups = vec![columns(Stacked)],
            ChartKind::ColumnPercent => chart.groups = vec![columns(Percent)],
            ChartKind::Column3dClustered
            | ChartKind::Column3dStacked
            | ChartKind::Column3dPercent => {
                let grouping = match kind {
                    ChartKind::Column3dClustered => Standard,
                    ChartKind::Column3dStacked => Stacked,
                    _ => Percent,
                };
                chart.groups = vec![solid(grouping, false, false)];
                chart.view = Some(View::default());
            }
            ChartKind::Column3d => {
                chart.groups = vec![solid(Standard, false, true)];
                series_axis(&mut chart);
                chart.view = Some(deep_view);
            }
            ChartKind::Line => chart.groups = vec![lines(Standard, false)],
            ChartKind::LineStacked => chart.groups = vec![lines(Stacked, false)],
            ChartKind::LinePercent => chart.groups = vec![lines(Percent, false)],
            ChartKind::LineMarkers => chart.groups = vec![lines(Standard, true)],
            ChartKind::LineMarkersStacked => chart.groups = vec![lines(Stacked, true)],
            ChartKind::LineMarkersPercent => chart.groups = vec![lines(Percent, true)],
            ChartKind::Line3d => {
                let kind = Kind::Line(Lines {
                    deep: true,
                    ..Lines::default()
                });
                chart.groups = vec![group(kind, Dress::Body)];
                series_axis(&mut chart);
                chart.view = Some(deep_view);
            }
            ChartKind::Pie | ChartKind::Pie3d | ChartKind::Doughnut => {
                chart.groups = vec![pie(Kind::Pie(Pie {
                    hole: if kind == ChartKind::Doughnut {
                        0.6
                    } else {
                        0.0
                    },
                    deep: kind == ChartKind::Pie3d,
                    ..Pie::default()
                }))];
                chart.axes.clear();
                if kind == ChartKind::Pie3d {
                    chart.view = Some(View {
                        elevation: 30.0,
                        rotation: 0.0,
                        right_angles: false,
                        ..View::default()
                    });
                }
            }
            ChartKind::PieOfPie | ChartKind::BarOfPie => {
                chart.groups = vec![pie(Kind::PieOfPie(PieOfPie {
                    bar: kind == ChartKind::BarOfPie,
                    series_lines: Some(Look::lined(Outline::new(soft_text(0.35), 3 * POINT / 4))),
                    ..PieOfPie::default()
                }))];
                chart.axes.clear();
            }
            ChartKind::BarClustered | ChartKind::BarStacked | ChartKind::BarPercent => {
                let grouping = match kind {
                    ChartKind::BarClustered => Standard,
                    ChartKind::BarStacked => Stacked,
                    _ => Percent,
                };
                chart.groups = vec![bars(grouping)];
                sideways(&mut chart);
            }
            ChartKind::Bar3dClustered | ChartKind::Bar3dStacked | ChartKind::Bar3dPercent => {
                let grouping = match kind {
                    ChartKind::Bar3dClustered => Standard,
                    ChartKind::Bar3dStacked => Stacked,
                    _ => Percent,
                };
                chart.groups = vec![solid(grouping, true, false)];
                sideways(&mut chart);
                chart.view = Some(View::default());
            }
            ChartKind::Area | ChartKind::AreaStacked | ChartKind::AreaPercent => {
                let grouping = match kind {
                    ChartKind::Area => Standard,
                    ChartKind::AreaStacked => Stacked,
                    _ => Percent,
                };
                chart.groups = vec![areas(grouping, false)];
                to_the_ends(&mut chart);
            }
            ChartKind::Area3d | ChartKind::Area3dStacked | ChartKind::Area3dPercent => {
                let grouping = match kind {
                    ChartKind::Area3d => Standard,
                    ChartKind::Area3dStacked => Stacked,
                    _ => Percent,
                };
                chart.groups = vec![areas(grouping, true)];
                to_the_ends(&mut chart);
                if grouping == Standard {
                    series_axis(&mut chart);
                    chart.view = Some(deep_view);
                } else {
                    chart.view = Some(View::default());
                }
            }
            ChartKind::Scatter
            | ChartKind::ScatterSmoothMarkers
            | ChartKind::ScatterSmooth
            | ChartKind::ScatterLinesMarkers
            | ChartKind::ScatterLines => {
                let dress = match kind {
                    ChartKind::Scatter => Dress::Markers,
                    ChartKind::ScatterSmoothMarkers => thin(true, true),
                    ChartKind::ScatterSmooth => thin(false, true),
                    ChartKind::ScatterLinesMarkers => thin(true, false),
                    _ => thin(false, false),
                };
                chart.groups = vec![group(Kind::Scatter, dress)];
                chart.axes = x_and_y();
            }
            ChartKind::Bubble | ChartKind::Bubble3d => {
                // Each pair of rows is a series: its values and its sizes.
                let mut made = Vec::new();
                for (i, pair) in table.series.chunks(2).enumerate() {
                    let (name, values) = &pair[0];
                    let categories = table.categories.clone();
                    let mut series =
                        dressed(i, name.clone(), categories, values.clone(), Dress::Clear);
                    if let Some((_, sizes)) = pair.get(1) {
                        series.sizes = sizes.clone();
                    }
                    made.push(series);
                }
                chart.groups = vec![Group {
                    kind: Kind::Bubble(Bubbles {
                        deep: kind == ChartKind::Bubble3d,
                        ..Bubbles::default()
                    }),
                    series: made,
                    axes: vec![CATEGORY_AXIS, VALUE_AXIS],
                    ..Group::default()
                }];
                chart.axes = x_and_y();
            }
            ChartKind::StockHighLowClose
            | ChartKind::StockOpenHighLowClose
            | ChartKind::StockVolumeHighLowClose
            | ChartKind::StockVolumeOpenHighLowClose => stock(&mut chart, kind, all),
            ChartKind::Surface
            | ChartKind::SurfaceWireframe
            | ChartKind::Contour
            | ChartKind::ContourWireframe => {
                let contour = matches!(kind, ChartKind::Contour | ChartKind::ContourWireframe);
                let wireframe = matches!(
                    kind,
                    ChartKind::SurfaceWireframe | ChartKind::ContourWireframe
                );
                let mut group = group(
                    Kind::Surface(Surface {
                        contour,
                        wireframe,
                        graded: true,
                        bands: Vec::new(),
                    }),
                    Dress::Body,
                );
                for series in &mut group.series {
                    series.look = Look::default();
                }
                chart.groups = vec![group];
                series_axis(&mut chart);
                chart.view = Some(if contour {
                    View {
                        elevation: 90.0,
                        rotation: 0.0,
                        perspective: 0.0,
                        right_angles: false,
                        ..View::default()
                    }
                } else {
                    deep_view
                });
            }
            ChartKind::Radar | ChartKind::RadarMarkers | ChartKind::RadarFilled => {
                let filled = kind == ChartKind::RadarFilled;
                let dress = if filled {
                    Dress::Clear
                } else {
                    line(kind == ChartKind::RadarMarkers)
                };
                chart.groups = vec![group(Kind::Radar { filled }, dress)];
                if let Some(axis) = chart.axes.get_mut(1) {
                    axis.look = Look::lined(hairline());
                }
            }
            ChartKind::Treemap | ChartKind::Sunburst => {
                let kind = if kind == ChartKind::Treemap {
                    Kind::Treemap {
                        parents: ParentLabels::Overlapping,
                    }
                } else {
                    Kind::Sunburst
                };
                let mut group = pie(kind);
                group.labels = Some(DataLabels {
                    look: LabelLook {
                        value: false,
                        category: true,
                        ..LabelLook::default()
                    },
                    ..DataLabels::default()
                });
                chart.groups = vec![group];
                chart.axes.clear();
            }
            ChartKind::Histogram | ChartKind::Pareto => {
                let made = if kind == ChartKind::Histogram {
                    Kind::Histogram(Bins::default())
                } else {
                    Kind::Pareto(match table.categories.is_empty() {
                        true => Some(Bins::default()),
                        false => None,
                    })
                };
                chart.groups = vec![group(made, Dress::Body)];
                chart.legend = None;
                if kind == ChartKind::Pareto {
                    chart.axes.extend(second_values());
                    if let Some(group) = chart.groups.first_mut() {
                        group.axes.extend([SECOND_CATEGORY_AXIS, SECOND_VALUE_AXIS]);
                    }
                }
            }
            ChartKind::BoxWhisker => {
                chart.groups = vec![group(Kind::Boxes(Boxes::default()), Dress::Body)];
            }
            ChartKind::Waterfall => {
                let mut group = group(Kind::Waterfall { connectors: true }, Dress::Body);
                for series in &mut group.series {
                    series.look = Look::default();
                    // Where the last is what the others come to, it and what
                    // they start from stand on their own.
                    if crate::recommend::adds_up(&series.values) {
                        let last = series.values.values.len() as u32 - 1;
                        for end in [0, last] {
                            series.points.entry(end).or_default().total = true;
                        }
                    }
                }
                group.labels = Some(DataLabels::default());
                chart.groups = vec![group];
                chart.legend = Some(Legend {
                    side: LegendSide::Top,
                    ..Legend::default()
                });
            }
            ChartKind::Funnel => {
                let mut group = group(Kind::Funnel { gap: 0.06 }, Dress::Body);
                group.labels = Some(DataLabels::default());
                chart.groups = vec![group];
                chart.legend = None;
                chart.axes = vec![
                    Axis {
                        reversed: true,
                        look: Look::nothing(),
                        ..names(Side::Left)
                    },
                    Axis {
                        deleted: true,
                        major_gridlines: None,
                        ..values(Side::Bottom)
                    },
                ];
            }
            ChartKind::ColumnLine | ChartKind::ColumnLineSecondary | ChartKind::AreaColumn => {
                combine(&mut chart, kind, columns(Standard), lines(Standard, false));
            }
        }
        if chart.view.is_some_and(|view| view.elevation < 89.0) && !chart.axes.is_empty() {
            chart.walls = floor;
        }
        chart
    }
}

/// The axes of a scatter chart: values on both, gridlines both ways.
fn x_and_y() -> Vec<Axis> {
    let lined = |axis: Axis| Axis {
        look: Look::lined(Outline::new(soft_text(0.25), 3 * POINT / 4)),
        major_gridlines: Some(Look::lined(hairline())),
        ..axis
    };
    vec![
        lined(axis(
            CATEGORY_AXIS,
            VALUE_AXIS,
            AxisKind::Value,
            Side::Bottom,
        )),
        lined(axis(VALUE_AXIS, CATEGORY_AXIS, AxisKind::Value, Side::Left)),
    ]
}

fn stock(chart: &mut Chart, kind: ChartKind, all: impl Fn(Dress) -> Vec<Series>) {
    let with_volume = matches!(
        kind,
        ChartKind::StockVolumeHighLowClose | ChartKind::StockVolumeOpenHighLowClose
    );
    let with_open = matches!(
        kind,
        ChartKind::StockOpenHighLowClose | ChartKind::StockVolumeOpenHighLowClose
    );
    let mut series = all(Dress::Nothing);
    let mut groups = Vec::new();
    let mut axes = vec![CATEGORY_AXIS, VALUE_AXIS];
    if with_volume && !series.is_empty() {
        let mut volume = series.remove(0);
        volume.look = Look::filled(Color::theme(ThemeSlot::Accent1).lit(0.4, 0.6));
        groups.push(Group {
            kind: Kind::Bar(Bars::default()),
            series: vec![volume],
            axes: axes.clone(),
            ..Group::default()
        });
        chart.axes.extend(second_values());
        axes = vec![SECOND_CATEGORY_AXIS, SECOND_VALUE_AXIS];
    }
    let dark = Outline::new(soft_text(0.75), 3 * POINT / 4);
    if !with_open && let Some(close) = series.last_mut() {
        // The closing price is the one that is marked.
        close.marker = Marker {
            symbol: Some(Symbol::Dash),
            size: Some(9.0),
            look: Look {
                fill: Some(Color::theme(ThemeSlot::Accent2).into()),
                line: Some(no_line()),
                ..Look::default()
            },
        };
    }
    groups.push(Group {
        kind: Kind::Line(Lines {
            stock: true,
            high_low_lines: Some(Look::lined(dark)),
            up_down_bars: with_open.then(up_down_bars),
            ..Lines::default()
        }),
        series,
        axes,
        ..Group::default()
    });
    // The prices are told apart by where they are; only the volume needs a
    // name.
    let prices = groups.last().map_or(0, |group| group.series.len()) as u32;
    chart.legend = chart
        .legend
        .take()
        .filter(|_| with_volume)
        .map(|legend| Legend {
            hidden: (1..=prices).collect(),
            ..legend
        });
    chart.groups = groups;
}

/// Some series as columns and the last as a line, or the first as an area.
fn combine(chart: &mut Chart, kind: ChartKind, mut columns: Group, mut lines: Group) {
    let count = columns.series.len();
    if kind == ChartKind::AreaColumn {
        let split = count.div_ceil(2);
        let mut area = columns.clone();
        area.kind = Kind::Area(Areas {
            grouping: Grouping::Stacked,
            ..Areas::default()
        });
        area.series.truncate(split);
        columns.series.drain(..split);
        chart.groups = vec![area, columns];
        return;
    }
    let split = count.saturating_sub(1).max(1);
    columns.series.truncate(split);
    lines.series.drain(..split.min(lines.series.len()));
    if kind == ChartKind::ColumnLineSecondary {
        chart.axes.extend(second_values());
        lines.axes = vec![SECOND_CATEGORY_AXIS, SECOND_VALUE_AXIS];
    }
    chart.groups = vec![columns, lines];
}

/// The words of the example data.
struct Words {
    category: &'static str,
    series: &'static str,
    sales: &'static str,
    quarters: [&'static str; 4],
    axis: [&'static str; 5],
    stock: [&'static str; 5],
    branch: [[&'static str; 3]; 12],
    steps: [&'static str; 8],
    stages: [&'static str; 6],
}

const CHINESE: Words = Words {
    category: "类别 ",
    series: "系列 ",
    sales: "销售额",
    quarters: ["第一季度", "第二季度", "第三季度", "第四季度"],
    axis: ["速度", "稳定", "易用", "外观", "价格"],
    stock: ["成交量", "开盘", "盘高", "盘低", "收盘"],
    branch: [
        ["华东", "上海", "徐汇店"],
        ["华东", "上海", "浦东店"],
        ["华东", "杭州", "西湖店"],
        ["华东", "杭州", "滨江店"],
        ["华东", "南京", "玄武店"],
        ["华北", "北京", "朝阳店"],
        ["华北", "北京", "海淀店"],
        ["华北", "天津", "和平店"],
        ["华南", "广州", "天河店"],
        ["华南", "广州", "越秀店"],
        ["华南", "深圳", "南山店"],
        ["华南", "深圳", "福田店"],
    ],
    steps: [
        "年初",
        "产品收入",
        "服务收入",
        "退款",
        "人工",
        "营销",
        "其他",
        "年末",
    ],
    stages: ["访问", "注册", "试用", "报价", "签约", "续费"],
};

const ENGLISH: Words = Words {
    category: "Category ",
    series: "Series ",
    sales: "Sales",
    quarters: ["1st Qtr", "2nd Qtr", "3rd Qtr", "4th Qtr"],
    axis: ["Speed", "Stability", "Ease", "Looks", "Price"],
    stock: ["Volume", "Open", "High", "Low", "Close"],
    branch: [
        ["East", "Boston", "Harbor"],
        ["East", "Boston", "Fenway"],
        ["East", "Albany", "Pine Hills"],
        ["East", "Albany", "Center"],
        ["East", "Newark", "Ironbound"],
        ["North", "Fargo", "Roosevelt"],
        ["North", "Fargo", "Hawthorne"],
        ["North", "Duluth", "Lakeside"],
        ["South", "Austin", "Mueller"],
        ["South", "Austin", "Zilker"],
        ["South", "Mobile", "Midtown"],
        ["South", "Mobile", "Spring Hill"],
    ],
    steps: [
        "Start",
        "Products",
        "Services",
        "Refunds",
        "Staff",
        "Marketing",
        "Other",
        "End",
    ],
    stages: [
        "Visits", "Sign-ups", "Trials", "Offers", "Signed", "Renewed",
    ],
};

impl Table {
    /// The example data a new chart of `kind` starts with, in the language
    /// of `phrases`.
    pub fn sample(kind: ChartKind, phrases: &Phrases) -> Table {
        let words = if phrases.series.is_ascii() {
            &ENGLISH
        } else {
            &CHINESE
        };
        let named = |start: &str, i: usize| Name::from(format!("{start}{}", i + 1));
        let rows = |rows: &[&[f64]]| -> Vec<(Name, Numbers)> {
            rows.iter()
                .enumerate()
                .map(|(i, row)| {
                    let name = named(words.series, i);
                    (name, Numbers::new(row.iter().copied()))
                })
                .collect()
        };
        let one = |values: &[f64]| {
            vec![(
                Name::from(words.sales),
                Numbers::new(values.iter().copied()),
            )]
        };
        let numbers = |values: &[f64]| Categories::Numbers(Numbers::new(values.iter().copied()));
        match kind.family() {
            Family::Pie => match kind {
                ChartKind::PieOfPie | ChartKind::BarOfPie => Table {
                    categories: Categories::names((0..6).map(|i| named(words.category, i).text)),
                    series: one(&[8.2, 4.6, 3.1, 1.4, 1.2, 0.9]),
                },
                _ => Table {
                    categories: Categories::names(words.quarters),
                    series: one(&[8.2, 3.2, 1.4, 1.2]),
                },
            },
            Family::Scatter if matches!(kind, ChartKind::Bubble | ChartKind::Bubble3d) => Table {
                categories: numbers(&[0.7, 1.8, 2.6, 3.4]),
                series: vec![
                    (Name::from(words.sales), Numbers::new([2.7, 3.2, 0.8, 2.1])),
                    (Name::default(), Numbers::new([10.0, 4.0, 8.0, 6.0])),
                ],
            },
            Family::Scatter => Table {
                categories: numbers(&[0.7, 1.8, 2.6, 3.3, 4.1, 5.2]),
                series: rows(&[
                    &[2.7, 3.2, 0.8, 2.4, 3.6, 4.1],
                    &[1.2, 1.9, 2.3, 3.5, 2.8, 3.1],
                ]),
            },
            Family::Stock => {
                let days = [46_027.0, 46_028.0, 46_029.0, 46_030.0, 46_031.0];
                let all: [&[f64]; 5] = [
                    &[70.0, 120.0, 150.0, 135.0, 148.0],
                    &[44.0, 25.0, 38.0, 50.0, 34.0],
                    &[55.0, 57.0, 57.0, 58.0, 58.0],
                    &[11.0, 12.0, 13.0, 11.0, 25.0],
                    &[32.0, 35.0, 34.0, 35.0, 43.0],
                ];
                let wanted: &[usize] = match kind {
                    ChartKind::StockHighLowClose => &[2, 3, 4],
                    ChartKind::StockOpenHighLowClose => &[1, 2, 3, 4],
                    ChartKind::StockVolumeHighLowClose => &[0, 2, 3, 4],
                    _ => &[0, 1, 2, 3, 4],
                };
                Table {
                    categories: Categories::Numbers(Numbers {
                        format: "yyyy/m/d".into(),
                        ..Numbers::new(days)
                    }),
                    series: wanted
                        .iter()
                        .map(|i| {
                            let name = Name::from(words.stock[*i]);
                            (name, Numbers::new(all[*i].iter().copied()))
                        })
                        .collect(),
                }
            }
            Family::Surface => Table {
                categories: Categories::names((0..8).map(|i| named(words.category, i).text)),
                series: (0..6)
                    .map(|z| {
                        let values = (0..8).map(|x| {
                            let (x, z) = (f64::from(x) / 7.0 - 0.45, f64::from(z) / 5.0 - 0.5);
                            let hill = 5.0 * (-(x * x + z * z) * 9.0).exp();
                            ((1.0 + hill + 0.8 * x - 0.4 * z) * 100.0).round() / 100.0
                        });
                        (named(words.series, z as usize), Numbers::new(values))
                    })
                    .collect(),
            },
            Family::Radar => Table {
                categories: Categories::names(words.axis),
                series: rows(&[
                    &[32.0, 30.0, 28.0, 14.0, 22.0],
                    &[14.0, 18.0, 24.0, 28.0, 30.0],
                ]),
            },
            Family::Treemap | Family::Sunburst => {
                // Each level names where it changes, the leaves next to the
                // values.
                let changes = |depth: usize| -> Vec<Option<String>> {
                    let branch = |i: usize| &words.branch[i][..=depth];
                    (0..words.branch.len())
                        .map(|i| {
                            let same = i > 0 && depth < 2 && branch(i) == branch(i - 1);
                            (!same).then(|| words.branch[i][depth].to_owned())
                        })
                        .collect()
                };
                Table {
                    categories: Categories::Names {
                        source: String::new(),
                        levels: vec![changes(2), changes(1), changes(0)],
                    },
                    series: one(&[
                        22.0, 12.0, 18.0, 17.0, 10.0, 24.0, 16.0, 11.0, 9.0, 14.0, 20.0, 8.0,
                    ]),
                }
            }
            Family::Histogram if kind == ChartKind::Pareto => Table {
                categories: Categories::names((0..6).map(|i| named(words.category, i).text)),
                series: one(&[12.0, 48.0, 7.0, 25.0, 4.0, 16.0]),
            },
            Family::Histogram => Table {
                categories: Categories::default(),
                series: one(&[
                    1.0, 3.0, 3.0, 3.0, 7.0, 7.0, 7.0, 8.0, 8.0, 9.0, 10.0, 11.0, 11.0, 13.0, 13.0,
                    15.0, 15.0, 15.0, 15.0, 17.0, 18.0, 21.0, 21.0, 22.0, 23.0, 25.0, 28.0, 30.0,
                    31.0, 34.0, 36.0, 41.0, 48.0,
                ]),
            },
            Family::BoxWhisker => {
                let spread = |around: f64, wide: f64, far: f64| {
                    let near = [-1.0, -0.7, -0.4, -0.2, 0.0, 0.1, 0.4, 0.8, 1.1];
                    let mut values: Vec<f64> = near.iter().map(|x| around + x * wide).collect();
                    values.push(around + far);
                    values
                };
                let mut categories = Vec::new();
                let mut series = vec![Vec::new(); 3];
                for (i, around) in [12.0, 16.0, 11.0].into_iter().enumerate() {
                    categories.extend(vec![named(words.category, i).text; 10]);
                    series[0].extend(spread(around, 4.0, 9.0));
                    series[1].extend(spread(around + 4.0, 3.0, 2.0));
                    series[2].extend(spread(around - 1.0, 5.0, -4.0));
                }
                let series: Vec<&[f64]> = series.iter().map(Vec::as_slice).collect();
                Table {
                    categories: Categories::names(categories),
                    series: rows(&series),
                }
            }
            Family::Waterfall => Table {
                categories: Categories::names(words.steps),
                series: one(&[100.0, 62.0, 28.0, -14.0, -48.0, -22.0, 9.0, 115.0]),
            },
            Family::Funnel => Table {
                categories: Categories::names(words.stages),
                series: one(&[1000.0, 620.0, 410.0, 260.0, 150.0, 118.0]),
            },
            _ => Table {
                categories: Categories::names((0..4).map(|i| named(words.category, i).text)),
                series: rows(&[
                    &[4.3, 2.5, 3.5, 4.5],
                    &[2.4, 4.4, 1.8, 2.8],
                    &[2.0, 2.0, 3.0, 5.0],
                ]),
            },
        }
    }
}
