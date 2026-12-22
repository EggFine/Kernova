//! Shape geometries: what a shape looks like at a size, worked out from
//! formulas.
//!
//! A [`Definition`] is a list of named values, each an expression over the
//! shape's width and height, its adjustments and the values before it;
//! and the paths, text area, connection sites and handles those values
//! place. Definitions come from Kernova's own preset shapes
//! ([`crate::presets`]) and from custom geometries in files
//! ([`crate::custom`]).

use crate::affine::Affine;
use crate::formula::{Expr, FormulaError, Names, Reader};
use crate::path::{Path, Rect};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How a path is filled, as DrawingML shades parts of a shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shade {
    /// Not at all: lines drawn over the shape.
    None,
    /// With the shape's fill.
    #[default]
    Normal,
    Lighten,
    LightenLess,
    Darken,
    DarkenLess,
    /// Lighter by so many percent, darker below zero: the sides of bodies,
    /// which files do not say.
    Percent(i8),
}

/// One path of a shape: its parts are drawn one after another, each filled
/// and then stroked.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapePath {
    pub path: Path,
    pub shade: Shade,
    /// Whether the shape's outline is drawn along it.
    pub outlined: bool,
}

/// Where a connector can be glued to a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub x: f32,
    pub y: f32,
    /// The direction a connector leaves in, in degrees clockwise from the
    /// right.
    pub angle: f32,
}

/// A yellow handle, which changes adjustments when it is dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub x: f32,
    pub y: f32,
}

/// What a geometry draws at a size, in points from the shape's top left
/// corner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub paths: Vec<ShapePath>,
    /// Where text goes, before the text body's insets.
    pub text: Rect,
    pub sites: Vec<Site>,
}

impl Drawn {
    /// Whether nothing of the shape is filled: a line or a connector.
    pub fn is_line(&self) -> bool {
        self.paths.iter().all(|path| path.shade == Shade::None)
    }

    /// The smallest rectangle around all paths.
    pub fn bounds(&self) -> Option<Rect> {
        self.paths
            .iter()
            .filter_map(|path| path.path.bounds())
            .reduce(Rect::union)
    }
}

/// An adjustment of a shape: its name, and the value to give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adjusted {
    pub name: String,
    pub value: i32,
}

#[derive(Clone, Debug)]
enum TextArea {
    Whole,
    /// Around what the shape draws.
    Bounds,
    At(Box<[Expr; 4]>),
}

#[derive(Clone, Debug)]
pub(crate) struct SiteAt {
    pub(crate) angle: Expr,
    pub(crate) x: Expr,
    pub(crate) y: Expr,
}

/// A handle's place, and the adjustments that move it with their ranges.
#[derive(Clone, Debug)]
pub(crate) struct HandleAt {
    pub(crate) x: Expr,
    pub(crate) y: Expr,
    pub(crate) moves: Vec<(usize, Expr, Expr)>,
}

#[derive(Clone, Debug)]
pub(crate) enum Command {
    Move([Expr; 2]),
    Line([Expr; 2]),
    Quadratic([Expr; 4]),
    Cubic([Expr; 6]),
    /// Radii, start angle and sweep, in degrees, from where the path is.
    /// The angles are those seen from the ellipse's middle.
    Arc([Expr; 4]),
    Close,
    Rectangle([Expr; 4]),
    /// Middle and radii.
    Ellipse([Expr; 4]),
    /// Points, middle, outer and inner radii, and the first point's angle.
    Star(Box<[Expr; 8]>),
    /// Teeth, middle, radii at the teeth's feet, their height, how much
    /// their sides lean, half the angle of a foot, and the first tooth's
    /// angle.
    Gear(Box<[Expr; 9]>),
}

#[derive(Clone, Debug)]
pub(crate) struct PathAt {
    pub(crate) shade: Shade,
    pub(crate) outlined: bool,
    /// The size of the coordinates the path is in, when not the shape's.
    pub(crate) size: Option<(f64, f64)>,
    pub(crate) commands: Vec<Command>,
}

/// A geometry's formulas, ready to work out.
#[derive(Clone, Debug)]
pub struct Definition {
    /// Each adjustment's name and default.
    pub(crate) adjustments: Vec<(String, i32)>,
    pub(crate) guides: Vec<Expr>,
    text: TextArea,
    pub(crate) sites: Vec<SiteAt>,
    pub(crate) handles: Vec<HandleAt>,
    pub(crate) paths: Vec<PathAt>,
    /// How many units of the formulas make a point: 1 for presets, whose
    /// formulas fit any unit; EMU for custom shapes.
    pub(crate) unit: f64,
}

impl Definition {
    pub(crate) fn new(unit: f64) -> Self {
        Definition {
            adjustments: Vec::new(),
            guides: Vec::new(),
            text: TextArea::Whole,
            sites: Vec::new(),
            handles: Vec::new(),
            paths: Vec::new(),
            unit,
        }
    }

    pub(crate) fn set_text(&mut self, sides: [Expr; 4]) {
        self.text = TextArea::At(Box::new(sides));
    }

    /// The adjustments the shape has, with their defaults.
    pub fn adjustments(&self) -> impl Iterator<Item = (&str, i32)> {
        self.adjustments
            .iter()
            .map(|(name, value)| (name.as_str(), *value))
    }

    /// Every value of the shape `width` by `height` points large. `adjusted`
    /// gives an adjustment's value where it has one of its own.
    fn values(&self, width: f32, height: f32, adjusted: &[f64]) -> Vec<f64> {
        let clean = |length: f32| {
            if length.is_finite() {
                f64::from(length.max(0.0)) * self.unit
            } else {
                0.0
            }
        };
        let mut values = Vec::with_capacity(2 + adjusted.len() + self.guides.len());
        values.push(clean(width));
        values.push(clean(height));
        values.extend_from_slice(adjusted);
        for guide in &self.guides {
            let value = guide.evaluate(&values);
            values.push(value);
        }
        values
    }

    /// The adjustments' values: the given ones by name, defaults for the
    /// rest.
    fn adjusted<'a>(&self, given: impl IntoIterator<Item = (&'a str, i32)>) -> Vec<f64> {
        let mut values: Vec<f64> = self
            .adjustments
            .iter()
            .map(|(_, value)| f64::from(*value))
            .collect();
        for (name, value) in given {
            // PowerPoint takes `adj` and `adj1` for each other in shapes
            // with one adjustment.
            let at = self
                .adjustments
                .iter()
                .position(|(known, _)| known == name)
                .or_else(|| {
                    let alike = matches!(name, "adj" | "adj1");
                    let first = self.adjustments.first()?;
                    (alike && matches!(first.0.as_str(), "adj" | "adj1")).then_some(0)
                });
            if let Some(at) = at {
                values[at] = f64::from(value);
            }
        }
        values
    }

    /// Works the shape out at a size in points.
    pub fn draw<'a>(
        &self,
        width: f32,
        height: f32,
        adjustments: impl IntoIterator<Item = (&'a str, i32)>,
    ) -> Drawn {
        let values = self.values(width, height, &self.adjusted(adjustments));
        let points = |value: f64| (value / self.unit) as f32;
        let paths: Vec<ShapePath> = self
            .paths
            .iter()
            .map(|path| ShapePath {
                path: path.draw(&values, self.unit, width, height),
                shade: path.shade,
                outlined: path.outlined,
            })
            .filter(|path| path.path.is_sound())
            .collect();
        let whole = Rect::new(0.0, 0.0, width.max(0.0), height.max(0.0));
        let mut drawn = Drawn {
            paths,
            text: whole,
            sites: self
                .sites
                .iter()
                .map(|site| Site {
                    x: points(site.x.evaluate(&values)),
                    y: points(site.y.evaluate(&values)),
                    angle: site.angle.evaluate(&values).rem_euclid(360.0) as f32,
                })
                .collect(),
        };
        drawn.text = match &self.text {
            TextArea::Whole => whole,
            TextArea::Bounds => drawn.bounds().unwrap_or(whole),
            TextArea::At(sides) => {
                let [l, t, r, b] = [0, 1, 2, 3].map(|i| points(sides[i].evaluate(&values)));
                Rect::new(l, t, (r - l).max(0.0), (b - t).max(0.0))
            }
        };
        drawn
    }

    /// Where the shape's yellow handles are, in points.
    pub fn handles<'a>(
        &self,
        width: f32,
        height: f32,
        adjustments: impl IntoIterator<Item = (&'a str, i32)>,
    ) -> Vec<Handle> {
        let values = self.values(width, height, &self.adjusted(adjustments));
        self.handles
            .iter()
            .map(|handle| Handle {
                x: (handle.x.evaluate(&values) / self.unit) as f32,
                y: (handle.y.evaluate(&values) / self.unit) as f32,
            })
            .collect()
    }

    /// The adjustments that bring handle `index` as near as it can get to
    /// `(x, y)`: every adjustment with its new value, the handle's own
    /// changed.
    pub fn drag_handle<'a>(
        &self,
        width: f32,
        height: f32,
        adjustments: impl IntoIterator<Item = (&'a str, i32)>,
        index: usize,
        (x, y): (f32, f32),
    ) -> Vec<Adjusted> {
        let mut adjusted = self.adjusted(adjustments);
        if let Some(handle) = self.handles.get(index) {
            let target = (f64::from(x) * self.unit, f64::from(y) * self.unit);
            // Two adjustments of one handle each settle in turn: moving one
            // rarely moves what the other should be, but it can.
            let rounds = if handle.moves.len() > 1 { 4 } else { 1 };
            for _ in 0..rounds {
                for (at, low, high) in &handle.moves {
                    let values = self.values(width, height, &adjusted);
                    let (low, high) = (low.evaluate(&values), high.evaluate(&values));
                    let mut far = |value: f64| {
                        adjusted[*at] = value;
                        let values = self.values(width, height, &adjusted);
                        let dx = handle.x.evaluate(&values) - target.0;
                        let dy = handle.y.evaluate(&values) - target.1;
                        dx * dx + dy * dy
                    };
                    let now = values[2 + at];
                    let best = nearest(&mut far, low, high.max(low), now);
                    adjusted[*at] = best.round();
                }
            }
        }
        self.adjustments
            .iter()
            .zip(adjusted)
            .map(|((name, _), value)| Adjusted {
                name: name.clone(),
                value: value.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
            })
            .collect()
    }
}

/// The value between `low` and `high` where `far` is least.
fn nearest(far: &mut impl FnMut(f64) -> f64, low: f64, high: f64, now: f64) -> f64 {
    // Without real limits, the place depends on the value as a straight
    // line does: three looks give the parabola its squared distance is.
    if high - low > 1e8 {
        let step = 1000.0;
        let (a, b, c) = (far(now - step), far(now), far(now + step));
        let bend = a - 2.0 * b + c;
        if bend <= 0.0 {
            return now.clamp(low, high);
        }
        return (now + step * (a - c) / (2.0 * bend)).clamp(low, high);
    }
    // Otherwise look all along the range, then closer around the best.
    const LOOKS: usize = 48;
    let mut best = (now.clamp(low, high), f64::INFINITY);
    let step = (high - low) / LOOKS as f64;
    for i in 0..=LOOKS {
        let value = low + step * i as f64;
        let distance = far(value);
        if distance < best.1 {
            best = (value, distance);
        }
    }
    let (mut from, mut to) = ((best.0 - step).max(low), (best.0 + step).min(high));
    while to - from > 0.4 {
        let third = (to - from) / 3.0;
        if far(from + third) <= far(to - third) {
            to -= third;
        } else {
            from += third;
        }
    }
    let middle = (from + to) / 2.0;
    if far(middle) <= best.1 {
        middle
    } else {
        best.0
    }
}

/// The parametric angle, in radians, of the point an ellipse has in the
/// direction `degrees` from its middle; in the same turn as `degrees`.
fn parametric(degrees: f64, rx: f64, ry: f64) -> f64 {
    let turns = (degrees / 360.0).round() * 360.0;
    let (sin, cos) = (degrees - turns).to_radians().sin_cos();
    (rx * sin).atan2(ry * cos) + turns.to_radians()
}

impl PathAt {
    /// The path in points.
    fn draw(&self, values: &[f64], unit: f64, width: f32, height: f32) -> Path {
        let mut pen = Pen::default();
        for command in &self.commands {
            pen.follow(command, values);
        }
        let (sx, sy) = match self.size {
            Some((w, h)) => (
                if w > 0.0 {
                    f64::from(width) / w
                } else {
                    1.0 / unit
                },
                if h > 0.0 {
                    f64::from(height) / h
                } else {
                    1.0 / unit
                },
            ),
            None => (1.0 / unit, 1.0 / unit),
        };
        pen.path.transformed(Affine::scale(sx as f32, sy as f32))
    }
}

/// Draws commands into a path, keeping where it is.
#[derive(Default)]
struct Pen {
    path: Path,
    at: (f64, f64),
    start: (f64, f64),
}

impl Pen {
    fn move_to(&mut self, x: f64, y: f64) {
        self.path.move_to(x as f32, y as f32);
        self.at = (x, y);
        self.start = (x, y);
    }

    fn line_to(&mut self, x: f64, y: f64) {
        self.path.line_to(x as f32, y as f32);
        self.at = (x, y);
    }

    fn close(&mut self) {
        self.path.close();
        self.at = self.start;
    }

    fn cubic_to(&mut self, [x1, y1, x2, y2, x, y]: [f64; 6]) {
        self.path.cubic_to(
            x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32,
        );
        self.at = (x, y);
    }

    /// An arc from where the pen is, between parametric angles in radians.
    fn arc(&mut self, rx: f64, ry: f64, from: f64, to: f64) {
        let (sin, cos) = from.sin_cos();
        let (cx, cy) = (self.at.0 - rx * cos, self.at.1 - ry * sin);
        let sweep = to - from;
        let pieces = (sweep.abs() / std::f64::consts::FRAC_PI_2 - 1e-9)
            .ceil()
            .clamp(1.0, 64.0);
        let step = sweep / pieces;
        let arm = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..pieces as usize {
            let (sin0, cos0) = (from + step * i as f64).sin_cos();
            let (sin1, cos1) = (from + step * (i + 1) as f64).sin_cos();
            self.cubic_to([
                cx + rx * (cos0 - arm * sin0),
                cy + ry * (sin0 + arm * cos0),
                cx + rx * (cos1 + arm * sin1),
                cy + ry * (sin1 - arm * cos1),
                cx + rx * cos1,
                cy + ry * sin1,
            ]);
        }
    }

    fn follow(&mut self, command: &Command, values: &[f64]) {
        let of = |expr: &Expr| expr.evaluate(values);
        match command {
            Command::Move([x, y]) => self.move_to(of(x), of(y)),
            Command::Line([x, y]) => self.line_to(of(x), of(y)),
            Command::Quadratic(points) => {
                let [x1, y1, x, y] = points.each_ref().map(of);
                let (x0, y0) = self.at;
                self.cubic_to([
                    x0 + (x1 - x0) * 2.0 / 3.0,
                    y0 + (y1 - y0) * 2.0 / 3.0,
                    x + (x1 - x) * 2.0 / 3.0,
                    y + (y1 - y) * 2.0 / 3.0,
                    x,
                    y,
                ]);
            }
            Command::Cubic(points) => self.cubic_to(points.each_ref().map(of)),
            Command::Arc(arc) => {
                let [rx, ry, from, sweep] = arc.each_ref().map(of);
                let (rx, ry) = (rx.abs(), ry.abs());
                if sweep == 0.0 || (rx == 0.0 && ry == 0.0) {
                    return;
                }
                let sweep = sweep.clamp(-360.0, 360.0);
                let start = parametric(from, rx, ry);
                let end = if sweep.abs() >= 360.0 {
                    start + sweep.to_radians()
                } else {
                    parametric(from + sweep, rx, ry)
                };
                self.arc(rx, ry, start, end);
            }
            Command::Close => self.close(),
            Command::Rectangle(sides) => {
                let [l, t, r, b] = sides.each_ref().map(of);
                self.move_to(l, t);
                self.line_to(r, t);
                self.line_to(r, b);
                self.line_to(l, b);
                self.close();
            }
            Command::Ellipse(ellipse) => {
                let [cx, cy, rx, ry] = ellipse.each_ref().map(of);
                self.move_to(cx - rx, cy);
                self.arc(rx, ry, std::f64::consts::PI, 3.0 * std::f64::consts::PI);
                self.close();
            }
            Command::Star(star) => {
                let [n, cx, cy, rx, ry, ix, iy, from] = star.each_ref().map(of);
                let points = (n.round() as usize).clamp(2, 256);
                let step = 180.0 / points as f64;
                for i in 0..2 * points {
                    let (sin, cos) = (from + step * i as f64).to_radians().sin_cos();
                    let (rx, ry) = if i % 2 == 0 { (rx, ry) } else { (ix, iy) };
                    let (x, y) = (cx + rx * cos, cy + ry * sin);
                    if i == 0 {
                        self.move_to(x, y);
                    } else {
                        self.line_to(x, y);
                    }
                }
                self.close();
            }
            Command::Gear(gear) => {
                let [n, cx, cy, rx, ry, tooth, slant, half, from] = gear.each_ref().map(of);
                let teeth = (n.round() as usize).clamp(2, 64);
                let step = 360.0 / teeth as f64;
                let foot = |degrees: f64| {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    (cx + rx * cos, cy + ry * sin)
                };
                for i in 0..teeth {
                    let middle = from + step * i as f64;
                    let a = foot(middle - half);
                    let d = foot(middle + half);
                    let (dx, dy) = (d.0 - a.0, d.1 - a.1);
                    let long = dx.hypot(dy).max(f64::MIN_POSITIVE);
                    let (ux, uy) = (dx / long, dy / long);
                    if i == 0 {
                        self.move_to(a.0, a.1);
                    } else {
                        self.arc(
                            rx,
                            ry,
                            (middle - step + half).to_radians(),
                            (middle - half).to_radians(),
                        );
                    }
                    // Outwards is to the left of the way along the foot.
                    let out = (uy * tooth, -ux * tooth);
                    self.line_to(a.0 + ux * slant + out.0, a.1 + uy * slant + out.1);
                    self.line_to(d.0 - ux * slant + out.0, d.1 - uy * slant + out.1);
                    self.line_to(d.0, d.1);
                }
                self.arc(
                    rx,
                    ry,
                    (from - step + half).to_radians(),
                    (from - half).to_radians(),
                );
                self.close();
            }
        }
    }
}

// ----- Reading Kernova's notation -------------------------------------------

/// The names every shape in Kernova's notation can use, after `w` and `h`.
const PRELUDE: &str = "\
ss = min(w, h)
cx = w/2
cy = h/2
ox = w*0.146446609
oy = h*0.146446609
round = 0.292893219";

/// Every shape in a file of Kernova's notation: its names, and its
/// definition.
///
/// The notation, line by line:
///
/// - `shape name [name…]` starts a shape;
/// - `adj name=default…` names its adjustments;
/// - `name = expression` works out a value;
/// - `text l,t,r,b` places its text; `text bounds` around what it draws;
/// - `sites box|oval|none|star n` or `site angle x,y` place connections;
/// - `drag x,y : adj low..high[; adj low..high]` places a handle;
/// - `seg name` names pieces of path that `@name` puts into others;
/// - `path [noline] [fill:shade] [box:w,h]` starts a path, whose pieces
///   follow on lines of their own.
///
/// Pieces are `M x,y`, `L x,y…`, `Q` with 4 numbers, `C` with 6, `A
/// rx,ry,start,sweep`, `Z`, `R l,t,r,b`, `E cx,cy,rx,ry`, `S` for a star
/// and `G` for a gear.
pub(crate) fn read(text: &str) -> Result<Vec<(Vec<String>, Definition)>, FormulaError> {
    let mut shapes = Vec::new();
    // Pieces named before the first shape, for every shape after them.
    let mut shared: HashMap<String, String> = HashMap::new();
    let mut open = String::new();
    let mut current: Option<ShapeReader> = None;
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let at = |error: FormulaError| FormulaError(format!("line {}: {}", number + 1, error.0));
        if let Some(names) = line.strip_prefix("shape ") {
            if let Some(shape) = current.take() {
                shapes.push(shape.finish().map_err(at)?);
            }
            let names = names.split_whitespace().map(str::to_owned).collect();
            current = Some(ShapeReader::new(names, shared.clone()).map_err(at)?);
        } else if let Some(shape) = &mut current {
            shape.line(line).map_err(at)?;
        } else if let Some(name) = line.strip_prefix("seg ") {
            open = name.trim().to_owned();
        } else {
            let pieces = shared.entry(open.clone()).or_default();
            pieces.push(' ');
            pieces.push_str(line.trim());
        }
    }
    if let Some(shape) = current {
        shapes.push(shape.finish()?);
    }
    Ok(shapes)
}

/// What the indented lines belong to.
enum Block {
    None,
    Segment(String),
    Path(PathAt, String),
}

struct ShapeReader {
    shape_names: Vec<String>,
    names: Names,
    definition: Definition,
    segments: HashMap<String, String>,
    block: Block,
    sites_said: bool,
}

impl ShapeReader {
    fn new(
        shape_names: Vec<String>,
        segments: HashMap<String, String>,
    ) -> Result<Self, FormulaError> {
        Ok(ShapeReader {
            shape_names,
            names: Names::new(),
            definition: Definition::new(1.0),
            segments,
            block: Block::None,
            sites_said: false,
        })
    }

    fn guide(&mut self, name: &str, expression: &str) -> Result<(), FormulaError> {
        let mut reader = Reader::new(expression);
        let guide = reader.expression(&self.names)?;
        if !reader.at_end() {
            return Err(FormulaError(format!("{expression:?} goes on too long")));
        }
        self.names.add(name);
        self.definition.guides.push(guide);
        Ok(())
    }

    /// The names every shape has come after its adjustments.
    fn prelude(&mut self) -> Result<(), FormulaError> {
        if self.definition.guides.is_empty() {
            for line in PRELUDE.lines() {
                if let Some((name, expression)) = line.split_once('=') {
                    self.guide(name.trim(), expression)?;
                }
            }
        }
        Ok(())
    }

    fn end_block(&mut self) -> Result<(), FormulaError> {
        match std::mem::replace(&mut self.block, Block::None) {
            Block::None => {}
            Block::Segment(name) => {
                self.segments.entry(name).or_default();
            }
            Block::Path(mut path, pieces) => {
                path.commands = commands(&pieces, &self.names, &self.segments)?;
                self.definition.paths.push(path);
            }
        }
        Ok(())
    }

    fn line(&mut self, line: &str) -> Result<(), FormulaError> {
        if line.starts_with(' ') {
            match &mut self.block {
                Block::Segment(name) => {
                    let pieces = self.segments.entry(name.clone()).or_default();
                    pieces.push(' ');
                    pieces.push_str(line.trim());
                }
                Block::Path(_, pieces) => {
                    pieces.push(' ');
                    pieces.push_str(line.trim());
                }
                Block::None => return Err(FormulaError("pieces without a path".into())),
            }
            return Ok(());
        }
        self.end_block()?;
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        if word == "adj" {
            for one in rest.split_whitespace() {
                let (name, value) = one
                    .split_once('=')
                    .ok_or_else(|| FormulaError(format!("{one:?} has no default")))?;
                let value = value
                    .parse()
                    .map_err(|_| FormulaError(format!("{value:?} is no whole number")))?;
                self.names.add(name);
                self.definition.adjustments.push((name.to_owned(), value));
            }
            return Ok(());
        }
        self.prelude()?;
        if let Some((name, expression)) = line.split_once('=')
            && name.trim().chars().all(|c| c.is_ascii_alphanumeric())
        {
            return self.guide(name.trim(), expression);
        }
        let mut reader = Reader::new(rest);
        match word {
            "text" if rest == "bounds" => self.definition.text = TextArea::Bounds,
            "text" => {
                let sides = numbers::<4>(&mut reader, &self.names)?;
                self.definition.set_text(sides);
            }
            "sites" => {
                self.sites_said = true;
                self.sites(rest)?;
            }
            "site" => {
                self.sites_said = true;
                let angle = reader.expression(&self.names)?;
                let [x, y] = numbers::<2>(&mut reader, &self.names)?;
                self.definition.sites.push(SiteAt { angle, x, y });
            }
            "drag" => {
                let [x, y] = numbers::<2>(&mut reader, &self.names)?;
                reader.expect(':')?;
                let mut moves = Vec::new();
                loop {
                    let name = reader.word().unwrap_or_default();
                    let at = self
                        .definition
                        .adjustments
                        .iter()
                        .position(|(known, _)| known == name)
                        .ok_or_else(|| FormulaError(format!("no adjustment is called {name:?}")))?;
                    let low = reader.expression(&self.names)?;
                    reader.expect('.')?;
                    reader.expect('.')?;
                    let high = reader.expression(&self.names)?;
                    moves.push((at, low, high));
                    if !reader.take(';') {
                        break;
                    }
                }
                self.definition.handles.push(HandleAt { x, y, moves });
            }
            "seg" => {
                self.segments.insert(rest.trim().to_owned(), String::new());
                self.block = Block::Segment(rest.trim().to_owned());
                return Ok(());
            }
            "path" => {
                let mut path = PathAt {
                    shade: Shade::Normal,
                    outlined: true,
                    size: None,
                    commands: Vec::new(),
                };
                for option in rest.split_whitespace() {
                    match option {
                        "noline" => path.outlined = false,
                        "fill:none" => path.shade = Shade::None,
                        "fill:lighten" => path.shade = Shade::Lighten,
                        "fill:lightenLess" => path.shade = Shade::LightenLess,
                        "fill:darken" => path.shade = Shade::Darken,
                        "fill:darkenLess" => path.shade = Shade::DarkenLess,
                        _ => {
                            path.size = option
                                .strip_prefix("box:")
                                .and_then(|size| size.split_once(','))
                                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                            if path.size.is_none() {
                                return Err(FormulaError(format!("no path is {option:?}")));
                            }
                        }
                    }
                }
                self.block = Block::Path(path, String::new());
                return Ok(());
            }
            _ => return Err(FormulaError(format!("no line starts with {word:?}"))),
        }
        if word != "sites" && rest != "bounds" && !reader.at_end() {
            return Err(FormulaError(format!("{line:?} goes on too long")));
        }
        Ok(())
    }

    fn sites(&mut self, which: &str) -> Result<(), FormulaError> {
        let listed = match which {
            "none" => String::new(),
            "box" => "270 cx,0;180 0,cy;90 cx,h;0 w,cy".to_owned(),
            "oval" => "270 cx,0;270 ox,oy;180 0,cy;90 ox,h-oy;90 cx,h;90 w-ox,h-oy;0 w,cy;\
                       270 w-ox,oy"
                .to_owned(),
            _ => {
                let count: u32 = which
                    .strip_prefix("star ")
                    .and_then(|n| n.parse().ok())
                    .ok_or_else(|| FormulaError(format!("no sites are {which:?}")))?;
                (0..count)
                    .map(|i| {
                        let angle = f64::from(i) * 360.0 / f64::from(count);
                        format!("{angle} cx+cx*cos({angle}),cy+cy*sin({angle})")
                    })
                    .collect::<Vec<_>>()
                    .join(";")
            }
        };
        for site in listed.split(';').filter(|site| !site.is_empty()) {
            let mut reader = Reader::new(site);
            let angle = reader.expression(&self.names)?;
            let [x, y] = numbers::<2>(&mut reader, &self.names)?;
            self.definition.sites.push(SiteAt { angle, x, y });
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(Vec<String>, Definition), FormulaError> {
        self.end_block()?;
        self.prelude()?;
        if !self.sites_said {
            self.sites("box")?;
        }
        Ok((self.shape_names, self.definition))
    }
}

/// `N` expressions with commas between.
fn numbers<const N: usize>(reader: &mut Reader, names: &Names) -> Result<[Expr; N], FormulaError> {
    let mut read = Vec::with_capacity(N);
    for i in 0..N {
        if i > 0 {
            reader.expect(',')?;
        }
        read.push(reader.expression(names)?);
    }
    read.try_into()
        .map_err(|_| FormulaError("a wrong count of numbers".into()))
}

fn commands(
    pieces: &str,
    names: &Names,
    segments: &HashMap<String, String>,
) -> Result<Vec<Command>, FormulaError> {
    let mut read = Vec::new();
    let mut reader = Reader::new(pieces);
    while !reader.at_end() {
        if reader.take('@') {
            let name = reader.word().unwrap_or_default();
            let inner = segments
                .get(name)
                .ok_or_else(|| FormulaError(format!("no pieces are called {name:?}")))?;
            read.extend(commands(inner, names, segments)?);
            continue;
        }
        let letter = reader.command().ok_or_else(|| {
            FormulaError(format!(
                "a path has no command where one should be in {pieces:?}"
            ))
        })?;
        match letter {
            'Z' => read.push(Command::Close),
            'M' => read.push(Command::Move(numbers(&mut reader, names)?)),
            'L' => loop {
                read.push(Command::Line(numbers(&mut reader, names)?));
                if reader.before_command() {
                    break;
                }
            },
            'Q' => read.push(Command::Quadratic(numbers(&mut reader, names)?)),
            'C' => read.push(Command::Cubic(numbers(&mut reader, names)?)),
            'A' => read.push(Command::Arc(numbers(&mut reader, names)?)),
            'R' => read.push(Command::Rectangle(numbers(&mut reader, names)?)),
            'E' => read.push(Command::Ellipse(numbers(&mut reader, names)?)),
            'S' => read.push(Command::Star(Box::new(numbers(&mut reader, names)?))),
            'G' => read.push(Command::Gear(Box::new(numbers(&mut reader, names)?))),
            _ => return Err(FormulaError(format!("no piece starts with {letter:?}"))),
        }
    }
    Ok(read)
}
