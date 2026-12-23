//! Outlines to fill or stroke: lines and cubic Bézier curves, in points
//! with y going down.

use crate::affine::Affine;

/// One piece of a [`Path`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    /// To the last two numbers, with the first four as control points.
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// An outline to fill or stroke.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub segments: Vec<Segment>,
}

/// A rectangle: its top left corner and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// The smallest rectangle around both.
    pub fn union(self, other: Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Rect {
            x,
            y,
            width: self.right().max(other.right()) - x,
            height: self.bottom().max(other.bottom()) - y,
        }
    }

    /// Grown by `amount` on every side.
    pub fn grow(self, amount: f32) -> Rect {
        Rect {
            x: self.x - amount,
            y: self.y - amount,
            width: (self.width + 2.0 * amount).max(0.0),
            height: (self.height + 2.0 * amount).max(0.0),
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// The smallest upright rectangle around this one, transformed.
    pub fn transformed(self, transform: Affine) -> Rect {
        let corners = [
            (self.x, self.y),
            (self.right(), self.y),
            (self.right(), self.bottom()),
            (self.x, self.bottom()),
        ]
        .map(|(x, y)| transform.apply(x, y));
        let mut bounds = Bounds::default();
        for (x, y) in corners {
            bounds.add(x, y);
        }
        bounds.rect().unwrap_or(self)
    }
}

/// How far a cubic Bézier's control points sit along the tangents to draw
/// a quarter circle.
const KAPPA: f32 = 0.552_284_8;

impl Path {
    pub fn new() -> Self {
        Path::default()
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.segments.push(Segment::MoveTo(x, y));
        self
    }

    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.segments.push(Segment::LineTo(x, y));
        self
    }

    pub fn cubic_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) -> &mut Self {
        self.segments.push(Segment::CubicTo(x1, y1, x2, y2, x, y));
        self
    }

    pub fn close(&mut self) -> &mut Self {
        self.segments.push(Segment::Close);
        self
    }

    /// Lines through `points`.
    pub fn polyline(points: &[(f32, f32)]) -> Path {
        let mut path = Path::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        path
    }

    /// The closed polygon through `points`.
    pub fn polygon(points: &[(f32, f32)]) -> Path {
        let mut path = Path::polyline(points);
        path.close();
        path
    }

    pub fn rect(rect: Rect) -> Path {
        Path::polygon(&[
            (rect.x, rect.y),
            (rect.right(), rect.y),
            (rect.right(), rect.bottom()),
            (rect.x, rect.bottom()),
        ])
    }

    /// A rectangle with corners rounded by `radii`: top left, top right,
    /// bottom right, bottom left.
    pub fn round_rect(rect: Rect, radii: [f32; 4]) -> Path {
        let most = rect.width.min(rect.height).max(0.0) / 2.0;
        let [tl, tr, br, bl] = radii.map(|r| r.clamp(0.0, most));
        let (l, t, r, b) = (rect.x, rect.y, rect.right(), rect.bottom());
        let k = 1.0 - KAPPA;
        let mut path = Path::new();
        path.move_to(l + tl, t).line_to(r - tr, t);
        if tr > 0.0 {
            path.cubic_to(r - tr * k, t, r, t + tr * k, r, t + tr);
        }
        path.line_to(r, b - br);
        if br > 0.0 {
            path.cubic_to(r, b - br * k, r - br * k, b, r - br, b);
        }
        path.line_to(l + bl, b);
        if bl > 0.0 {
            path.cubic_to(l + bl * k, b, l, b - bl * k, l, b - bl);
        }
        path.line_to(l, t + tl);
        if tl > 0.0 {
            path.cubic_to(l, t + tl * k, l + tl * k, t, l + tl, t);
        }
        path.close();
        path
    }

    pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
        let (kx, ky) = (rx * KAPPA, ry * KAPPA);
        let mut path = Path::new();
        path.move_to(cx + rx, cy)
            .cubic_to(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry)
            .cubic_to(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy)
            .cubic_to(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry)
            .cubic_to(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy)
            .close();
        path
    }

    /// Goes on along an ellipse around `(cx, cy)`: from the parametric
    /// angle `from`, `sweep` further, both in degrees, clockwise as seen
    /// on the page. The path must already be where the arc starts.
    pub fn arc(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, from: f32, sweep: f32) -> &mut Self {
        let pieces = (sweep.abs() / 90.0).ceil().clamp(1.0, 64.0);
        let step = (sweep / pieces).to_radians();
        // How long the control arms are for a step of this size.
        let arm = 4.0 / 3.0 * (step / 4.0).tan();
        let mut angle = from.to_radians();
        for _ in 0..pieces as usize {
            let (sin0, cos0) = angle.sin_cos();
            angle += step;
            let (sin1, cos1) = angle.sin_cos();
            self.cubic_to(
                cx + rx * (cos0 - arm * sin0),
                cy + ry * (sin0 + arm * cos0),
                cx + rx * (cos1 + arm * sin1),
                cy + ry * (sin1 - arm * cos1),
                cx + rx * cos1,
                cy + ry * sin1,
            );
        }
        self
    }

    /// A slice of a ring around `(cx, cy)`, between two radii (a slice of
    /// pie when the inner one is 0), `sweep` degrees from `from`, which is
    /// 0 to the right and grows clockwise.
    pub fn ring_slice(cx: f32, cy: f32, inner: f32, outer: f32, from: f32, sweep: f32) -> Path {
        let at = |radius: f32, degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            (cx + radius * cos, cy + radius * sin)
        };
        let mut path = Path::new();
        let whole = sweep.abs() >= 359.99;
        let (x, y) = at(outer, from);
        path.move_to(x, y)
            .arc(cx, cy, outer, outer, from, sweep.clamp(-360.0, 360.0));
        if inner <= 0.0 {
            if !whole {
                path.line_to(cx, cy);
            }
            path.close();
            return path;
        }
        let (x, y) = at(inner, from + sweep);
        if whole {
            path.close().move_to(x, y);
        } else {
            path.line_to(x, y);
        }
        path.arc(
            cx,
            cy,
            inner,
            inner,
            from + sweep,
            -sweep.clamp(-360.0, 360.0),
        )
        .close();
        path
    }

    /// Adds another path's pieces to this one.
    pub fn extend(&mut self, other: &Path) -> &mut Self {
        self.segments.extend_from_slice(&other.segments);
        self
    }

    pub fn transformed(&self, transform: Affine) -> Path {
        Path {
            segments: self
                .segments
                .iter()
                .map(|segment| match *segment {
                    Segment::MoveTo(x, y) => {
                        let (x, y) = transform.apply(x, y);
                        Segment::MoveTo(x, y)
                    }
                    Segment::LineTo(x, y) => {
                        let (x, y) = transform.apply(x, y);
                        Segment::LineTo(x, y)
                    }
                    Segment::CubicTo(x1, y1, x2, y2, x, y) => {
                        let (x1, y1) = transform.apply(x1, y1);
                        let (x2, y2) = transform.apply(x2, y2);
                        let (x, y) = transform.apply(x, y);
                        Segment::CubicTo(x1, y1, x2, y2, x, y)
                    }
                    Segment::Close => Segment::Close,
                })
                .collect(),
        }
    }

    /// Whether every number is finite, and it starts with a move.
    pub fn is_sound(&self) -> bool {
        matches!(self.segments.first(), Some(Segment::MoveTo(..)))
            && self.segments.iter().all(|segment| match *segment {
                Segment::MoveTo(x, y) | Segment::LineTo(x, y) => x.is_finite() && y.is_finite(),
                Segment::CubicTo(a, b, c, d, e, f) => {
                    [a, b, c, d, e, f].iter().all(|n| n.is_finite())
                }
                Segment::Close => true,
            })
    }

    /// The smallest rectangle around the drawn curves (not their control
    /// points); `None` for a path that draws nothing.
    pub fn bounds(&self) -> Option<Rect> {
        let mut bounds = Bounds::default();
        let (mut x0, mut y0) = (0.0f32, 0.0f32);
        for segment in &self.segments {
            match *segment {
                Segment::MoveTo(x, y) | Segment::LineTo(x, y) => {
                    bounds.add(x, y);
                    (x0, y0) = (x, y);
                }
                Segment::CubicTo(x1, y1, x2, y2, x, y) => {
                    bounds.add(x, y);
                    for t in extremes(x0, x1, x2, x)
                        .into_iter()
                        .chain(extremes(y0, y1, y2, y))
                        .flatten()
                    {
                        bounds.add(bezier(x0, x1, x2, x, t), bezier(y0, y1, y2, y, t));
                    }
                    (x0, y0) = (x, y);
                }
                Segment::Close => {}
            }
        }
        bounds.rect()
    }

    /// The rectangle it is, if it is one along the page's sides.
    pub fn as_rect(&self) -> Option<Rect> {
        if self.segments.len() > 6 {
            return None;
        }
        let lines = self.flatten(0.1);
        let [(points, _)] = lines.as_slice() else {
            return None;
        };
        let bounds = self.bounds()?;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let on_corner = |&(x, y): &(f32, f32)| {
            (near(x, bounds.x) || near(x, bounds.right()))
                && (near(y, bounds.y) || near(y, bounds.bottom()))
        };
        let along_sides =
            |pair: &[(f32, f32)]| near(pair[0].0, pair[1].0) != near(pair[0].1, pair[1].1);
        let corners = match points.as_slice() {
            [corners @ .., last] if corners.len() == 4 && *last == corners[0] => corners,
            all => all,
        };
        let is_one = corners.len() == 4
            && corners.iter().all(on_corner)
            && corners.windows(2).all(along_sides);
        is_one.then_some(bounds)
    }

    /// The path as straight lines, each no further than `tolerance` from
    /// the curve: one list of points for each piece between moves, and
    /// whether it is closed.
    pub fn flatten(&self, tolerance: f32) -> Vec<(Vec<(f32, f32)>, bool)> {
        let tolerance = tolerance.max(1e-3);
        let mut lines: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
        let mut start = (0.0f32, 0.0f32);
        let mut at = (0.0f32, 0.0f32);
        let mut open = false;
        for segment in &self.segments {
            // After a close, the next piece starts where the last did.
            if !open && !matches!(segment, Segment::MoveTo(..) | Segment::Close) {
                lines.push((vec![at], false));
                open = true;
            }
            match *segment {
                Segment::MoveTo(x, y) => {
                    lines.push((vec![(x, y)], false));
                    (start, at, open) = ((x, y), (x, y), true);
                }
                Segment::LineTo(x, y) => {
                    if let Some((points, _)) = lines.last_mut() {
                        points.push((x, y));
                    }
                    at = (x, y);
                }
                Segment::CubicTo(x1, y1, x2, y2, x, y) => {
                    let (x0, y0) = at;
                    // How far the control polygon bends says how many
                    // pieces stay within the tolerance.
                    let bend = ((x0 - 2.0 * x1 + x2).hypot(y0 - 2.0 * y1 + y2))
                        .max((x1 - 2.0 * x2 + x).hypot(y1 - 2.0 * y2 + y));
                    let pieces = (0.75 * bend / tolerance).sqrt().ceil().clamp(1.0, 200.0);
                    if let Some((points, _)) = lines.last_mut() {
                        for i in 1..=pieces as usize {
                            let t = i as f32 / pieces;
                            points.push((bezier(x0, x1, x2, x, t), bezier(y0, y1, y2, y, t)));
                        }
                    }
                    at = (x, y);
                }
                Segment::Close => {
                    if let (true, Some((_, closed))) = (open, lines.last_mut()) {
                        *closed = true;
                    }
                    (at, open) = (start, false);
                }
            }
        }
        lines.retain(|(points, _)| points.len() > 1);
        lines
    }

    /// Whether `(x, y)` is inside the filled path, by the even-odd rule
    /// PowerPoint fills with.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let mut inside = false;
        for (points, _) in self.flatten(0.1) {
            let mut previous = points[points.len() - 1];
            for &(px, py) in &points {
                let (qx, qy) = previous;
                if (py > y) != (qy > y) && x < (qx - px) * (y - py) / (qy - py) + px {
                    inside = !inside;
                }
                previous = (px, py);
            }
        }
        inside
    }
}

/// Grows to hold points.
#[derive(Default)]
struct Bounds(Option<(f32, f32, f32, f32)>);

impl Bounds {
    fn add(&mut self, x: f32, y: f32) {
        self.0 = Some(match self.0 {
            None => (x, y, x, y),
            Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(x), b.max(y)),
        });
    }

    fn rect(&self) -> Option<Rect> {
        self.0.map(|(l, t, r, b)| Rect::new(l, t, r - l, b - t))
    }
}

fn bezier(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let s = 1.0 - t;
    s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
}

/// Where between its ends a cubic Bézier turns round in one coordinate.
fn extremes(a: f32, b: f32, c: f32, d: f32) -> [Option<f32>; 2] {
    // The derivative, as p t² + q t + r.
    let p = -a + 3.0 * b - 3.0 * c + d;
    let q = 2.0 * (a - 2.0 * b + c);
    let r = b - a;
    let between = |t: f32| (t > 0.0 && t < 1.0).then_some(t);
    if p.abs() < 1e-6 {
        return [(q.abs() > 1e-6).then(|| between(-r / q)).flatten(), None];
    }
    let under = q * q - 4.0 * p * r;
    if under < 0.0 {
        return [None, None];
    }
    let root = under.sqrt();
    [
        between((-q + root) / (2.0 * p)),
        between((-q - root) / (2.0 * p)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_follow_the_curve_not_its_control_points() {
        let bounds = Path::ellipse(10.0, 20.0, 5.0, 8.0).bounds().unwrap();
        assert!((bounds.x - 5.0).abs() < 0.01 && (bounds.y - 12.0).abs() < 0.01);
        assert!((bounds.width - 10.0).abs() < 0.01 && (bounds.height - 16.0).abs() < 0.01);
        assert_eq!(Path::new().bounds(), None);
    }

    #[test]
    fn an_arc_ends_where_its_angles_say() {
        let mut path = Path::new();
        path.move_to(10.0, 0.0)
            .arc(0.0, 0.0, 10.0, 10.0, 0.0, 200.0);
        let Some(Segment::CubicTo(.., x, y)) = path.segments.last().copied() else {
            panic!("the arc is made of curves");
        };
        let (sin, cos) = 200f32.to_radians().sin_cos();
        assert!((x - 10.0 * cos).abs() < 1e-3 && (y - 10.0 * sin).abs() < 1e-3);
        for (points, _) in path.flatten(0.01) {
            for (x, y) in points {
                assert!((x.hypot(y) - 10.0).abs() < 0.02);
            }
        }
    }

    #[test]
    fn a_ring_has_a_hole() {
        let ring = Path::ring_slice(0.0, 0.0, 5.0, 10.0, -90.0, 360.0);
        assert!(!ring.contains(0.0, 0.0));
        assert!(ring.contains(7.0, 1.0) && ring.contains(-7.0, 1.0));
        let slice = Path::ring_slice(0.0, 0.0, 0.0, 10.0, -90.0, 90.0);
        assert!(slice.contains(4.0, -4.0) && !slice.contains(-4.0, -4.0));
    }
}
