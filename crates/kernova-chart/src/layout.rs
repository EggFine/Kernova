//! Laying a chart out: its titles and legend around the plot area, the
//! axes around the plot, and everything in it.

use crate::axes::{self, Rulers};
use crate::labels::Spot;
use crate::legend;
use crate::look::visible;
use crate::model::{Chart, LegendSide, Place, TextLook, Title, Words, no_line};
use crate::numerals::Numerals;
use crate::picture::{Ink, Mark, Part, Picture, kept};
use crate::plot;
use crate::solid;
use crate::taken::Taken;
use crate::text::{Block, Flush, Hand};
use kernova_drawing::canvas::Fonts;
use kernova_drawing::style::{Effects, Fill, Outline};
use kernova_drawing::{Color, Palette, Path, Rect, ThemeSlot};

/// What a chart is written with beside its own formatting.
pub struct Env<'a> {
    pub fonts: &'a dyn Fonts,
    pub numerals: &'a dyn Numerals,
    /// The theme's body font for Latin letters, and for Chinese.
    pub family: &'a str,
    pub east_asian: &'a str,
    pub phrases: &'a Phrases,
    /// The theme's colours, to choose text that can be read on them.
    pub palette: &'a Palette,
}

/// The words a chart puts in by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrases {
    pub chart_title: String,
    pub axis_title: String,
    /// `{}` is the series' number.
    pub series: String,
    /// The slice that stands for the second pie.
    pub other: String,
    /// `{}` is the series' name.
    pub linear: String,
    pub exponential: String,
    pub logarithmic: String,
    pub polynomial: String,
    pub power: String,
    /// The first `{}` is the number of points, the second the name.
    pub moving_average: String,
    /// What a waterfall's columns do.
    pub increase: String,
    pub decrease: String,
    pub total: String,
}

impl Phrases {
    pub fn chinese() -> Self {
        Phrases {
            chart_title: "图表标题".into(),
            axis_title: "坐标轴标题".into(),
            series: "系列{}".into(),
            other: "其他".into(),
            linear: "线性 ({})".into(),
            exponential: "指数 ({})".into(),
            logarithmic: "对数 ({})".into(),
            polynomial: "多项式 ({})".into(),
            power: "乘幂 ({})".into(),
            moving_average: "{} 期移动平均 ({})".into(),
            increase: "增加".into(),
            decrease: "减少".into(),
            total: "总计".into(),
        }
    }

    pub fn english() -> Self {
        Phrases {
            chart_title: "Chart Title".into(),
            axis_title: "Axis Title".into(),
            series: "Series{}".into(),
            other: "Other".into(),
            linear: "Linear ({})".into(),
            exponential: "Expon. ({})".into(),
            logarithmic: "Log. ({})".into(),
            polynomial: "Poly. ({})".into(),
            power: "Power ({})".into(),
            moving_average: "{} per. Mov. Avg. ({})".into(),
            increase: "Increase".into(),
            decrease: "Decrease".into(),
            total: "Total".into(),
        }
    }
}

/// How far the chart's parts keep from its edges and from each other, in
/// points.
pub(crate) const MARGIN: f32 = 9.0;
pub(crate) const GAP: f32 = 6.0;

/// A chart being laid out.
pub(crate) struct Layout<'a> {
    pub chart: &'a Chart,
    pub env: &'a Env<'a>,
    pub width: f32,
    pub height: f32,
    pub marks: Vec<Mark>,
    /// What labels keep clear of.
    pub taken: Taken,
    /// Where the title and the legend are.
    pub boxes: Vec<(Part, Rect)>,
    /// Where each point is.
    pub spots: Vec<Spot>,
}

impl Chart {
    /// Lays the chart out at a size in points.
    pub fn lay_out(&self, width: f32, height: f32, env: &Env) -> Picture {
        if self
            .groups
            .iter()
            .any(|group| group.series.len() > 1 && group.kind.shows_one())
        {
            let mut shown = self.clone();
            for group in &mut shown.groups {
                if group.kind.shows_one() {
                    group.series.truncate(1);
                }
            }
            return shown.lay_out(width, height, env);
        }
        let size = |length: f32| {
            if length.is_finite() {
                length.clamp(0.0, 20_000.0)
            } else {
                0.0
            }
        };
        let mut layout = Layout {
            chart: self,
            env,
            width: size(width),
            height: size(height),
            marks: Vec::new(),
            taken: Taken::default(),
            boxes: Vec::new(),
            spots: Vec::new(),
        };
        let plot = layout.run();
        Picture {
            width: layout.width,
            height: layout.height,
            marks: layout.marks,
            plot,
            boxes: layout.boxes,
            spots: layout.spots,
        }
    }
}

impl<'a> Layout<'a> {
    fn run(&mut self) -> Rect {
        let chart = self.chart;
        let whole = Rect::new(0.0, 0.0, self.width, self.height);
        let line = chart.area.line.clone().unwrap_or_else(no_line);
        let line_width = kernova_drawing::style::points(line.width).max(0.0);
        let edge = Rect::new(
            line_width / 2.0,
            line_width / 2.0,
            (self.width - line_width).max(0.0),
            (self.height - line_width).max(0.0),
        );
        let path = if chart.rounded_corners {
            Path::round_rect(edge, [8.0; 4])
        } else {
            Path::rect(edge)
        };
        let paper = Fill::Solid(Color::theme(ThemeSlot::Background1));
        self.shape(
            Part::Area,
            path,
            chart.area.fill.clone().unwrap_or(paper),
            visible(line),
            chart.area.effects.clone(),
        );
        if self.width < 12.0 || self.height < 12.0 {
            return whole;
        }

        // What is around the plot area takes its room first; it is drawn
        // last, over everything.
        let mut over = Vec::new();
        let margin = MARGIN.min(self.width.min(self.height) * 0.06);
        let mut room = whole.grow(-margin);
        if let Some(title) = &chart.title {
            self.chart_title(title, &mut room, &mut over);
        }
        let mut rulers = Rulers::of(self);
        solid::settle(self, &mut rulers, room);
        if let Some(wanted) = &chart.legend {
            let entries = legend::entries(self, &rulers, wanted);
            let at = legend::place(self, wanted, entries, &mut room, &mut over);
            self.boxes.extend(at.map(|at| (Part::Legend, at)));
        }

        let plot = if rulers.is_empty() {
            let plot = self.set_place(chart.plot_place, room);
            self.plot_background(plot);
            plot::draw(self, &rulers, plot);
            plot
        } else if let Some(group) = solid::leader(chart) {
            solid::draw(self, rulers, group, room)
        } else {
            axes::draw(self, rulers, room)
        };
        self.marks.append(&mut over);
        plot
    }

    /// A rectangle moved to where it was put by hand.
    pub fn set_place(&self, place: Option<Place>, own: Rect) -> Rect {
        let Some(place) = place else {
            return own;
        };
        let at = |share: Option<f32>, whole: f32, own: f32| match share {
            Some(share) if place.moved => own + share * whole,
            Some(share) => share * whole,
            None => own,
        };
        let length = |share: Option<f32>, whole: f32, own: f32| match share {
            Some(share) if share > 0.0 => share * whole,
            _ => own,
        };
        Rect::new(
            at(place.x, self.width, own.x),
            at(place.y, self.height, own.y),
            length(place.width, self.width, own.width),
            length(place.height, self.height, own.height),
        )
    }

    /// What is behind the plot, where that is one colour.
    pub fn paper(&self) -> Option<Fill> {
        let paper = Fill::Solid(Color::theme(ThemeSlot::Background1));
        let own = self
            .chart
            .plot_area
            .fill
            .clone()
            .filter(|fill| !fill.is_none());
        let fill = own
            .or_else(|| self.chart.area.fill.clone())
            .unwrap_or(paper);
        (fill.color().is_some() && fill.is_opaque()).then_some(fill)
    }

    pub fn plot_background(&mut self, plot: Rect) {
        let look = &self.chart.plot_area;
        self.shape(
            Part::PlotArea,
            Path::rect(plot),
            look.fill.clone().unwrap_or_default(),
            look.line.clone().and_then(visible),
            look.effects.clone(),
        );
    }

    fn chart_title(&mut self, title: &Title, room: &mut Rect, over: &mut Vec<Mark>) {
        let text = title.text.over(&bold(&self.chart.text));
        let size = self.chart.text.size.unwrap_or(10.0) * 1.2 * 1.5;
        let auto = || {
            let mut series = self.chart.series();
            match (series.next(), series.next()) {
                (Some((_, only)), None) if !only.name.text.is_empty() => only.name.text.clone(),
                _ => self.env.phrases.chart_title.clone(),
            }
        };
        let block = self.title_block(title, &text, size, room.width, auto);
        let look = &title.look;
        let own = Rect::new(
            self.width / 2.0 - block.width / 2.0,
            room.y,
            block.width,
            block.height,
        );
        let at = self.set_place(
            title.place.map(|place| Place {
                width: None,
                height: None,
                ..place
            }),
            own,
        );
        self.boxes.push((Part::Title, at));
        push_look(over, Part::Title, at.grow(3.0), look);
        let height = block.height;
        block.place_at(Part::Title, at.x, at.y, Flush::Center, over);
        if !title.overlay {
            let taken = (height + GAP).min(room.height);
            room.y += taken;
            room.height -= taken;
        }
    }

    /// A title's words, laid out.
    pub fn title_block(
        &self,
        title: &Title,
        text: &TextLook,
        size: f32,
        room: f32,
        auto: impl FnOnce() -> String,
    ) -> Block {
        let fonts = (self.env.family, self.env.east_asian);
        let color = Color::theme(ThemeSlot::Text1);
        let words = match &title.words {
            Words::Typed(runs) => {
                return Block::of_runs(runs, text, fonts, size, color, room, self.env.fonts);
            }
            Words::Auto => auto(),
            Words::Linked { text, .. } => text.clone(),
        };
        let hand = Hand::new(text, fonts, size, color);
        Block::of(&words, &hand, room, self.env.fonts)
    }

    /// How text in `look` is written, on this chart.
    pub fn hand(&self, look: &TextLook) -> Hand {
        Hand::new(
            &look.over(&self.chart.text),
            (self.env.family, self.env.east_asian),
            10.0,
            Color::theme(ThemeSlot::Text1),
        )
    }

    pub fn shape(
        &mut self,
        part: Part,
        path: Path,
        fill: Fill,
        line: Option<Outline>,
        effects: Effects,
    ) {
        push_shape(&mut self.marks, part, path, fill, line, effects);
    }

    /// The name of the `number`th series, or one made up for it.
    pub fn series_name(&self, name: &str, number: usize) -> String {
        if name.is_empty() {
            self.env
                .phrases
                .series
                .replacen("{}", &(number + 1).to_string(), 1)
        } else {
            name.to_owned()
        }
    }
}

fn bold(text: &TextLook) -> TextLook {
    TextLook {
        size: None,
        bold: Some(text.bold.unwrap_or(true)),
        ..text.clone()
    }
}

pub(crate) fn push_shape(
    marks: &mut Vec<Mark>,
    part: Part,
    path: Path,
    fill: Fill,
    line: Option<Outline>,
    effects: Effects,
) {
    if path.is_empty() || (matches!(fill, Fill::None) && line.is_none()) {
        return;
    }
    marks.push(Mark {
        part,
        ink: Ink::Shape {
            path,
            fill,
            line,
            effects: kept(effects),
            whole: None,
            shade: 0.0,
        },
        clip: None,
    });
}

/// The fill and line behind a title or a legend, where it has them.
pub(crate) fn push_look(marks: &mut Vec<Mark>, part: Part, at: Rect, look: &crate::model::Look) {
    push_shape(
        marks,
        part,
        Path::rect(at),
        look.fill.clone().unwrap_or_default(),
        look.line.clone().and_then(visible),
        look.effects.clone(),
    );
}

/// The sides of a legend that is above or below the plot, rather than
/// beside it.
pub(crate) fn is_flat(side: LegendSide) -> bool {
    matches!(side, LegendSide::Top | LegendSide::Bottom)
}
