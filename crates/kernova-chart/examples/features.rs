//! Charts with everything on them, to look at: `features DIR [light|dark]`,
//! and those in three dimensions with `solids`.

use kernova_chart::model::*;
use kernova_chart::{Chart, ChartKind, Env, Phrases, PlainNumerals, Table};
use kernova_drawing::canvas::Canvas;
use kernova_drawing::fonts::SystemFonts;
use kernova_drawing::raster::{RasterCanvas, png};
use kernova_drawing::*;

fn labelled(look: LabelLook) -> DataLabels {
    DataLabels {
        look,
        leader_lines: Some(Look::default()),
        ..DataLabels::default()
    }
}

fn charts(phrases: &Phrases) -> Vec<Chart> {
    let new = |kind: ChartKind| Chart::new(kind, &Table::sample(kind, phrases), 9.0);
    let with = |kind: ChartKind, table: Table| Chart::new(kind, &table, 9.0);
    let mut made = Vec::new();

    let mut chart = new(ChartKind::ColumnClustered);
    chart.title = Some(Title {
        text: chart.title.take().unwrap().text,
        ..Title::typed("各季度新增客户与上年同期对比")
    });
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    chart.axes[0].title = Some(Title::plain("类别"));
    chart.axes[1].title = Some(Title::plain("新增客户（千）"));
    made.push(chart);

    let mut chart = new(ChartKind::ColumnStacked);
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    chart.legend.as_mut().unwrap().side = LegendSide::Right;
    if let Kind::Bar(bars) = &mut chart.groups[0].kind {
        bars.series_lines = Some(Look::default());
    }
    made.push(chart);

    let mut chart = new(ChartKind::Pie);
    chart.groups[0].labels = Some(labelled(LabelLook {
        value: false,
        category: true,
        percent: true,
        ..LabelLook::default()
    }));
    chart.legend = None;
    made.push(chart);

    let small = Table {
        categories: Categories::names(["办公用品", "差旅", "培训", "软件", "招待", "邮寄", "其他"]),
        series: vec![(
            Name::from("支出"),
            Numbers::new([42.0, 31.0, 12.0, 3.0, 2.5, 2.0, 1.5]),
        )],
    };
    let mut chart = with(ChartKind::Pie, small.clone());
    chart.groups[0].labels = Some(labelled(LabelLook {
        value: false,
        category: true,
        percent: true,
        separator: Some(" ".into()),
        side: Some(LabelSide::OutsideEnd),
        ..LabelLook::default()
    }));
    chart.groups[0].series[0].points.insert(
        1,
        Point {
            explosion: Some(0.12),
            ..Point::default()
        },
    );
    chart.legend = None;
    made.push(chart);

    let mut chart = with(ChartKind::Doughnut, small.clone());
    chart.groups[0].labels = Some(labelled(LabelLook {
        value: false,
        percent: true,
        ..LabelLook::default()
    }));
    chart.legend.as_mut().unwrap().side = LegendSide::Right;
    made.push(chart);

    let mut chart = with(ChartKind::PieOfPie, small);
    chart.groups[0].labels = Some(labelled(LabelLook {
        value: false,
        category: true,
        percent: true,
        ..LabelLook::default()
    }));
    chart.legend = None;
    made.push(chart);

    let mut chart = new(ChartKind::Scatter);
    chart.groups[0].series[0].trendlines = vec![Trendline {
        show_equation: true,
        show_r_squared: true,
        forward: 1.0,
        ..Trendline::default()
    }];
    chart.groups[0].series[1].trendlines = vec![Trendline {
        trend: Trend::Polynomial(3),
        ..Trendline::default()
    }];
    made.push(chart);

    let mut chart = new(ChartKind::ColumnClustered);
    for series in &mut chart.groups[0].series {
        series.errors = vec![ErrorBars {
            along_x: false,
            side: ErrorSide::Both,
            amount: ErrorAmount::Percent(12.0),
            no_caps: false,
            look: Look::default(),
        }];
    }
    chart.legend.as_mut().unwrap().side = LegendSide::Top;
    made.push(chart);

    let mut chart = new(ChartKind::LineMarkers);
    chart.groups[0].series[0].trendlines = vec![Trendline {
        trend: Trend::MovingAverage(2),
        ..Trendline::default()
    }];
    chart.groups[0].series[2].trendlines = vec![Trendline {
        forward: 2.0,
        ..Trendline::default()
    }];
    if let Kind::Line(lines) = &mut chart.groups[0].kind {
        lines.drop_lines = Some(Look::default());
    }
    made.push(chart);

    let long = Table {
        categories: Categories::names([
            "北京市朝阳区国贸营业部",
            "上海市浦东新区陆家嘴营业部",
            "广州市天河区珠江新城营业部",
            "深圳市南山区科技园营业部",
            "杭州市西湖区文三路营业部",
            "成都市高新区天府大道营业部",
            "武汉市江汉区营业部",
            "西安市雁塔区营业部",
        ]),
        series: vec![(
            Name::from("业绩"),
            Numbers {
                format: "#,##0".into(),
                ..Numbers::new([
                    12_400.0, 15_800.0, 9_600.0, 13_900.0, 8_800.0, 7_400.0, 6_100.0, 5_200.0,
                ])
            },
        )],
    };
    made.push(with(ChartKind::ColumnClustered, long.clone()));
    let mut chart = with(ChartKind::BarClustered, long.clone());
    chart.axes[0].reversed = true;
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    chart.legend = None;
    made.push(chart);

    let mut chart = with(
        ChartKind::ColumnClustered,
        Table {
            categories: Categories::names(["一月", "二月", "三月", "四月", "五月", "六月"]),
            series: vec![(
                Name::from("利润"),
                Numbers::new([32.0, -18.0, 24.0, -36.0, 12.0, 41.0]),
            )],
        },
    );
    chart.axes[0].labels = AxisLabels::Low;
    chart.groups[0].series[0].inverted = Some(Color::theme(ThemeSlot::Accent2));
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    made.push(chart);

    let days: Vec<f64> = (0..120).map(|i| 46_023.0 + f64::from(i)).collect();
    let walk: Vec<f64> = (0..120)
        .map(|i| {
            let t = f64::from(i);
            (3200.0 + 260.0 * (t / 17.0).sin() + 90.0 * (t / 3.3).cos() + t * 4.0).round()
        })
        .collect();
    let mut chart = with(
        ChartKind::Line,
        Table {
            categories: Categories::Numbers(Numbers {
                format: "m月d日".into(),
                ..Numbers::new(days)
            }),
            series: vec![(
                Name::from("指数"),
                Numbers {
                    format: "#,##0".into(),
                    ..Numbers::new(walk)
                },
            )],
        },
    );
    chart.legend = None;
    made.push(chart);

    let mut chart = with(
        ChartKind::ColumnClustered,
        Table {
            categories: Categories::Names {
                source: String::new(),
                levels: vec![
                    (1..=8)
                        .map(|i| Some(format!("{}季度", (i - 1) % 4 + 1)))
                        .collect(),
                    vec![
                        Some("2025 年".into()),
                        None,
                        None,
                        None,
                        Some("2026 年".into()),
                        None,
                        None,
                        None,
                    ],
                ],
            },
            series: vec![
                (
                    Name::from("线上"),
                    Numbers::new([12.0, 14.0, 15.0, 19.0, 18.0, 21.0, 24.0, 29.0]),
                ),
                (
                    Name::from("线下"),
                    Numbers::new([22.0, 20.0, 19.0, 21.0, 17.0, 16.0, 16.0, 18.0]),
                ),
            ],
        },
    );
    chart.groups[0].kind = Kind::Bar(Bars {
        gap: 0.8,
        ..Bars::default()
    });
    made.push(chart);

    let mut chart = new(ChartKind::ColumnLineSecondary);
    chart.data_table = Some(DataTable::default());
    chart.legend = None;
    made.push(chart);
    let mut chart = new(ChartKind::Radar);
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    made.push(chart);
    let mut chart = new(ChartKind::StockVolumeOpenHighLowClose);
    chart.axes[1].title = Some(Title::plain("成交量"));
    chart.axes[1].units = Some(DisplayUnits {
        by: 10.0,
        label: Some(Title::plain("× 10")),
    });
    chart.axes[2].title = Some(Title::plain("价格"));
    made.push(chart);

    let mut chart = with(
        ChartKind::ScatterLinesMarkers,
        Table {
            categories: Categories::Numbers(Numbers::new([1.0, 10.0, 100.0, 1000.0, 10_000.0])),
            series: vec![
                (
                    Name::from("读"),
                    Numbers::new([0.4, 3.1, 22.0, 240.0, 1900.0]),
                ),
                (
                    Name::from("写"),
                    Numbers::new([0.9, 5.2, 61.0, 510.0, 7200.0]),
                ),
            ],
        },
    );
    for axis in &mut chart.axes {
        axis.log = Some(10.0);
        axis.minor_gridlines = Some(Look::default());
        axis.major_ticks = Ticks::Outside;
    }
    made.push(chart);
    made
}

/// Everything a chart in three dimensions can be.
fn solids(phrases: &Phrases) -> Vec<Chart> {
    let new = |kind: ChartKind| Chart::new(kind, &Table::sample(kind, phrases), 9.0);
    let mut made = Vec::new();
    let bodies = |kind: ChartKind, body: Body| {
        let mut chart = new(kind);
        if let Kind::Bar(bars) = &mut chart.groups[0].kind {
            bars.body = Some(body);
        }
        chart
    };
    let turned = |mut chart: Chart, rotation: f32, elevation: f32| {
        let view = chart.view.get_or_insert_default();
        view.rotation = rotation;
        view.elevation = elevation;
        chart
    };
    made.push(bodies(ChartKind::Column3dClustered, Body::Cylinder));
    made.push(bodies(ChartKind::Column3dStacked, Body::Cone));
    made.push(bodies(ChartKind::Column3dClustered, Body::PyramidToMax));
    made.push(bodies(ChartKind::Bar3dClustered, Body::Cylinder));
    made.push(bodies(ChartKind::Bar3dStacked, Body::Pyramid));
    made.push(bodies(ChartKind::Column3d, Body::Cylinder));

    // Below zero, labelled, with titles.
    let mut chart = Chart::new(
        ChartKind::Column3dClustered,
        &Table {
            categories: Categories::names(["一月", "二月", "三月", "四月", "五月", "六月"]),
            series: vec![
                (
                    Name::from("利润"),
                    Numbers::new([32.0, -18.0, 24.0, -36.0, 12.0, 41.0]),
                ),
                (
                    Name::from("上年"),
                    Numbers::new([22.0, -8.0, 30.0, -12.0, 18.0, 25.0]),
                ),
            ],
        },
        9.0,
    );
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    chart.axes[0].labels = AxisLabels::Low;
    chart.axes[0].title = Some(Title::plain("月份"));
    chart.axes[1].title = Some(Title::plain("利润（万元）"));
    made.push(chart);
    let mut chart = new(ChartKind::Column3dStacked);
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    chart.legend.as_mut().unwrap().side = LegendSide::Right;
    made.push(chart);
    let mut chart = new(ChartKind::Bar3dClustered);
    chart.groups[0].labels = Some(labelled(LabelLook::default()));
    made.push(chart);

    // Turned all ways.
    made.push(turned(new(ChartKind::Column3d), 50.0, 30.0));
    made.push(turned(new(ChartKind::Column3d), 130.0, 20.0));
    made.push(turned(new(ChartKind::Column3d), 320.0, 20.0));
    made.push(turned(new(ChartKind::Column3dClustered), 340.0, 25.0));
    made.push(turned(new(ChartKind::Column3d), 20.0, -15.0));
    let mut chart = turned(new(ChartKind::Column3d), 30.0, 25.0);
    chart.axes[2].title = Some(Title::plain("系列"));
    chart.axes[0].title = Some(Title::plain("类别"));
    chart.axes[1].title = Some(Title::plain("数值"));
    chart.view.as_mut().unwrap().perspective = 120.0;
    made.push(chart);

    // Seen through, lined, with gradients and shadows.
    let mut chart = new(ChartKind::Column3dClustered);
    for (i, series) in chart.groups[0].series.iter_mut().enumerate() {
        let color = Color::theme(ThemeSlot::ACCENTS[i]);
        series.look = Look {
            fill: Some(color.with_alpha(Share::of(0.5)).into()),
            line: Some(kernova_drawing::style::Outline::new(color, 9525)),
            ..Look::default()
        };
    }
    made.push(chart);
    let mut chart = new(ChartKind::Column3dStacked);
    for (i, series) in chart.groups[0].series.iter_mut().enumerate() {
        let color = Color::theme(ThemeSlot::ACCENTS[i]);
        let gradient = kernova_drawing::style::Gradient::linear(color, color.lit(0.5, 0.0), 90.0);
        series.look.fill = Some(kernova_drawing::style::Fill::Gradient(gradient));
    }
    chart.data_table = Some(DataTable::default());
    chart.legend = None;
    made.push(chart);
    let mut chart = new(ChartKind::Column3d);
    chart.axes[0].major_gridlines = chart.axes[1].major_gridlines.clone();
    chart.axes[2].major_gridlines = chart.axes[1].major_gridlines.clone();
    chart.walls.back = Look::filled(soft_text(0.04));
    chart.walls.side = Look::filled(soft_text(0.08));
    chart.view.as_mut().unwrap().depth = 1.5;
    chart.view.as_mut().unwrap().height = Some(0.8);
    made.push(chart);

    // Pies.
    let mut chart = new(ChartKind::Pie3d);
    chart.groups[0].labels = Some(labelled(LabelLook {
        value: false,
        category: true,
        percent: true,
        ..LabelLook::default()
    }));
    chart.legend = None;
    made.push(chart);
    let small = Table {
        categories: Categories::names(["办公用品", "差旅", "培训", "软件", "招待", "邮寄", "其他"]),
        series: vec![(
            Name::from("支出"),
            Numbers::new([42.0, 31.0, 12.0, 3.0, 2.5, 2.0, 1.5]),
        )],
    };
    let mut chart = Chart::new(ChartKind::Pie3d, &small, 9.0);
    chart.groups[0].series[0].explosion = 0.15;
    chart.groups[0].labels = Some(labelled(LabelLook {
        value: false,
        category: true,
        percent: true,
        separator: Some(" ".into()),
        side: Some(LabelSide::OutsideEnd),
        ..LabelLook::default()
    }));
    chart.legend = None;
    made.push(turned(chart, 60.0, 35.0));
    let mut chart = Chart::new(ChartKind::Pie3d, &small, 9.0);
    chart.groups[0].series[0].points.insert(
        1,
        Point {
            explosion: Some(0.25),
            ..Point::default()
        },
    );
    chart.legend.as_mut().unwrap().side = LegendSide::Right;
    made.push(turned(chart, 200.0, 20.0));

    // Many of everything.
    let wave = |x: f64, z: f64| {
        let far = ((x - 0.5).powi(2) + (z - 0.5).powi(2)).sqrt() * 16.0;
        if far < 1e-6 { 1.0 } else { far.sin() / far }
    };
    let sheet = Table {
        categories: Categories::Numbers(Numbers::new((0..25).map(f64::from))),
        series: (0..25)
            .map(|z| {
                let values = (0..25).map(|x| wave(f64::from(x) / 24.0, f64::from(z) / 24.0));
                (Name::from(format!("{z}")), Numbers::new(values))
            })
            .collect(),
    };
    let mut chart = turned(Chart::new(ChartKind::Surface, &sheet, 9.0), 35.0, 30.0);
    chart.legend.as_mut().unwrap().side = LegendSide::Right;
    made.push(chart);
    let mut chart = Chart::new(ChartKind::Surface, &sheet, 9.0);
    if let Kind::Surface(surface) = &mut chart.groups[0].kind {
        surface.graded = false;
    }
    made.push(chart);
    made.push(Chart::new(ChartKind::Contour, &sheet, 9.0));
    let months = Table {
        categories: Categories::names((1..=12).map(|i| format!("{i} 月"))),
        series: (0..3)
            .map(|s| {
                let values = (0..12).map(|i| {
                    let t = f64::from(i) + s as f64 * 2.0;
                    (30.0 + 14.0 * (t / 2.0).sin() + s as f64 * 9.0).round()
                });
                (
                    Name::from(["北京", "上海", "广州"][s]),
                    Numbers::new(values),
                )
            })
            .collect(),
    };
    made.push(Chart::new(ChartKind::Line3d, &months, 9.0));
    made.push(Chart::new(ChartKind::Area3d, &months, 9.0));
    made.push(Chart::new(ChartKind::Column3dClustered, &months, 9.0));
    made
}

fn main() {
    let mut words = std::env::args().skip(1);
    let folder = words.next().expect("a folder to write to");
    let words: Vec<String> = words.collect();
    let dark = words.iter().any(|word| word == "dark");
    let solid = words.iter().any(|word| word == "solids");
    let fonts = SystemFonts;
    let phrases = Phrases::chinese();
    let palette = if dark {
        let night = ThemeColors {
            dark1: Color::rgb(0x26, 0x26, 0x26),
            light1: Color::rgb(0xF2, 0xF2, 0xF2),
            ..ThemeColors::default()
        };
        night.palette(true)
    } else {
        Palette::default()
    };
    let env = Env {
        fonts: &fonts,
        numerals: &PlainNumerals,
        family: "Inter",
        east_asian: "WenQuanYi Zen Hei",
        phrases: &phrases,
        palette: &palette,
    };
    let scene = Scene {
        palette: &palette,
        pictures: &NoPictures,
        kept: None,
    };
    let charts = if solid {
        solids(&phrases)
    } else {
        charts(&phrases)
    };
    let (width, height, gap) = (360.0, 216.0, 12.0);
    let across = 3.0 * (width + gap) + gap;
    let down = charts.len().div_ceil(3) as f32 * (height + gap) + gap;
    let mut canvas = RasterCanvas::new(
        (across * 2.0) as u32,
        (down * 2.0) as u32,
        Affine::scale(2.0, 2.0),
    )
    .unwrap()
    .with_glyphs(&fonts);
    let desk = if dark { 0x14 } else { 0xF0 };
    canvas.clear(Rgba::rgb(desk, desk, desk));
    for (i, chart) in charts.iter().enumerate() {
        canvas.push_transform(Affine::translate(
            gap + (i % 3) as f32 * (width + gap),
            gap + (i / 3) as f32 * (height + gap),
        ));
        chart.lay_out(width, height, &env).draw(&mut canvas, &scene);
        canvas.pop();
    }
    let look = if dark { "dark" } else { "light" };
    let picture = png(&canvas.finish().unwrap()).unwrap();
    let name = if solid { "solids" } else { "features" };
    std::fs::write(format!("{folder}/{name}-{look}.png"), picture).unwrap();
}
