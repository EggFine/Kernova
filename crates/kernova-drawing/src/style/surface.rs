//! What fills, outlines and effects can say of themselves: their colours and
//! pictures, what text on them is read against, and whether they are sound.

use super::{
    Cap, Compound, Dash, Effects, Fill, Gradient, GradientShape, Insets, Join, LineEnd, Outline,
    PatternFill, PictureColors, PictureFill, PictureId, PictureMode, Recolor, Stop,
};
use crate::color::Rgba;
use crate::draw::color_at;
use kernova_theme::{Color, Palette, Share};

/// The most colours a gradient may have, as PowerPoint's 渐变光圈 allows.
pub const MAX_STOPS: usize = 10;
/// The most dashes a line may have before they start again.
const MAX_DASHES: usize = 64;
/// How far a shadow, a glow or a soft edge may reach, in EMU: more than
/// Office's 500 points.
const MAX_REACH: i64 = 12_700 * 2_000;

impl From<Option<Color>> for Fill {
    /// A colour, or no fill.
    fn from(color: Option<Color>) -> Self {
        color.map_or(Fill::None, Fill::Solid)
    }
}

impl From<Gradient> for Fill {
    fn from(gradient: Gradient) -> Self {
        Fill::Gradient(gradient)
    }
}

impl From<PatternFill> for Fill {
    fn from(pattern: PatternFill) -> Self {
        Fill::Pattern(pattern)
    }
}

impl From<PictureFill> for Fill {
    fn from(picture: PictureFill) -> Self {
        Fill::Picture(Box::new(picture))
    }
}

impl Fill {
    pub fn is_none(&self) -> bool {
        *self == Fill::None
    }

    /// Its colour, if that is all it is.
    pub fn color(&self) -> Option<Color> {
        match self {
            Fill::Solid(color) => Some(*color),
            _ => None,
        }
    }

    /// The picture it shows, if it is one.
    pub fn picture(&self) -> Option<PictureId> {
        match self {
            Fill::Picture(picture) => Some(picture.picture),
            _ => None,
        }
    }

    /// Whether nothing behind it shows through; a picture may let it.
    pub fn is_opaque(&self) -> bool {
        let opaque = |color: &Color| color.alpha() >= Share::ALL;
        match self {
            Fill::None | Fill::Picture(_) => false,
            Fill::Solid(color) => opaque(color),
            Fill::Gradient(gradient) => gradient.stops.iter().all(|stop| opaque(&stop.color)),
            Fill::Pattern(pattern) => opaque(&pattern.ink) && opaque(&pattern.paper),
        }
    }

    /// Goes through its colours.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        match self {
            Fill::None => {}
            Fill::Picture(picture) => picture.colors.each_color(f),
            Fill::Solid(color) => f(color),
            Fill::Gradient(gradient) => {
                gradient
                    .stops
                    .iter_mut()
                    .for_each(|stop| f(&mut stop.color));
            }
            Fill::Pattern(pattern) => {
                f(&mut pattern.ink);
                f(&mut pattern.paper);
            }
        }
    }

    /// The one colour that stands for it on a page of the colour `page`:
    /// its own, a gradient's middle, a pattern's two mixed. It is what text
    /// written on it is read against, and what a thumbnail too small for
    /// the rest shows. `None` for no fill and for a picture.
    pub fn ground(&self, page: Color, palette: &Palette) -> Option<Color> {
        let look = |color: Color| Rgba::of(color, palette);
        let color = match self {
            Fill::None | Fill::Picture(_) => return None,
            Fill::Solid(color) => look(*color),
            Fill::Gradient(gradient) => {
                let stops = gradient.stops.iter();
                let mut stops: Vec<_> = stops.map(|stop| (stop.at, look(stop.color))).collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                color_at(&stops, 0.5)
            }
            Fill::Pattern(pattern) => {
                let dots = (0..64).filter(|dot| pattern.pattern.inked(dot % 8, dot / 8));
                look(pattern.paper).mix(look(pattern.ink), dots.count() as f32 / 64.0)
            }
        };
        let share = f32::from(color.a) / 255.0;
        let seen = Rgba { a: 255, ..color };
        let mixed = look(page).mix(seen, share);
        Some(Color::rgb(mixed.r, mixed.g, mixed.b))
    }

    /// Whether every number in it is one that can be drawn, and a
    /// gradient's colours are in their order.
    pub fn is_sound(&self) -> bool {
        match self {
            Fill::None | Fill::Solid(_) | Fill::Pattern(_) => true,
            Fill::Gradient(gradient) => gradient.is_sound(),
            Fill::Picture(picture) => {
                let numbers = match picture.mode {
                    PictureMode::Stretch { into } => into.is_sound(),
                    PictureMode::Tile {
                        scale_x, scale_y, ..
                    } => [scale_x, scale_y].iter().all(|v| v.is_finite() && *v > 0.0),
                };
                let crop = &picture.crop;
                numbers
                    && crop.is_sound()
                    && crop.left + crop.right < 1.0
                    && crop.top + crop.bottom < 1.0
                    && (0.0..=1.0).contains(&picture.alpha)
                    && picture.colors.is_sound()
            }
        }
    }

    /// Makes [`Fill::is_sound`] true, changing as little as it can.
    pub fn repair(&mut self) {
        if self.is_sound() {
            return;
        }
        match self {
            Fill::Gradient(gradient) => gradient.repair(),
            Fill::Picture(picture) => {
                picture.colors.repair();
                **picture = PictureFill {
                    alpha: within(picture.alpha, 0.0, 1.0),
                    colors: picture.colors,
                    turns: picture.turns,
                    ..picture.picture.into()
                };
            }
            _ => {}
        }
    }
}

/// A number brought between two others; one that is none is the upper.
pub(crate) fn within(number: f32, low: f32, high: f32) -> f32 {
    match number.is_finite() {
        true => number.clamp(low, high),
        false => high,
    }
}

impl PictureColors {
    /// Goes through its colours.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        if let Some(Recolor::Duotone { dark, light }) = &mut self.recolor {
            f(dark);
            f(light);
        }
    }

    /// Whether every number in it is one that can be drawn.
    pub fn is_sound(&self) -> bool {
        let share = -1.0..=1.0;
        share.contains(&self.brightness)
            && share.contains(&self.contrast)
            && match self.recolor {
                Some(Recolor::BlackAndWhite { threshold }) => (0.0..=1.0).contains(&threshold),
                _ => true,
            }
    }

    /// Makes [`PictureColors::is_sound`] true, changing as little as it can.
    pub fn repair(&mut self) {
        for share in [&mut self.brightness, &mut self.contrast] {
            *share = match share.is_finite() {
                true => share.clamp(-1.0, 1.0),
                false => 0.0,
            };
        }
        if let Some(Recolor::BlackAndWhite { threshold }) = &mut self.recolor {
            *threshold = within(*threshold, 0.0, 1.0);
        }
    }
}

impl Insets {
    fn is_sound(&self) -> bool {
        // Ten times the shape is as far as Office lets them go.
        let sides = [self.left, self.top, self.right, self.bottom];
        sides
            .iter()
            .all(|side| side.is_finite() && side.abs() <= 10.0)
    }
}

impl Gradient {
    /// The colour at a place from 0 to 1, between the stops either side,
    /// as they look now.
    pub fn color_at(&self, at: f32) -> Color {
        let looks = |color: Color| Rgba {
            a: 255,
            ..Rgba::rgb(color.r, color.g, color.b)
        };
        let stops: Vec<(f32, Rgba)> = self.stops.iter().map(|s| (s.at, looks(s.color))).collect();
        let color = color_at(&stops, at);
        Color::rgb(color.r, color.g, color.b)
    }

    /// The same colours straight across in the direction `angle`.
    pub fn along(self, angle: f32) -> Self {
        let shape = GradientShape::Linear {
            angle,
            scaled: false,
        };
        Gradient { shape, ..self }
    }

    /// Its direction, if it goes straight across.
    pub fn angle(&self) -> Option<f32> {
        match self.shape {
            GradientShape::Linear { angle, .. } => Some(angle),
            _ => None,
        }
    }

    fn is_sound(&self) -> bool {
        let places = |stop: &Stop| (0.0..=1.0).contains(&stop.at);
        (2..=MAX_STOPS).contains(&self.stops.len())
            && self.stops.iter().all(places)
            && self.stops.is_sorted_by(|a, b| a.at <= b.at)
            && match self.shape {
                GradientShape::Linear { angle, .. } => angle.is_finite(),
                GradientShape::Circle { focus }
                | GradientShape::Rectangle { focus }
                | GradientShape::Path { focus } => focus.is_sound(),
            }
    }

    fn repair(&mut self) {
        self.stops.retain(|stop| stop.at.is_finite());
        for stop in &mut self.stops {
            stop.at = stop.at.clamp(0.0, 1.0);
        }
        self.stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        self.stops.truncate(MAX_STOPS);
        match self.stops[..] {
            [] => self.stops = Gradient::linear(Color::WHITE, Color::BLACK, 0.0).stops,
            [only] => self.stops = vec![Stop { at: 0.0, ..only }, Stop { at: 1.0, ..only }],
            _ => {}
        }
        match &mut self.shape {
            GradientShape::Linear { angle, .. } => {
                *angle = if angle.is_finite() {
                    angle.rem_euclid(360.0)
                } else {
                    0.0
                };
            }
            GradientShape::Circle { focus }
            | GradientShape::Rectangle { focus }
            | GradientShape::Path { focus } => {
                if !focus.is_sound() {
                    *focus = Insets::point(0.5, 0.5);
                }
            }
        }
    }
}

impl LineEnd {
    /// Whether it is of the usual size.
    pub fn is_plain(&self) -> bool {
        *self == LineEnd::from(self.kind)
    }
}

impl Outline {
    /// Goes through its colours.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        self.ink.each_color(f);
    }

    /// Whether every number in it is one that can be drawn.
    pub fn is_sound(&self) -> bool {
        let good = |v: f32| v.is_finite() && (0.0..=1000.0).contains(&v);
        self.ink.is_sound()
            && self.width >= 0
            && match &self.dash {
                Dash::Custom(pairs) => {
                    (1..=MAX_DASHES).contains(&pairs.len())
                        && pairs.iter().all(|(dash, gap)| good(*dash) && good(*gap))
                }
                _ => true,
            }
            && match self.join {
                Join::Miter(limit) => good(limit),
                Join::Round | Join::Bevel => true,
            }
    }

    /// Makes [`Outline::is_sound`] true, changing as little as it can.
    pub fn repair(&mut self) {
        if self.is_sound() {
            return;
        }
        self.ink.repair();
        self.width = self.width.max(0);
        let plain = Outline {
            ink: Fill::None,
            ..self.clone()
        };
        if !plain.is_sound() {
            self.dash = Dash::Solid;
            self.join = Join::default();
        }
    }

    /// Its colour, if it is of one.
    pub fn color(&self) -> Option<Color> {
        self.ink.color()
    }

    /// Whether it has nothing but a colour, a width, one of the preset
    /// dashes and ends of the usual size.
    pub fn is_plain(&self) -> bool {
        self.color().is_some()
            && !matches!(self.dash, Dash::Custom(_))
            && self.compound == Compound::default()
            && self.cap == Cap::default()
            && self.join == Join::default()
            && self.head.is_plain()
            && self.tail.is_plain()
    }
}

impl Effects {
    /// Goes through its colours.
    pub fn each_color(&mut self, f: &mut dyn FnMut(&mut Color)) {
        if let Some(shadow) = &mut self.shadow {
            f(&mut shadow.color);
        }
        if let Some(shadow) = &mut self.inner_shadow {
            f(&mut shadow.color);
        }
        if let Some(glow) = &mut self.glow {
            f(&mut glow.color);
        }
    }

    /// Whether every number in them is one that can be drawn.
    pub fn is_sound(&self) -> bool {
        let mut mended = self.clone();
        mended.repair();
        mended == *self
    }

    /// Makes [`Effects::is_sound`] true: what cannot be drawn goes.
    pub fn repair(&mut self) {
        let reaches = |lengths: &[i64]| lengths.iter().all(|v| (0..=MAX_REACH).contains(v));
        let good = |numbers: &[f32]| numbers.iter().all(|v| v.is_finite() && v.abs() <= 1000.0);
        let share = |v: f32| (0.0..=1.0).contains(&v);
        self.shadow = self.shadow.take().filter(|shadow| {
            reaches(&[shadow.blur, shadow.distance])
                && good(&[
                    shadow.direction,
                    shadow.scale_x,
                    shadow.scale_y,
                    shadow.skew_x,
                    shadow.skew_y,
                ])
        });
        self.inner_shadow = self
            .inner_shadow
            .take()
            .filter(|shadow| reaches(&[shadow.blur, shadow.distance]) && good(&[shadow.direction]));
        self.glow = self.glow.take().filter(|glow| reaches(&[glow.radius]));
        self.soft_edge = self.soft_edge.take().filter(|edge| reaches(&[*edge]));
        self.reflection = self.reflection.take().filter(|image| {
            reaches(&[image.blur, image.distance])
                && share(image.start_alpha)
                && share(image.end_alpha)
                && share(image.end)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::*;
    use kernova_theme::ThemeSlot;

    fn saved(value: &impl serde::Serialize) -> String {
        serde_json::to_string(value).unwrap()
    }

    #[test]
    fn plain_styles_are_saved_as_they_always_were() {
        let blue = Color::rgb(0x44, 0x72, 0xC4);
        assert_eq!(saved(&Fill::Solid(blue)), r##""#4472C4""##);
        let line = Outline {
            dash: Dash::Dash,
            tail: LineEndKind::Triangle.into(),
            ..Outline::new(blue, 12_700)
        };
        let old = r##"{"color":"#4472C4","width":12700,"dash":"dash","tail":"triangle"}"##;
        assert_eq!(saved(&line), old);
        assert_eq!(serde_json::from_str::<Outline>(old).unwrap(), line);
        assert!(line.is_plain());
        let theme = Fill::Solid(Color::theme(ThemeSlot::Accent2));
        assert_eq!(saved(&theme), r#"{"theme":"accent2"}"#);
    }

    #[test]
    fn every_style_reads_back() {
        let accent = Color::theme(ThemeSlot::Accent1);
        let see_through = Color::BLACK.with_alpha(Share::of(0.5));
        let mut round = Gradient::linear(accent, see_through, 0.0);
        round.shape = GradientShape::Circle {
            focus: Insets::point(0.5, 0.5),
        };
        let pattern = PatternFill {
            pattern: Pattern::WideUpDiagonal,
            ink: accent,
            paper: Color::WHITE,
        };
        let tiled = PictureFill {
            mode: PictureMode::tiled(),
            alpha: 0.5,
            ..PictureId(7).into()
        };
        let fills: [Fill; 7] = [
            Fill::None,
            see_through.into(),
            Gradient::linear(accent, Color::WHITE, 45.0).into(),
            round.into(),
            pattern.into(),
            PictureFill::from(PictureId(3)).into(),
            tiled.into(),
        ];
        for fill in fills {
            let back: Fill = serde_json::from_str(&saved(&fill)).unwrap();
            assert_eq!(back, fill, "{}", saved(&fill));
            assert!(fill.is_sound());
            let line = Outline {
                head: LineEnd {
                    width: EndSize::Large,
                    ..LineEndKind::Oval.into()
                },
                compound: Compound::Double,
                join: Join::Round,
                dash: Dash::Custom(vec![(2.0, 1.0)]),
                ..Outline::new(fill, 25_400)
            };
            assert!(!line.is_plain());
            assert_eq!(
                serde_json::from_str::<Outline>(&saved(&line)).unwrap(),
                line
            );
        }
        assert_eq!(saved(&Fill::None), r#""none""#);
        let picture = Fill::from(PictureFill::from(PictureId(3)));
        assert_eq!(saved(&picture), r#"{"picture":{"image":3}}"#);
        for wrong in ["{}", "3", r#""red""#, r#"{"gradient":3}"#] {
            assert!(serde_json::from_str::<Fill>(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn text_is_read_against_what_the_fill_looks_like() {
        let palette = Palette::default();
        let ground = |fill: Fill| fill.ground(Color::WHITE, &palette).map(Color::to_hex);
        let accent = Color::theme(ThemeSlot::Accent1);
        assert_eq!(ground(accent.into()).unwrap(), "4472C4");
        let faint = Color::BLACK.with_alpha(Share::of(0.2));
        assert_eq!(ground(faint.into()).unwrap(), "CCCCCC");
        let gradient = Gradient::linear(Color::BLACK, Color::rgb(200, 100, 0), 90.0);
        assert_eq!(ground(gradient.into()).unwrap(), "643200");
        let gradient = Gradient::linear(Color::BLACK, Color::rgb(200, 100, 0), 0.0);
        let at = [-1.0, 0.5, 2.0].map(|at| gradient.color_at(at).to_hex());
        assert_eq!(at, ["000000", "643200", "C86400"]);
        let half = PatternFill {
            pattern: Pattern::Percent50,
            ink: Color::BLACK,
            paper: Color::WHITE,
        };
        assert_eq!(ground(half.into()).unwrap(), "808080");
        assert_eq!(ground(Fill::None), None);
        assert_eq!(ground(PictureFill::from(PictureId(1)).into()), None);
    }

    #[test]
    fn what_cannot_be_drawn_is_mended() {
        let stop = |at: f32| Stop {
            at,
            color: Color::BLACK,
        };
        let gradient = |stops: Vec<Stop>, angle: f32| {
            Fill::Gradient(Gradient {
                stops,
                shape: GradientShape::Linear {
                    angle,
                    scaled: false,
                },
                turns: true,
            })
        };
        let picture = |crop: Insets, alpha: f32| {
            Fill::from(PictureFill {
                crop,
                alpha,
                ..PictureId(1).into()
            })
        };
        let wide = Insets {
            left: 0.6,
            right: 0.6,
            ..Insets::default()
        };
        for mut fill in [
            gradient(Vec::new(), 0.0),
            gradient(vec![stop(0.3)], 0.0),
            gradient(vec![stop(1.0), stop(0.0)], 0.0),
            gradient(vec![stop(-1.0), stop(f32::NAN), stop(3.0)], 0.0),
            gradient(vec![stop(0.0); 12], f32::INFINITY),
            picture(wide, 1.0),
            picture(Insets::default(), f32::NAN),
        ] {
            assert!(!fill.is_sound(), "{fill:?}");
            fill.repair();
            assert!(fill.is_sound(), "{fill:?}");
        }

        let mut line = Outline {
            dash: Dash::Custom(Vec::new()),
            ..Outline::new(Color::BLACK, -5)
        };
        assert!(!line.is_sound());
        line.repair();
        assert_eq!(line, Outline::new(Color::BLACK, 0));

        let mut effects = Effects {
            shadow: Some(Shadow {
                scale_x: f32::NAN,
                ..Shadow::default()
            }),
            reflection: Some(Reflection::default()),
            ..Effects::default()
        };
        assert!(!effects.is_sound());
        effects.repair();
        assert!(effects.is_sound() && effects.shadow.is_none() && effects.reflection.is_some());
    }
}
