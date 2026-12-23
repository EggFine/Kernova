//! Going through all that a chart is dressed in.

use crate::model::*;
use kernova_drawing::Color;
use kernova_drawing::style::{Fill, PictureId};

/// Something of a chart that has colours.
enum Dress<'a> {
    Look(&'a mut Look),
    Text(&'a mut TextLook),
    Color(&'a mut Color),
}

type Visit<'a> = dyn FnMut(Dress<'_>) + 'a;

impl Chart {
    /// Goes through every colour of the chart.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        self.each_dress(&mut |dress| match dress {
            Dress::Look(look) => {
                look.fill.iter_mut().for_each(|fill| fill.each_color(f));
                look.line.iter_mut().for_each(|line| line.each_color(f));
                look.effects.each_color(f);
            }
            Dress::Text(text) => text.color.iter_mut().for_each(&mut *f),
            Dress::Color(color) => f(color),
        });
    }

    /// Goes through everything its parts and their lines are filled with.
    pub fn each_fill(&mut self, f: &mut dyn FnMut(&mut Fill)) {
        self.each_dress(&mut |dress| {
            if let Dress::Look(look) = dress {
                look.fill.iter_mut().for_each(&mut *f);
                look.line.iter_mut().for_each(|line| f(&mut line.ink));
            }
        });
    }

    /// Goes through everything that says how text is written.
    pub fn each_text(&mut self, f: &mut dyn FnMut(&mut TextLook)) {
        self.each_dress(&mut |dress| {
            if let Dress::Text(text) = dress {
                f(text);
            }
        });
    }

    /// The pictures its parts are filled with.
    pub fn pictures(&self) -> Vec<PictureId> {
        let mut pictures = Vec::new();
        let mut note = |fill: &mut Fill| pictures.extend(fill.picture());
        self.clone().each_fill(&mut note);
        pictures
    }

    fn each_dress(&mut self, f: &mut Visit<'_>) {
        let Chart {
            title,
            groups,
            axes,
            legend,
            data_table,
            area,
            plot_area,
            plot_place: _,
            text,
            colors,
            blanks: _,
            hidden_cells: _,
            view: _,
            walls: Walls { floor, side, back },
            rounded_corners: _,
            date1904: _,
        } = self;
        for look in [area, plot_area, floor, side, back] {
            f(Dress::Look(look));
        }
        f(Dress::Text(text));
        colors.iter_mut().for_each(|color| f(Dress::Color(color)));
        title.iter_mut().for_each(|title| title.each_dress(f));
        groups.iter_mut().for_each(|group| group.each_dress(f));
        for axis in axes {
            f(Dress::Look(&mut axis.look));
            f(Dress::Text(&mut axis.text));
            let gridlines = axis.major_gridlines.iter_mut();
            for look in gridlines.chain(&mut axis.minor_gridlines) {
                f(Dress::Look(look));
            }
            let units = axis.units.iter_mut().filter_map(|u| u.label.as_mut());
            for title in axis.title.iter_mut().chain(units) {
                title.each_dress(f);
            }
        }
        if let Some(legend) = legend {
            f(Dress::Look(&mut legend.look));
            f(Dress::Text(&mut legend.text));
        }
        if let Some(table) = data_table {
            f(Dress::Look(&mut table.look));
            f(Dress::Text(&mut table.text));
        }
    }
}

fn each_run(runs: &mut [Run], f: &mut Visit<'_>) {
    runs.iter_mut()
        .for_each(|run| f(Dress::Text(&mut run.look)));
}

impl Title {
    fn each_dress(&mut self, f: &mut Visit<'_>) {
        if let Words::Typed(runs) = &mut self.words {
            each_run(runs, f);
        }
        f(Dress::Look(&mut self.look));
        f(Dress::Text(&mut self.text));
    }
}

impl Marker {
    fn each_dress(&mut self, f: &mut Visit<'_>) {
        f(Dress::Look(&mut self.look));
    }
}

impl DataLabels {
    fn each_dress(&mut self, f: &mut Visit<'_>) {
        let mut label = |look: &mut LabelLook| {
            f(Dress::Look(&mut look.look));
            f(Dress::Text(&mut look.text));
        };
        label(&mut self.look);
        for point in self.points.values_mut() {
            point.look.iter_mut().for_each(&mut label);
        }
        for point in self.points.values_mut() {
            each_run(&mut point.words, f);
        }
        if let Some(lines) = &mut self.leader_lines {
            f(Dress::Look(lines));
        }
    }
}

impl Group {
    fn each_dress(&mut self, f: &mut Visit<'_>) {
        let mut lines: Vec<&mut Look> = Vec::new();
        match &mut self.kind {
            Kind::Bar(bars) => lines.extend(&mut bars.series_lines),
            Kind::Line(of) => {
                lines.extend(&mut of.drop_lines);
                lines.extend(&mut of.high_low_lines);
                if let Some(bars) = &mut of.up_down_bars {
                    lines.extend([&mut bars.up, &mut bars.down]);
                }
            }
            Kind::Area(areas) => lines.extend(&mut areas.drop_lines),
            Kind::PieOfPie(pie) => lines.extend(&mut pie.series_lines),
            Kind::Surface(surface) => lines.extend(&mut surface.bands),
            _ => {}
        }
        lines.into_iter().for_each(|look| f(Dress::Look(look)));
        self.labels
            .iter_mut()
            .for_each(|labels| labels.each_dress(f));
        for series in &mut self.series {
            f(Dress::Look(&mut series.look));
            series.marker.each_dress(f);
            if let Some(color) = &mut series.inverted {
                f(Dress::Color(color));
            }
            for point in series.points.values_mut() {
                f(Dress::Look(&mut point.look));
                point
                    .marker
                    .iter_mut()
                    .for_each(|marker| marker.each_dress(f));
            }
            series
                .labels
                .iter_mut()
                .for_each(|labels| labels.each_dress(f));
            for line in &mut series.trendlines {
                f(Dress::Look(&mut line.look));
                f(Dress::Text(&mut line.text));
            }
            for bars in &mut series.errors {
                f(Dress::Look(&mut bars.look));
            }
        }
    }
}
