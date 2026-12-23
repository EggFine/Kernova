//! What can be put on a chart: every element offered for a kind shows once
//! it is on, and is gone once it is off.

mod common;

use common::{lay_out, new};
use kernova_chart::elements::{Choice, Element, Spread, Trending};
use kernova_chart::model::{AxisKind, Kind, LabelSide, LegendSide};
use kernova_chart::picture::{Ink, Mark};
use kernova_chart::{Chart, ChartKind, Part, SeriesAt};

/// Whether a mark is words, other than the legend's.
fn is_text(mark: &Mark) -> bool {
    matches!(mark.ink, Ink::Text { .. })
        && !matches!(mark.part, Part::Legend | Part::LegendEntry(_))
}

/// Whether a mark of the chart belongs to an element.
fn shows(chart: &Chart, element: Element) -> bool {
    let picture = lay_out(chart, 480.0, 300.0);
    picture.marks.iter().any(|mark| match element {
        Element::Axes => matches!(mark.part, Part::Axis(_)),
        Element::AxisTitles => matches!(mark.part, Part::AxisTitle(_)),
        Element::Title => mark.part == Part::Title,
        // The names in a treemap belong to its pieces.
        Element::Labels => {
            let named = matches!(chart.groups[0].kind, Kind::Treemap { .. } | Kind::Sunburst);
            matches!(mark.part, Part::Label(..) | Part::Labels(_))
                || (named && mark.part != Part::Title && is_text(mark))
        }
        Element::Table => mark.part == Part::DataTable,
        Element::Errors => matches!(mark.part, Part::ErrorBars(..)),
        Element::Gridlines => {
            matches!(mark.part, Part::MajorGridlines(_) | Part::MinorGridlines(_))
        }
        Element::Legend => matches!(mark.part, Part::Legend | Part::LegendEntry(_)),
        Element::Lines => matches!(
            mark.part,
            Part::DropLines(_) | Part::HighLowLines(_) | Part::SeriesLines(_)
        ),
        Element::Trendline => matches!(mark.part, Part::Trendline(..)),
        Element::UpDownBars => matches!(mark.part, Part::UpBars(_) | Part::DownBars(_)),
    })
}

#[test]
fn what_is_offered_shows_once_it_is_on_and_goes_once_it_is_off() {
    for &kind in ChartKind::ALL {
        for element in Element::ALL {
            let mut chart = new(kind);
            if !chart.takes(element) {
                assert!(!chart.has(element, None), "{kind:?} has {element:?}");
                continue;
            }
            chart.show(element, false, None);
            assert!(!chart.has(element, None), "{kind:?} {element:?} is off");
            assert!(!shows(&chart, element), "{kind:?} still draws {element:?}");
            chart.show(element, true, None);
            assert!(chart.has(element, None), "{kind:?} {element:?} is on");
            assert!(shows(&chart, element), "{kind:?} does not draw {element:?}");
        }
    }
}

#[test]
fn each_choice_can_be_on_and_off() {
    for &kind in ChartKind::ALL {
        for element in Element::ALL {
            let mut chart = new(kind);
            chart.show(element, false, None);
            // The axes have to be there for their titles.
            chart.show(Element::Axes, true, None);
            for choice in chart.choices(element, None) {
                assert_eq!(choice.element(), element);
                chart.turn(choice, true, None);
                assert!(chart.is_on(choice, None), "{kind:?} {choice:?}");
                let on = chart.choices(element, None).into_iter();
                let on = on.filter(|choice| chart.is_on(*choice, None)).count();
                assert!(on == 1 || !element.is_one(), "{kind:?} {choice:?}: {on}");
            }
            for choice in chart.choices(element, None) {
                chart.turn(choice, false, None);
                assert!(!chart.is_on(choice, None), "{kind:?} {choice:?} stays");
            }
        }
    }
}

#[test]
fn only_what_office_draws_is_offered() {
    let takes = |kind, element| new(kind).takes(element);
    use ChartKind as K;
    use Element as E;
    for (kind, element, wanted) in [
        (K::Pie, E::Axes, false),
        (K::Pie, E::Errors, false),
        (K::Pie, E::Labels, true),
        (K::Pie, E::Table, false),
        (K::ColumnClustered, E::Table, true),
        (K::ColumnClustered, E::Trendline, true),
        (K::ColumnClustered, E::Lines, false),
        (K::ColumnStacked, E::Trendline, false),
        (K::ColumnStacked, E::Lines, true),
        (K::ColumnStacked, E::Errors, false),
        (K::Line, E::UpDownBars, true),
        (K::Line, E::Lines, true),
        (K::Radar, E::AxisTitles, false),
        (K::Radar, E::Gridlines, true),
        (K::Scatter, E::Table, false),
        (K::Scatter, E::Errors, true),
        (K::Treemap, E::Legend, true),
        (K::Treemap, E::Gridlines, false),
    ] {
        assert_eq!(takes(kind, element), wanted, "{kind:?} {element:?}");
    }
}

#[test]
fn an_element_of_series_goes_on_the_series_picked_alone() {
    let mut chart = new(ChartKind::ColumnClustered);
    let second = Some(SeriesAt {
        group: 0,
        series: 1,
    });
    for (element, choice) in [
        (Element::Labels, Choice::Labels(Some(LabelSide::InsideEnd))),
        (Element::Errors, Choice::Errors(Spread::Percent)),
        (Element::Trendline, Choice::Trendline(Trending::Forecast)),
    ] {
        assert!(element.is_of_series());
        chart.turn(choice, true, second);
        assert!(chart.is_on(choice, second));
        assert!(chart.has(element, None));
        let first = Some(SeriesAt {
            group: 0,
            series: 0,
        });
        assert!(!chart.has(element, first), "{element:?}");
    }
    let line = &chart.groups[0].series[1].trendlines[0];
    assert_eq!(line.forward, 2.0);
    // Off again, from the others too.
    chart.show(Element::Labels, true, None);
    chart.show(Element::Labels, false, second);
    assert!(!chart.has(Element::Labels, second));
}

#[test]
fn labels_shared_by_a_group_can_be_taken_from_one_series() {
    let mut chart = new(ChartKind::ColumnClustered);
    chart.groups[0].labels = Some(Default::default());
    let at = |series| Some(SeriesAt { group: 0, series });
    chart.show(Element::Labels, false, at(1));
    assert!(chart.has(Element::Labels, at(0)));
    assert!(!chart.has(Element::Labels, at(1)));
    assert!(chart.has(Element::Labels, at(2)));
}

#[test]
fn what_was_set_on_an_element_stays_when_it_only_changes_its_place() {
    let mut chart = new(ChartKind::ColumnClustered);
    let legend = chart.legend.as_mut().unwrap();
    legend.text.bold = Some(true);
    legend.place = Some(Default::default());
    assert!(!chart.is_on(Choice::Legend(LegendSide::Bottom), None));
    chart.turn(Choice::Legend(LegendSide::Top), true, None);
    let legend = chart.legend.as_ref().unwrap();
    assert_eq!(
        (legend.side, legend.text.bold),
        (LegendSide::Top, Some(true))
    );
    assert_eq!(legend.place, None);
}

#[test]
fn putting_axes_back_leaves_those_hidden_that_office_hides() {
    let mut chart = new(ChartKind::ColumnLineSecondary);
    let shown =
        |chart: &Chart| -> Vec<bool> { chart.axes.iter().map(|axis| !axis.deleted).collect() };
    let before = shown(&chart);
    assert!(before.contains(&false));
    chart.show(Element::Axes, false, None);
    chart.show(Element::Axes, true, None);
    assert_eq!(shown(&chart), before);
}

#[test]
fn gridlines_go_on_the_axis_of_values_by_themselves() {
    let mut chart = new(ChartKind::BarClustered);
    chart.show(Element::Gridlines, false, None);
    chart.show(Element::Gridlines, true, None);
    for axis in &chart.axes {
        let ruled = axis.major_gridlines.is_some();
        assert_eq!(ruled, axis.kind == AxisKind::Value);
    }
    assert!(matches!(chart.groups[0].kind, Kind::Bar(_)));
}
