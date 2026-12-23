//! Charts laid out, and their marks looked at.

use kernova_chart::model::*;
use kernova_chart::picture::Ink;
use kernova_chart::{
    Chart, ChartKind, Env, Part, Phrases, Picture, PlainNumerals, SeriesAt, Table,
};
use kernova_drawing::canvas::{Font, Fonts, TextSize};
use kernova_drawing::{Palette, Rect};

/// Every letter half as wide as it is high, Chinese ones as wide.
struct Even;

impl Fonts for Even {
    fn measure(&self, text: &str, font: &Font) -> TextSize {
        let letter = |c: char| if c.is_ascii() { 0.5 } else { 1.0 };
        TextSize {
            width: text.chars().map(letter).sum::<f32>() * font.size,
            ascent: font.size * 0.9,
            descent: font.size * 0.3,
        }
    }
}

fn lay_out(chart: &Chart, width: f32, height: f32) -> Picture {
    let phrases = Phrases::chinese();
    let env = Env {
        fonts: &Even,
        numerals: &PlainNumerals,
        family: "Latin",
        east_asian: "Chinese",
        phrases: &phrases,
        palette: &Palette::default(),
    };
    chart.lay_out(width, height, &env)
}

fn new(kind: ChartKind) -> Chart {
    Chart::new(kind, &Table::sample(kind, &Phrases::chinese()), 9.0)
}

fn point(series: usize, point: usize) -> Part {
    Part::Point(SeriesAt { group: 0, series }, point)
}

fn bounds(picture: &Picture, part: Part) -> Rect {
    picture
        .bounds_of(part)
        .unwrap_or_else(|| panic!("no {part:?}"))
}

fn texts(picture: &Picture, wanted: impl Fn(Part) -> bool) -> Vec<String> {
    let marks = picture.marks.iter().filter(|mark| wanted(mark.part));
    marks
        .filter_map(|mark| match &mark.ink {
            Ink::Text { text, .. } => Some(text.clone()),
            Ink::Shape { .. } => None,
        })
        .collect()
}

#[test]
fn every_kind_is_laid_out_inside_the_chart_at_any_size() {
    for kind in ChartKind::ALL {
        let chart = new(*kind);
        for (width, height) in [
            (360.0, 216.0),
            (90.0, 400.0),
            (900.0, 60.0),
            (20.0, 14.0),
            (3.0, 3.0),
            (0.0, 0.0),
            (f32::NAN, 50.0),
        ] {
            let picture = lay_out(&chart, width, height);
            for mark in &picture.marks {
                let Some(at) = mark.bounds() else { continue };
                assert!(
                    [at.x, at.y, at.width, at.height]
                        .iter()
                        .all(|v| v.is_finite()),
                    "{kind:?} at {width}x{height}: {mark:?}"
                );
                if width >= 90.0 && height >= 200.0 && mark.clip.is_none() {
                    let page = Rect::new(0.0, 0.0, width, height).grow(1.0);
                    assert!(
                        page.contains(at.x, at.y) && page.contains(at.right(), at.bottom()),
                        "{kind:?} at {width}x{height}: {mark:?} is at {at:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn columns_are_as_high_as_their_values() {
    let picture = lay_out(&new(ChartKind::ColumnClustered), 360.0, 216.0);
    // 0 to 6, as Office shows its own example.
    let axis = texts(&picture, |part| part == Part::Axis(1));
    assert_eq!(axis, ["0", "1", "2", "3", "4", "5", "6"]);
    let share = |s, p| bounds(&picture, point(s, p)).height / picture.plot.height;
    assert!((share(0, 0) - 4.3 / 6.0).abs() < 1e-3);
    assert!((share(2, 3) - 5.0 / 6.0).abs() < 1e-3);
    // Side by side with a gap between, all in their own category.
    let (a, b) = (bounds(&picture, point(0, 0)), bounds(&picture, point(1, 0)));
    assert!((b.x - a.x - a.width * 1.27).abs() < 0.01);
    assert!((a.bottom() - picture.plot.bottom()).abs() < 0.01);
}

#[test]
fn bars_overlap_and_stack() {
    let picture = lay_out(&new(ChartKind::ColumnStacked), 360.0, 216.0);
    let (a, b) = (bounds(&picture, point(0, 1)), bounds(&picture, point(1, 1)));
    assert!((a.x - b.x).abs() < 0.01 && (b.bottom() - a.y).abs() < 0.01);
    let picture = lay_out(&new(ChartKind::BarPercent), 360.0, 216.0);
    let whole: f32 = (0..3).map(|s| bounds(&picture, point(s, 0)).width).sum();
    assert!((whole - picture.plot.width).abs() < 0.05);
}

#[test]
fn a_place_on_the_chart_is_a_part_of_it() {
    let picture = lay_out(&new(ChartKind::ColumnClustered), 360.0, 216.0);
    let at = |part| {
        let (x, y) = bounds(&picture, part).center();
        picture.part_at(x, y, 2.0)
    };
    assert_eq!(at(point(1, 2)), Some(point(1, 2)));
    assert_eq!(at(Part::Title), Some(Part::Title));
    assert_eq!(at(Part::LegendEntry(1)), Some(Part::LegendEntry(1)));
    assert_eq!(picture.part_at(2.0, 2.0, 1.0), Some(Part::Area));
    assert_eq!(picture.part_at(-20.0, 2.0, 1.0), None);
}

#[test]
fn an_axis_across_the_middle_leaves_its_names_below() {
    let mut chart = new(ChartKind::ColumnClustered);
    chart.groups[0].series.truncate(1);
    chart.groups[0].series[0].values = Numbers::new([5.0, -3.0, 2.0, -4.0]);
    let next_to = lay_out(&chart, 360.0, 216.0);
    chart.axes[0].labels = AxisLabels::Low;
    let low = lay_out(&chart, 360.0, 216.0);
    let names = |picture: &Picture| {
        let texts = picture
            .marks
            .iter()
            .filter(|mark| mark.part == Part::Axis(0) && matches!(mark.ink, Ink::Text { .. }));
        texts.filter_map(|mark| mark.bounds()).next().unwrap().y
    };
    assert!(names(&next_to) < next_to.plot.bottom());
    assert!(names(&low) > low.plot.bottom());
    // Bars below zero hang from the axis.
    let (up, down) = (bounds(&low, point(0, 0)), bounds(&low, point(0, 1)));
    assert!((up.bottom() - down.y).abs() < 0.01);
}

#[test]
fn an_axis_of_many_places_is_named_to_its_end() {
    // Every day of fifty years and more, then as many numbers, then names.
    let count = 20_000;
    let mut chart = new(ChartKind::Line);
    chart.groups[0].series.truncate(1);
    chart.groups[0].series[0].values = Numbers::new((0..count).map(|i| f64::from(i % 97)));
    let mut names = |categories: Categories| {
        chart.groups[0].series[0].categories = categories;
        let picture = lay_out(&chart, 480.0, 288.0);
        let last = picture
            .marks
            .iter()
            .filter(|mark| mark.part == Part::Axis(0) && matches!(mark.ink, Ink::Text { .. }))
            .filter_map(|mark| mark.bounds())
            .map(|at| at.right())
            .fold(0.0, f32::max);
        assert!(last > picture.plot.x + picture.plot.width * 0.8, "{last}");
        texts(&picture, |part| part == Part::Axis(0))
    };
    let mut dates = Numbers::new((0..count).map(|i| f64::from(21_916 + i)));
    dates.format = "yyyy-mm-dd".into();
    let said = names(Categories::Numbers(dates));
    assert_eq!(said[..2], ["1960-01-01", "1970-01-01"]);
    assert_eq!(said.last().unwrap(), "2010-01-01");
    let said = names(Categories::Numbers(Numbers::new(
        (1..=count).map(f64::from),
    )));
    assert_eq!(said[0], "1");
    assert!(said.len() > 5 && said.len() < 30, "{said:?}");
    let said = names(Categories::names((0..count).map(|i| format!("第{i}号"))));
    assert!(said.len() > 5 && said.len() < 60, "{}", said.len());
}

#[test]
fn labels_say_what_they_are_asked_to() {
    let mut chart = new(ChartKind::Pie);
    chart.groups[0].labels = Some(DataLabels {
        look: LabelLook {
            value: false,
            category: true,
            percent: true,
            separator: Some(": ".into()),
            ..LabelLook::default()
        },
        ..DataLabels::default()
    });
    let picture = lay_out(&chart, 360.0, 216.0);
    let said = texts(&picture, |part| matches!(part, Part::Label(..)));
    let mut said: Vec<String> = said;
    said.sort();
    assert_eq!(
        said,
        [
            "第一季度: 59%",
            "第三季度: 10%",
            "第二季度: 23%",
            "第四季度: 9%"
        ]
    );
    // One taken out, one reworded.
    let labels = chart.groups[0].labels.as_mut().unwrap();
    labels.points.insert(
        0,
        PointLabel {
            deleted: true,
            ..PointLabel::default()
        },
    );
    labels.points.insert(
        1,
        PointLabel {
            words: vec![Run {
                text: "最好的一季".into(),
                look: TextLook::default(),
            }],
            ..PointLabel::default()
        },
    );
    let picture = lay_out(&chart, 360.0, 216.0);
    let said = texts(&picture, |part| matches!(part, Part::Label(..)));
    assert!(
        said.len() == 3 && said.contains(&"最好的一季".to_owned()),
        "{said:?}"
    );
}

#[test]
fn blanks_break_a_line_or_not() {
    let mut chart = new(ChartKind::Line);
    chart.groups[0].series.truncate(1);
    chart.groups[0].series[0].values.values =
        vec![Some(1.0), Some(2.0), None, Some(3.0), Some(4.0)];
    let part = Part::Series(SeriesAt {
        group: 0,
        series: 0,
    });
    let pieces = |blanks| {
        let mut chart = chart.clone();
        chart.blanks = blanks;
        let picture = lay_out(&chart, 360.0, 216.0);
        picture
            .marks
            .iter()
            .filter(|mark| mark.part == part)
            .count()
    };
    assert_eq!(pieces(Blanks::Gap), 2);
    assert_eq!(pieces(Blanks::Span), 1);
    assert_eq!(pieces(Blanks::Zero), 1);
}

#[test]
fn the_plot_goes_where_it_is_put() {
    let mut chart = new(ChartKind::ColumnClustered);
    chart.plot_place = Some(Place {
        x: Some(0.2),
        y: Some(0.3),
        width: Some(0.5),
        height: Some(0.4),
        inner: true,
        moved: false,
    });
    let plot = lay_out(&chart, 400.0, 200.0).plot;
    let off = [
        plot.x - 80.0,
        plot.y - 60.0,
        plot.width - 200.0,
        plot.height - 80.0,
    ];
    assert!(off.iter().all(|off| off.abs() < 0.01), "{plot:?}");
}

#[test]
fn a_chart_without_its_axes_or_data_is_still_drawn() {
    let mut chart = new(ChartKind::ColumnClustered);
    chart.axes.clear();
    let picture = lay_out(&chart, 360.0, 216.0);
    assert!(picture.bounds_of(point(0, 0)).is_some());
    for kind in ChartKind::ALL {
        let mut chart = new(*kind);
        for group in &mut chart.groups {
            for series in &mut group.series {
                series.values.values.clear();
            }
        }
        lay_out(&chart, 360.0, 216.0);
        for group in &mut chart.groups {
            group.series.clear();
        }
        lay_out(&chart, 360.0, 216.0);
        chart.groups.clear();
        lay_out(&chart, 360.0, 216.0);
    }
}

#[test]
fn charts_read_back_as_they_were_written() {
    for kind in ChartKind::ALL {
        let mut chart = new(*kind);
        chart.data_table = Some(DataTable::default());
        let text = serde_json::to_string(&chart).unwrap();
        let back: Chart = serde_json::from_str(&text).unwrap();
        assert!(back == chart, "{kind:?}");
    }
}

#[test]
fn what_is_in_front_is_drawn_last() {
    let picture = lay_out(&new(ChartKind::Column3d), 360.0, 216.0);
    let last_of = |series: usize| {
        let is_it = |part: Part| matches!(part, Part::Point(at, _) if at.series == series);
        picture.marks.iter().rposition(|mark| is_it(mark.part))
    };
    assert!(last_of(0) > last_of(1) && last_of(1) > last_of(2));
    // Turned about, the last series is in front.
    let mut chart = new(ChartKind::Column3d);
    chart.view.as_mut().unwrap().rotation = 170.0;
    let picture = lay_out(&chart, 360.0, 216.0);
    let first_of = |series: usize| {
        let is_it = |part: Part| matches!(part, Part::Point(at, _) if at.series == series);
        picture.marks.iter().position(|mark| is_it(mark.part))
    };
    assert!(first_of(0) < first_of(1) && first_of(1) < first_of(2));
}

#[test]
fn solid_columns_are_as_high_as_their_values() {
    let mut chart = new(ChartKind::Column3dClustered);
    chart.groups[0].series.truncate(1);
    let picture = lay_out(&chart, 360.0, 216.0);
    // Their fronts are not at a slant.
    let front = |i: usize| {
        let marks = picture.marks.iter().filter(|mark| mark.part == point(0, i));
        let mut rects = marks.filter_map(|mark| match &mark.ink {
            Ink::Shape { path, shade, .. } if *shade == 0.0 => path.bounds(),
            _ => None,
        });
        rects.next_back().unwrap()
    };
    let values = [4.3, 2.5, 3.5, 4.5];
    let unit = front(0).height / values[0];
    for (i, value) in values.into_iter().enumerate() {
        assert!((front(i).height - unit * value).abs() < 0.1, "{i}");
    }
}

#[test]
fn a_surface_is_named_by_its_bands() {
    let picture = lay_out(&new(ChartKind::Surface), 360.0, 216.0);
    let names = texts(&picture, |part| matches!(part, Part::LegendEntry(_)));
    assert_eq!(names, ["0–1", "1–2", "2–3", "3–4", "4–5", "5–6"]);
    // The same bands however large it is drawn.
    let ticks = |width: f32, height: f32| {
        let picture = lay_out(&new(ChartKind::Surface), width, height);
        texts(&picture, |part| part == Part::Axis(1))
    };
    assert_eq!(ticks(360.0, 216.0), ["0", "1", "2", "3", "4", "5", "6"]);
}

#[test]
fn labels_keep_clear_of_the_axis() {
    let table = Table {
        categories: Categories::names(["一月", "二月", "三月"]),
        series: vec![(Name::from("利润"), Numbers::new([32.0, -36.0, 41.0]))],
    };
    let mut chart = Chart::new(ChartKind::ColumnClustered, &table, 9.0);
    chart.axes[0].labels = AxisLabels::Low;
    chart.groups[0].labels = Some(DataLabels::default());
    let at = |series: usize, point: usize| Part::Label(SeriesAt { group: 0, series }, point);
    let picture = lay_out(&chart, 360.0, 216.0);
    // The one that would be on a month is in its column.
    let (label, bar) = (bounds(&picture, at(0, 1)), bounds(&picture, point(0, 1)));
    assert!(label.bottom() < bar.bottom() && label.y > bar.y);
    let (label, bar) = (bounds(&picture, at(0, 2)), bounds(&picture, point(0, 2)));
    assert!(label.bottom() < bar.y);
    // One that was put there stays there.
    let place = Place {
        x: Some(0.0),
        y: Some(0.0),
        moved: true,
        ..Place::default()
    };
    let own = PointLabel {
        place: Some(place),
        ..PointLabel::default()
    };
    chart.groups[0]
        .labels
        .as_mut()
        .unwrap()
        .points
        .insert(1, own);
    let picture = lay_out(&chart, 360.0, 216.0);
    let (label, bar) = (bounds(&picture, at(0, 1)), bounds(&picture, point(0, 1)));
    assert!(label.y > bar.bottom());
}

#[test]
fn the_lines_of_two_pies_only_touch_them() {
    let picture = lay_out(&new(ChartKind::PieOfPie), 360.0, 216.0);
    let circle = |points: std::ops::RangeInclusive<usize>| {
        let at = points
            .map(|i| bounds(&picture, point(0, i)))
            .reduce(Rect::union)
            .unwrap();
        (at.center(), at.width.max(at.height) / 2.0)
    };
    let ((x, y), radius) = circle(4..=5);
    let line = picture
        .marks
        .iter()
        .find(|mark| mark.part == Part::SeriesLines(0))
        .and_then(|mark| match &mark.ink {
            Ink::Shape { path, .. } => Some(path.flatten(0.1)),
            Ink::Text { .. } => None,
        })
        .unwrap();
    for (points, _) in line {
        for i in 0..=20 {
            let share = i as f32 / 20.0;
            let (a, b) = (points[0], points[1]);
            let (px, py) = (a.0 + (b.0 - a.0) * share, a.1 + (b.1 - a.1) * share);
            assert!((px - x).hypot(py - y) > radius - 0.5);
        }
    }
}

#[test]
fn an_equation_finds_a_free_place() {
    let mut chart = new(ChartKind::Scatter);
    chart.groups[0].series[0].trendlines = vec![Trendline {
        show_equation: true,
        show_r_squared: true,
        ..Trendline::default()
    }];
    let picture = lay_out(&chart, 360.0, 216.0);
    let label = bounds(
        &picture,
        Part::TrendlineLabel(
            SeriesAt {
                group: 0,
                series: 0,
            },
            0,
        ),
    );
    for mark in &picture.marks {
        if let (Part::Point(..), Some(dot)) = (mark.part, mark.bounds()) {
            let (x, y) = dot.center();
            assert!(!label.contains(x, y), "{dot:?} under {label:?}");
        }
    }
}
