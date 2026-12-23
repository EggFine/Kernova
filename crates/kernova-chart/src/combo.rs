//! Combinations: a chart whose series are drawn as kinds of their own,
//! some of them against a second value axis. 自定义组合.

use crate::ChartKind;
use crate::kinds::{SECOND_CATEGORY_AXIS, SECOND_VALUE_AXIS};
use crate::model::*;

/// How one series of a combination is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: ChartKind,
    /// Whether it is measured against the axis on the other side: 次坐标轴.
    pub second: bool,
}

/// The kinds a series of a combination can have, from back to front.
pub const PARTS: [ChartKind; 12] = [
    ChartKind::Area,
    ChartKind::AreaStacked,
    ChartKind::AreaPercent,
    ChartKind::ColumnClustered,
    ChartKind::ColumnStacked,
    ChartKind::ColumnPercent,
    ChartKind::Line,
    ChartKind::LineStacked,
    ChartKind::LinePercent,
    ChartKind::LineMarkers,
    ChartKind::LineMarkersStacked,
    ChartKind::LineMarkersPercent,
];

fn behind(kind: ChartKind) -> usize {
    let at = PARTS.iter().position(|part| *part == kind);
    at.unwrap_or(PARTS.len())
}

/// The part a group of a chart is; `None` where a combination cannot have
/// it.
fn part_of(chart: &Chart, group: &Group) -> Option<Part> {
    let alone = Chart {
        groups: vec![Group {
            labels: None,
            ..group.clone()
        }],
        ..Chart::default()
    };
    let kind = alone.kind().filter(|kind| PARTS.contains(kind))?;
    Some(Part {
        kind,
        second: chart.is_second(group),
    })
}

impl Chart {
    /// The series as lists of them name them: in the order they are drawn,
    /// or, where they are drawn as several kinds, the first made first.
    pub fn listed(&self) -> Vec<(&Group, &Series)> {
        let mut listed: Vec<(&Group, &Series)> = self.series().collect();
        if self.groups.len() > 1 {
            listed.sort_by_key(|(_, series)| series.id);
        }
        listed
    }

    /// How each of its series is drawn, in the order of [`Chart::listed`];
    /// `None` where the chart holds something no combination can, such as
    /// slices or depth.
    pub fn parts(&self) -> Option<Vec<Part>> {
        let listed = self.listed();
        let parts = listed.iter().map(|(group, _)| part_of(self, group));
        parts
            .collect::<Option<Vec<Part>>>()
            .filter(|parts| !parts.is_empty())
    }

    /// The chart with each of its series, in the order of
    /// [`Chart::listed`], drawn as `parts` says; those it says nothing of
    /// are drawn as the last it does.
    pub fn combined(&self, parts: &[Part]) -> Chart {
        let plain = Part {
            kind: ChartKind::ColumnClustered,
            second: false,
        };
        let last = parts.last().copied().unwrap_or(plain);
        let mut wanted: Vec<Part> = (0..self.series().count())
            .map(|at| parts.get(at).copied().unwrap_or(last))
            .collect();
        // One side is always the first.
        if wanted.iter().all(|part| part.second) {
            wanted.iter_mut().for_each(|part| part.second = false);
        }
        let mut distinct: Vec<Part> = Vec::new();
        for part in &wanted {
            if !distinct.contains(part) {
                distinct.push(*part);
            }
        }
        distinct.sort_by_key(|part| (part.second, behind(part.kind)));
        let ids: Vec<u32> = self.listed().iter().map(|(_, one)| one.id).collect();
        let mut made: Option<Chart> = None;
        for part in distinct {
            let mut alone = self.as_kind(part.kind);
            let Some(mut group) = alone.groups.pop() else {
                continue;
            };
            group.series.retain(|series| {
                let at = ids.iter().position(|id| *id == series.id);
                at.and_then(|at| wanted.get(at)) == Some(&part)
            });
            let chart = made.get_or_insert(alone);
            if part.second {
                if chart.axis(SECOND_VALUE_AXIS).is_none() {
                    chart.axes.extend(self.second_axes(part.kind));
                }
                group.axes = vec![SECOND_CATEGORY_AXIS, SECOND_VALUE_AXIS];
            }
            chart.groups.push(group);
        }
        let Some(mut made) = made else {
            return self.clone();
        };
        // Only areas alone reach the ends of the axis, or columns would be
        // cut off there; and what is on both sides stands over each other.
        let areas = |group: &Group| matches!(group.kind, Kind::Area(_));
        let between = !made.groups.iter().all(areas);
        for axis in &mut made.axes {
            if matches!(axis.kind, AxisKind::Category { .. } | AxisKind::Date) {
                axis.between = between;
            }
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Phrases, Table};
    use ChartKind::*;

    fn part(kind: ChartKind, second: bool) -> Part {
        Part { kind, second }
    }

    fn three() -> Chart {
        let table = Table::sample(ColumnClustered, &Phrases::chinese());
        assert_eq!(table.series.len(), 3);
        Chart::new(ColumnClustered, &table, 9.0)
    }

    fn names(chart: &Chart) -> Vec<String> {
        let listed = chart.listed();
        listed
            .iter()
            .map(|(_, one)| one.name.text.clone())
            .collect()
    }

    #[test]
    fn every_two_kinds_can_be_combined_and_told_again() {
        let chart = three();
        for one in PARTS {
            for two in PARTS {
                for second in [false, true] {
                    let parts = [part(two, second), part(one, false), part(two, second)];
                    let made = chart.combined(&parts);
                    assert!(made.has_own_ids(), "{one:?} {two:?}");
                    assert_eq!(made.parts().as_deref(), Some(&parts[..]), "{one:?} {two:?}");
                    assert_eq!(names(&made), names(&chart));
                    // And made plain again, each series is where it was.
                    let plain = made.as_kind(ColumnClustered);
                    assert_eq!(names(&plain), names(&chart));
                    assert_eq!(plain.groups.len(), 1);
                }
            }
        }
    }

    #[test]
    fn the_known_combinations_are_those_of_the_gallery() {
        let chart = three();
        let line = |second| {
            [
                part(ColumnClustered, false),
                part(ColumnClustered, false),
                part(Line, second),
            ]
        };
        assert_eq!(chart.combined(&line(false)).kind(), Some(ColumnLine));
        assert_eq!(
            chart.combined(&line(true)).kind(),
            Some(ColumnLineSecondary)
        );
        let stacked = [
            part(ColumnStacked, false),
            part(ColumnStacked, false),
            part(Line, false),
        ];
        assert_eq!(chart.combined(&stacked).kind(), None);
        // The areas are behind, whichever series comes first.
        let area = [
            part(ColumnClustered, false),
            part(AreaStacked, false),
            part(AreaStacked, false),
        ];
        let made = chart.combined(&area);
        assert_eq!(made.kind(), Some(AreaColumn));
        assert!(made.axes[0].between);
        for kind in [ColumnLine, ColumnLineSecondary, AreaColumn] {
            let parts = chart.as_kind(kind).parts().expect("a combination");
            assert_eq!(chart.combined(&parts).kind(), Some(kind));
        }
    }

    #[test]
    fn what_has_no_axes_or_has_depth_is_no_combination() {
        let chart = three();
        for kind in [
            Pie,
            Column3dClustered,
            BarClustered,
            Scatter,
            Treemap,
            Waterfall,
        ] {
            assert_eq!(chart.as_kind(kind).parts(), None, "{kind:?}");
        }
    }

    #[test]
    fn one_axis_is_always_the_first() {
        let made = three().combined(&[part(Line, true)]);
        assert_eq!(made.parts().unwrap(), vec![part(Line, false); 3]);
        assert_eq!(made.axes.len(), 2);
    }
}
