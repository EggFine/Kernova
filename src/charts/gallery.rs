//! The ribbon's buttons for charts: one for each sort, which opens a
//! gallery of small pictures. The kind the pointer rests on is tried where
//! the chart would go.

use super::names::{kind_name, kind_use};
use super::tiles::ChartTiles;
use super::{ChartHost, Choice, MOST_TRIED, Purpose, REST, Start, fitting, put, size_of};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, v_flex};
use gpui_kit::*;
use kernova_chart::ChartKind::{self, *};
use kernova_chart::Family;
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{Button, HoverRow, Popover, RowSurface, keyboard_focus};

/// A button of the ribbon and the kinds its gallery offers.
struct Sort {
    id: &'static str,
    label: &'static str,
    icon: IconName,
    /// Where the dialog opens from its last line.
    family: Family,
    kinds: &'static [(&'static str, &'static [ChartKind])],
}

const SORTS: [Sort; 9] = [
    Sort {
        id: "chart-columns",
        label: "柱形图",
        icon: IconName::ChartColumn,
        family: Family::Column,
        kinds: &[
            (
                "二维柱形图",
                &[ColumnClustered, ColumnStacked, ColumnPercent],
            ),
            (
                "三维柱形图",
                &[
                    Column3dClustered,
                    Column3dStacked,
                    Column3dPercent,
                    Column3d,
                ],
            ),
            ("二维条形图", &[BarClustered, BarStacked, BarPercent]),
            ("三维条形图", &[Bar3dClustered, Bar3dStacked, Bar3dPercent]),
        ],
    },
    Sort {
        id: "chart-lines",
        label: "折线图",
        icon: IconName::ChartLine,
        family: Family::Line,
        kinds: &[
            (
                "二维折线图",
                &[
                    Line,
                    LineStacked,
                    LinePercent,
                    LineMarkers,
                    LineMarkersStacked,
                    LineMarkersPercent,
                ],
            ),
            ("三维折线图", &[Line3d]),
            ("二维面积图", &[Area, AreaStacked, AreaPercent]),
            ("三维面积图", &[Area3d, Area3dStacked, Area3dPercent]),
        ],
    },
    Sort {
        id: "chart-pies",
        label: "饼图",
        icon: IconName::ChartPie,
        family: Family::Pie,
        kinds: &[
            ("二维饼图", &[Pie, PieOfPie, BarOfPie]),
            ("三维饼图", &[Pie3d]),
            ("圆环图", &[Doughnut]),
        ],
    },
    Sort {
        id: "chart-levels",
        label: "层次结构",
        icon: IconName::LayoutDashboard,
        family: Family::Treemap,
        kinds: &[("树状图", &[Treemap]), ("旭日图", &[Sunburst])],
    },
    Sort {
        id: "chart-statistics",
        label: "统计图",
        icon: IconName::ChartColumnBig,
        family: Family::Histogram,
        kinds: &[("直方图", &[Histogram, Pareto]), ("箱形图", &[BoxWhisker])],
    },
    Sort {
        id: "chart-scatters",
        label: "散点图",
        icon: IconName::ChartScatter,
        family: Family::Scatter,
        kinds: &[
            (
                "散点图",
                &[
                    Scatter,
                    ScatterSmoothMarkers,
                    ScatterSmooth,
                    ScatterLinesMarkers,
                    ScatterLines,
                ],
            ),
            ("气泡图", &[Bubble, Bubble3d]),
        ],
    },
    Sort {
        id: "chart-steps",
        label: "瀑布、漏斗",
        icon: IconName::ChartGantt,
        family: Family::Waterfall,
        kinds: &[("瀑布图", &[Waterfall]), ("漏斗图", &[Funnel])],
    },
    Sort {
        id: "chart-others",
        label: "股价、雷达",
        icon: IconName::ChartCandlestick,
        family: Family::Stock,
        kinds: &[
            (
                "股价图",
                &[
                    StockHighLowClose,
                    StockOpenHighLowClose,
                    StockVolumeHighLowClose,
                    StockVolumeOpenHighLowClose,
                ],
            ),
            (
                "曲面图",
                &[Surface, SurfaceWireframe, Contour, ContourWireframe],
            ),
            ("雷达图", &[Radar, RadarMarkers, RadarFilled]),
        ],
    },
    Sort {
        id: "chart-combos",
        label: "组合图",
        icon: IconName::ChartNoAxesCombined,
        family: Family::Combo,
        kinds: &[("组合图", &[ColumnLine, ColumnLineSecondary, AreaColumn])],
    },
];

/// What a sort's tooltip says beyond its label.
fn tooltip(sort: &Sort) -> String {
    let groups: Vec<&str> = sort.kinds.iter().map(|(name, _)| *name).collect();
    format!("插入{}", groups.join("、"))
}

/// The galleries of a window: which is open, what is tried, and the
/// pictures made for them.
#[derive(Default)]
pub(crate) struct ChartMenus {
    pub(super) tiles: ChartTiles,
    open: Option<&'static str>,
    pointed: Option<ChartKind>,
    /// Waits until the pointer has rested on a kind.
    resting: Option<Task<()>>,
}

/// 图表: 推荐的图表, a button for each sort, and the dialog with all kinds.
pub(crate) fn group<H: ChartHost>(
    host: &mut H,
    window: &mut Window,
    cx: &mut Context<H>,
) -> RibbonGroup {
    let recommended = RibbonButton::new(
        "chart-recommended",
        IconName::ChartColumnIncreasing,
        "推荐的图表",
    )
    .tooltip("推荐的图表：看看选中的数据适合画成哪几种")
    .on_click(cx.listener(|host, _, window, cx| {
        super::open_dialog(host, Purpose::Insert, Start::Recommended, window, cx)
    }));
    let mut rows = Vec::new();
    for three in SORTS.chunks(3) {
        let mut row = ribbon_rows();
        for sort in three {
            row = row.child(ribbon_row().child(button(host, sort, window, cx)));
        }
        rows.push(row);
    }
    let all = cx.entity().downgrade();
    RibbonGroup::new("charts", "图表")
        .icon(IconName::ChartColumn)
        .launcher("查看所有图表", move |_, window, cx| {
            let _ = all.update(cx, |host, cx| {
                let start = Start::Family(Family::Column);
                super::open_dialog(host, Purpose::Insert, start, window, cx)
            });
        })
        .child(recommended)
        .children(rows)
}

fn button<H: ChartHost>(
    host: &mut H,
    sort: &'static Sort,
    window: &mut Window,
    cx: &mut Context<H>,
) -> impl IntoElement + use<H> {
    let open = host.chart_menus().open == Some(sort.id);
    let panel = open.then(|| panel(host, sort, window, cx));
    Popover::new(SharedString::from(format!("{}-popover", sort.id)))
        .open(open)
        .on_open_change(cx.listener(move |host, open: &bool, _, cx| {
            let menus = host.chart_menus();
            match open {
                true => menus.open = Some(sort.id),
                false if menus.open == Some(sort.id) => menus.open = None,
                false => {}
            }
            leave(host, cx);
            cx.notify();
        }))
        .trigger(
            Button::new(sort.id)
                .ghost()
                .compact()
                .icon(sort.icon)
                .label(sort.label)
                .caret()
                .tooltip(tooltip(sort))
                .selected(open),
        )
        .p_2()
        .children(panel)
}

/// The fill of a tile under the pointer. In the dark the look's own is hardly
/// to be told from the menu.
fn under_the_pointer(cx: &App) -> Hsla {
    let theme = cx.theme();
    match theme.is_dark() {
        true => theme.foreground.opacity(0.12),
        false => theme.list_hover,
    }
}

/// A gallery: the kinds in their groups, and the way to all the others.
fn panel<H: ChartHost>(
    host: &mut H,
    sort: &'static Sort,
    window: &mut Window,
    cx: &mut Context<H>,
) -> impl IntoElement + use<H> {
    let colors = host.chart_look(Purpose::Insert, cx).colors;
    let tiles = host.chart_menus().tiles.clone();
    let muted = cx.theme().muted_foreground;
    let mut said = host.chart_menus().pointed;
    let mut groups = Vec::new();
    for (name, kinds) in sort.kinds {
        let kinds = kinds.iter().map(|kind| {
            let kind = *kind;
            let id = ("chart-kind", kind as usize);
            let (focus, ringed) = keyboard_focus(&id.into(), window, cx);
            if ringed && said.is_none() {
                said = Some(kind);
            }
            HoverRow::new(id, window, cx)
                .surface(RowSurface::Page)
                .hover_fill(under_the_pointer(cx))
                .track_focus(&focus.tab_stop(true))
                .w_auto()
                .p_1()
                .aria_label(kind_name(kind))
                .aria_description(kind_use(kind))
                .child(tiles.tile(kind, &colors, window, cx))
                .on_hover(cx.listener(move |host, on: &bool, window, cx| {
                    point_at(host, kind, *on, window, cx)
                }))
                .on_click(cx.listener(move |host, _, window, cx| {
                    close(host, cx);
                    put(host, Purpose::Insert, &Choice::of(kind), window, cx);
                }))
        });
        let kinds: Vec<_> = kinds.collect();
        groups.push(
            v_flex()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(*name))
                .child(div().flex().flex_wrap().gap_1().children(kinds)),
        );
    }
    let more = Button::new("chart-more")
        .ghost()
        .small()
        .icon(IconName::Ellipsis)
        .label("更多图表…")
        .on_click(cx.listener(move |host, _, window, cx| {
            close(host, cx);
            let start = Start::Family(sort.family);
            super::open_dialog(host, Purpose::Insert, start, window, cx);
        }));
    // What the kind pointed at is for: at the foot, where it hides no other.
    let (name, says) = match said {
        Some(kind) => (Some(kind_name(kind)), kind_use(kind)),
        None => (None, "指着哪一种，这里就说明它适合什么，表里也先画出来看。"),
    };
    let line = || div().h(px(1.0)).flex_none().bg(cx.theme().border);
    v_flex()
        .w(px(284.0))
        .gap_2()
        .child(
            v_flex()
                .id("chart-gallery")
                .max_h((window.viewport_size().height - px(300.0)).max(px(160.0)))
                .overflow_y_scroll()
                .gap_2()
                .children(groups),
        )
        .child(line())
        .child(
            v_flex()
                .px_1()
                .h(px(60.0))
                .text_xs()
                .children(name.map(|name| div().h(px(20.0)).font_medium().child(name)))
                .child(div().text_color(muted).child(says)),
        )
        .child(line())
        .child(div().flex().child(more))
}

fn close<H: ChartHost>(host: &mut H, cx: &mut Context<H>) {
    host.chart_menus().open = None;
    leave(host, cx);
    cx.notify();
}

/// Takes away what was tried.
fn leave<H: ChartHost>(host: &mut H, cx: &mut Context<H>) {
    let menus = host.chart_menus();
    menus.pointed = None;
    menus.resting = None;
    host.show_trial(None, cx);
}

/// The pointer came onto a kind, or left it: what it rests on is shown
/// where it would go, unless the data is too large to draw at once.
fn point_at<H: ChartHost>(
    host: &mut H,
    kind: ChartKind,
    on: bool,
    window: &mut Window,
    cx: &mut Context<H>,
) {
    let menus = host.chart_menus();
    if !on {
        if menus.pointed == Some(kind) {
            leave(host, cx);
            cx.notify();
        }
        return;
    }
    menus.pointed = Some(kind);
    cx.notify();
    menus.resting = Some(cx.spawn_in(window, async move |host, cx| {
        cx.background_executor().timer(REST).await;
        let _ = host.update_in(cx, |host, window, cx| {
            if host.chart_menus().pointed == Some(kind) {
                try_on(host, Purpose::Insert, &Choice::of(kind), window, cx);
            }
        });
    }));
}

/// Shows a chart where it would go.
pub(super) fn try_on<H: ChartHost>(
    host: &mut H,
    purpose: Purpose,
    choice: &Choice,
    window: &mut Window,
    cx: &mut Context<H>,
) {
    let make = |choice: &Choice| host.make_chart(purpose, choice, cx);
    let fits = fitting(choice, host.can_turn(purpose), &make).and_then(Result::ok);
    let made = fits.and_then(|choice| make(&choice));
    let shown = made.filter(|chart| size_of(chart) <= MOST_TRIED);
    let trial = shown.map(|chart| {
        let look = host.chart_look(purpose, cx);
        (purpose, look.sketch(&chart, window))
    });
    host.show_trial(trial, cx);
}
