//! Picking parts of a chart with the pointer and the keys, taking them out,
//! and putting them elsewhere.

mod common;

use common::{lay_out, new};
use kernova_chart::model::*;
use kernova_chart::pick::Step;
use kernova_chart::picture::Ink;
use kernova_chart::{Chart, ChartKind, Part, Picture, SeriesAt};
use kernova_drawing::Rect;
use std::collections::HashSet;

const FIRST: SeriesAt = SeriesAt {
    group: 0,
    series: 0,
};

/// A chart with everything on it that its kind can have.
fn full(kind: ChartKind) -> Chart {
    let mut chart = new(kind);
    chart.title.get_or_insert_with(|| Title::typed("标题"));
    chart.legend.get_or_insert_default();
    for axis in &mut chart.axes {
        axis.title = Some(Title::typed("轴"));
        axis.major_gridlines = Some(Look::default());
    }
    for series in chart.groups.iter_mut().flat_map(|group| &mut group.series) {
        series.labels = Some(DataLabels {
            look: LabelLook {
                value: true,
                ..LabelLook::default()
            },
            ..DataLabels::default()
        });
    }
    chart
}

fn drawn(chart: &Chart) -> Picture {
    lay_out(chart, 480.0, 288.0)
}

#[test]
fn whatever_is_drawn_can_be_picked() {
    for kind in ChartKind::ALL {
        let picture = drawn(&full(*kind));
        let parts = picture.parts();
        assert_eq!(parts[..2], [Part::Area, Part::PlotArea], "{kind:?}");
        let mut seen = HashSet::new();
        for mark in &picture.marks {
            // Words, in their middle; a shape may have a hole there.
            let Some(at) = mark.bounds() else { continue };
            let whole = mark.part.whole();
            assert!(parts.contains(&whole), "{kind:?}: {whole:?}");
            if matches!(mark.ink, Ink::Text { .. }) {
                let (x, y) = at.center();
                seen.insert(picture.click(None, x, y, 2.0));
            }
        }
        for part in &parts {
            let has_words = matches!(part, Part::Title | Part::AxisTitle(_) | Part::Labels(_));
            assert!(!has_words || seen.contains(part), "{kind:?}: {part:?}");
        }
        // Between the words of an axis is the axis too, and in the empty
        // plot the plot.
        let corner = picture.click(None, 1.0, 1.0, 2.0);
        assert_eq!(corner, Part::Area, "{kind:?}");
    }
}

#[test]
fn a_second_click_goes_into_a_series_its_labels_and_the_legend() {
    let chart = full(ChartKind::ColumnClustered);
    let picture = drawn(&chart);
    let column = Part::Point(FIRST, 2);
    let (x, y) = picture.bounds_of(column).unwrap().center();
    let once = picture.click(None, x, y, 2.0);
    assert_eq!(once, Part::Series(FIRST));
    assert_eq!(picture.click(Some(once), x, y, 2.0), column);
    // Another point of the same series at once; another series as a whole.
    let (x, y) = picture.bounds_of(Part::Point(FIRST, 0)).unwrap().center();
    let next = picture.click(Some(column), x, y, 2.0);
    assert_eq!(next, Part::Point(FIRST, 0));
    let second = SeriesAt { series: 1, ..FIRST };
    let (x, y) = picture.bounds_of(Part::Point(second, 0)).unwrap().center();
    let other = picture.click(Some(next), x, y, 2.0);
    assert_eq!(other, Part::Series(second));

    for (one, whole) in [
        (Part::Label(FIRST, 1), Part::Labels(FIRST)),
        (Part::LegendEntry(1), Part::Legend),
    ] {
        let (x, y) = picture.bounds_of(one).unwrap().center();
        assert_eq!(picture.click(None, x, y, 2.0), whole);
        assert_eq!(picture.click(Some(whole), x, y, 2.0), one);
    }
}

#[test]
fn a_click_on_a_line_without_markers_finds_its_nearest_point() {
    let chart = new(ChartKind::Line);
    let picture = drawn(&chart);
    let series = Part::Series(FIRST);
    let dots = picture.around(series).dots;
    assert_eq!(dots.len(), 4);
    let (a, b) = (dots[1], dots[2]);
    // A third of the way from the second point to the third.
    let on = |share: f32| (a.0 + (b.0 - a.0) * share, a.1 + (b.1 - a.1) * share);
    let (x, y) = on(0.33);
    assert_eq!(picture.click(None, x, y, 3.0), series);
    assert_eq!(
        picture.click(Some(series), x, y, 3.0),
        Part::Point(FIRST, 1)
    );
    let (x, y) = on(0.67);
    assert_eq!(
        picture.click(Some(series), x, y, 3.0),
        Part::Point(FIRST, 2)
    );
}

#[test]
fn the_arrow_keys_go_through_all_parts_and_back() {
    for kind in ChartKind::ALL {
        let picture = drawn(&full(*kind));
        let parts = picture.parts();
        let (mut up, mut down) = (Part::Area, Part::Area);
        let mut seen = vec![up];
        for _ in 1..parts.len() {
            up = picture.step(up, Step::Up);
            seen.push(up);
        }
        assert_eq!(seen, parts, "{kind:?}");
        assert_eq!(picture.step(up, Step::Up), Part::Area);
        for _ in 0..parts.len() {
            down = picture.step(down, Step::Down);
        }
        assert_eq!(down, Part::Area);
    }
    let picture = drawn(&full(ChartKind::Pie));
    let mut at = Part::Series(FIRST);
    for wanted in 0..4 {
        at = picture.step(at, Step::Right);
        assert_eq!(at, Part::Point(FIRST, wanted));
    }
    assert_eq!(picture.step(at, Step::Right), Part::Series(FIRST));
    assert_eq!(picture.step(at, Step::Left), Part::Point(FIRST, 2));
    assert_eq!(at.outer(), Some(Part::Series(FIRST)));
    assert_eq!(Part::Series(FIRST).outer(), Some(Part::Area));
    assert_eq!(Part::Area.outer(), None);
}

#[test]
fn what_is_picked_can_be_seen() {
    for kind in ChartKind::ALL {
        let picture = drawn(&full(*kind));
        for part in picture.parts() {
            let around = picture.around(part);
            assert_eq!(
                around == Default::default(),
                part == Part::Area,
                "{kind:?}: {part:?}"
            );
            assert!(around.dots.len() <= 200, "{kind:?}: {part:?}");
            let whole = Rect::new(-9.0, -9.0, 498.0, 306.0);
            for (x, y) in around.dots {
                assert!(whole.contains(x, y), "{kind:?}: {part:?}: {x} {y}");
            }
        }
    }
}

#[test]
fn what_is_taken_out_is_gone_and_the_rest_stays() {
    for kind in ChartKind::ALL {
        let chart = full(*kind);
        let picture = drawn(&chart);
        for part in picture.parts() {
            let mut less = chart.clone();
            let taken = less.remove(part);
            assert_eq!(taken, chart.can_remove(part));
            assert_eq!(taken, less != chart, "{kind:?}: {part:?}");
            // The line over sorted categories is not a series of its own.
            let made =
                matches!(part, Part::Series(at) if at.series > 0) && *kind == ChartKind::Pareto;
            let stays = matches!(part, Part::Area | Part::PlotArea | Part::Walls) || made;
            assert_eq!(taken, !stays, "{kind:?}: {part:?}");
            let after = drawn(&less);
            let gone = match part {
                // The next series has its place now.
                Part::Series(_) if !made => less.series().count() + 1 == chart.series().count(),
                _ => stays || !after.parts().contains(&part),
            };
            assert!(gone, "{kind:?}: {part:?}");
        }
    }
}

#[test]
fn a_series_goes_with_its_axes_and_its_entry() {
    let mut chart = new(ChartKind::ColumnLineSecondary);
    let line = SeriesAt {
        group: 1,
        series: 0,
    };
    assert_eq!((chart.groups.len(), chart.axes.len()), (2, 4));
    let legend = chart.legend.get_or_insert_default();
    legend.hidden = vec![1, 2];
    let colors: Vec<u32> = chart.series().map(|(_, series)| series.id).collect();
    assert!(chart.remove(Part::Series(line)));
    assert_eq!((chart.groups.len(), chart.axes.len()), (1, 2));
    assert_eq!(chart.legend.as_ref().unwrap().hidden, [1]);
    // The others are as they were, with their own colours.
    let left: Vec<u32> = chart.series().map(|(_, series)| series.id).collect();
    assert_eq!(left, colors[..colors.len() - 1]);

    // The last one leaves an empty chart, which is still drawn.
    let mut chart = new(ChartKind::Pie);
    assert!(chart.remove(Part::Series(FIRST)));
    assert_eq!(chart.series().count(), 0);
    drawn(&chart);
    assert!(!chart.remove(Part::Series(FIRST)));
    // Nor is there a way to take a point alone.
    assert!(!new(ChartKind::Pie).remove(Part::Point(FIRST, 0)));
}

#[test]
fn labels_of_all_are_taken_from_one() {
    let mut chart = new(ChartKind::ColumnClustered);
    let look = LabelLook {
        value: true,
        ..LabelLook::default()
    };
    chart.groups[0].labels = Some(DataLabels {
        look,
        ..DataLabels::default()
    });
    let labelled = |chart: &Chart| {
        let parts = drawn(chart).parts();
        parts
            .iter()
            .filter(|part| matches!(part, Part::Labels(_)))
            .count()
    };
    assert_eq!(labelled(&chart), 3);
    let mut one_less = chart.clone();
    assert!(one_less.remove(Part::Label(FIRST, 1)));
    assert!(!one_less.remove(Part::Label(FIRST, 1)));
    let picture = drawn(&one_less);
    assert!(picture.bounds_of(Part::Label(FIRST, 0)).is_some());
    assert!(picture.bounds_of(Part::Label(FIRST, 1)).is_none());
    assert!(chart.remove(Part::Labels(FIRST)));
    assert_eq!(labelled(&chart), 2);
}

#[test]
fn a_part_goes_where_it_is_dragged_and_stays_there_at_another_size() {
    let chart = full(ChartKind::ColumnClustered);
    let before = drawn(&chart);
    let moving = before.parts().into_iter().filter(|part| part.moves());
    let moving: Vec<Part> = moving.chain([Part::Label(FIRST, 1)]).collect();
    assert_eq!(moving.len(), 6, "{moving:?}");
    for part in moving {
        let mut moved = chart.clone();
        let from = before.frame_of(part).unwrap();
        // Two steps, as two drags.
        let to = Rect::new(from.x + 12.0, from.y - 7.0, from.width, from.height);
        assert!(moved.put(&before, part, from, to));
        let after = drawn(&moved);
        let at = after.frame_of(part).unwrap();
        let near = |a: Rect, b: Rect| {
            let apart = (a.x - b.x).abs() + (a.y - b.y).abs();
            assert!(apart < 1.0, "{part:?}: {a:?} for {b:?}");
        };
        near(at, to);
        let again = Rect::new(at.x - 5.0, at.y + 9.0, at.width, at.height);
        assert!(moved.put(&after, part, at, again));
        near(drawn(&moved).frame_of(part).unwrap(), again);
        assert!(!moved.put(&after, part, at, at));
    }

    let mut moved = chart.clone();
    let plot = before.frame_of(Part::PlotArea).unwrap();
    let to = Rect::new(
        plot.x + 10.0,
        plot.y + 10.0,
        plot.width / 2.0,
        plot.height / 2.0,
    );
    assert!(moved.put(&before, Part::PlotArea, plot, to));
    let large = lay_out(&moved, 960.0, 576.0);
    let at = large.frame_of(Part::PlotArea).unwrap();
    assert!((at.x - to.x * 2.0).abs() < 0.5 && (at.width - to.width * 2.0).abs() < 0.5);
}

#[test]
fn a_title_is_typed_over_in_the_look_it_has() {
    let mut chart = full(ChartKind::ColumnClustered);
    let axis = Part::AxisTitle(1);
    chart.title = Some(Title::typed("旧的"));
    if let Some(Title {
        words: Words::Typed(runs),
        ..
    }) = &mut chart.title
    {
        runs[0].look.size = Some(20.0);
    }
    assert!(chart.type_over(Part::Title, "一季度销量"));
    assert!(chart.type_over(axis, "万台"));
    let picture = drawn(&chart);
    assert_eq!(picture.words_of(Part::Title), "一季度销量");
    assert_eq!(picture.words_of(axis), "万台");
    let Words::Typed(runs) = &chart.title_at(Part::Title).unwrap().words else {
        panic!("typed over");
    };
    assert_eq!(runs[0].look.size, Some(20.0));
    // Nothing typed takes the title away, and a bar has no words.
    assert!(chart.type_over(Part::Title, " "));
    assert!(chart.title.is_none());
    assert!(!chart.type_over(Part::Title, "没有了"));
    assert!(!chart.type_over(Part::Series(FIRST), "柱子"));
}
