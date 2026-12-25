//! Picking, moving, resizing and turning boxes on a page, as PowerPoint
//! does with the shapes on a slide: the selection frame and its eight
//! handles, the rotation handle above it, the two end handles of a line,
//! smart guides that a moved box snaps to, and the marquee that a drag on
//! the empty page draws.
//!
//! It knows nothing of what the boxes hold. A page is measured in any unit
//! (the slides use points); the boxes on it are [`Item`]s, from back to
//! front; a [`View`] says where the page is on the screen and how large.
//! [`hit`] says what the pointer is over, a [`Gesture`] turns a drag into
//! new frames and the guides to show, and the `paint_` functions draw the
//! frames, handles, guides and marquee over the page. It is kept apart from
//! the slide model so that it can move into neo-ui once its interface
//! settles.

use gpui_kit::{
    Bounds, CursorStyle, Hitbox, HitboxBehavior, Hsla, PathBuilder, Pixels, Point, Window, point,
    px, size,
};

/// A point on the page, in the page's unit, y going down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    pub const fn new(x: f64, y: f64) -> Self {
        Pt { x, y }
    }

    fn plus(self, other: Pt) -> Pt {
        Pt::new(self.x + other.x, self.y + other.y)
    }

    fn minus(self, other: Pt) -> Pt {
        Pt::new(self.x - other.x, self.y - other.y)
    }

    /// Turned clockwise, as seen on the page, about the origin.
    fn turned(self, degrees: f64) -> Pt {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Pt::new(self.x * cos - self.y * sin, self.x * sin + self.y * cos)
    }

    fn length(self) -> f64 {
        self.x.hypot(self.y)
    }
}

/// An upright rectangle on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// The rectangle with corners `a` and `b`, either way round.
    pub fn spanning(a: Pt, b: Pt) -> Rect {
        Rect::new(
            a.x.min(b.x),
            a.y.min(b.y),
            (a.x - b.x).abs(),
            (a.y - b.y).abs(),
        )
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn centre(&self) -> Pt {
        Pt::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Whether `other` lies wholly inside.
    pub fn holds(&self, other: &Rect) -> bool {
        other.x >= self.x - 1e-9
            && other.y >= self.y - 1e-9
            && other.right() <= self.right() + 1e-9
            && other.bottom() <= self.bottom() + 1e-9
    }

    fn union(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Rect::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    fn moved(&self, by: Pt) -> Rect {
        Rect::new(self.x + by.x, self.y + by.y, self.width, self.height)
    }
}

/// A box on the page: its upright rectangle, turned clockwise about its
/// centre by `rotation` degrees, and mirrored inside it before turning.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl FrameBox {
    pub fn centre(&self) -> Pt {
        Pt::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Where a point of the box's own, `(0, 0)` at its top left corner
    /// before it turns, is on the page.
    pub fn page_point(&self, local: Pt) -> Pt {
        let half = Pt::new(self.width / 2.0, self.height / 2.0);
        self.centre().plus(local.minus(half).turned(self.rotation))
    }

    /// Where a point on the page is in the box's own coordinates.
    pub fn local_point(&self, page: Pt) -> Pt {
        let half = Pt::new(self.width / 2.0, self.height / 2.0);
        page.minus(self.centre()).turned(-self.rotation).plus(half)
    }

    /// The corners on the page: top left, top right, bottom right, bottom
    /// left, as they were before turning.
    pub fn corners(&self) -> [Pt; 4] {
        let (w, h) = (self.width, self.height);
        [
            Pt::new(0.0, 0.0),
            Pt::new(w, 0.0),
            Pt::new(w, h),
            Pt::new(0.0, h),
        ]
        .map(|corner| self.page_point(corner))
    }

    /// The upright rectangle the turned box takes: what aligning,
    /// distributing, snapping and the marquee go by, as in PowerPoint.
    pub fn bounds(&self) -> Rect {
        let corners = self.corners();
        let (mut left, mut top) = (f64::INFINITY, f64::INFINITY);
        let (mut right, mut bottom) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for corner in corners {
            left = left.min(corner.x);
            top = top.min(corner.y);
            right = right.max(corner.x);
            bottom = bottom.max(corner.y);
        }
        Rect::new(left, top, right - left, bottom - top)
    }

    pub fn moved(&self, by: Pt) -> FrameBox {
        FrameBox {
            x: self.x + by.x,
            y: self.y + by.y,
            ..*self
        }
    }

    /// The box with its centre at `centre` and the given size, keeping its
    /// turn and mirroring.
    fn centred(&self, centre: Pt, width: f64, height: f64) -> FrameBox {
        FrameBox {
            x: centre.x - width / 2.0,
            y: centre.y - height / 2.0,
            width,
            height,
            ..*self
        }
    }
}

/// How a box is handled: by its frame, with or without the handle that
/// turns it, or, for a line, by its two ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Box,
    /// A box that does not turn, as a chart.
    Upright,
    /// A line from the box's top left corner to its bottom right, as the
    /// mirroring has them: PowerPoint's lines and connectors.
    Line,
}

/// A box on the page, under the key its owner knows it by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub key: u64,
    pub frame: FrameBox,
    pub kind: Kind,
}

impl Item {
    /// A line's start and end on the page.
    pub fn ends(&self) -> (Pt, Pt) {
        let f = &self.frame;
        let (sx, ex) = if f.flip_h {
            (f.width, 0.0)
        } else {
            (0.0, f.width)
        };
        let (sy, ey) = if f.flip_v {
            (f.height, 0.0)
        } else {
            (0.0, f.height)
        };
        (f.page_point(Pt::new(sx, sy)), f.page_point(Pt::new(ex, ey)))
    }
}

/// The handles of a selected box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    /// The round handle above the top edge that turns the box.
    Rotate,
    /// A line's two ends.
    Start,
    End,
}

impl Handle {
    const FRAME: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];

    /// Which way the handle pulls each side: -1 the left or top, 1 the
    /// right or bottom, 0 neither.
    fn pulls(self) -> (i8, i8) {
        match self {
            Handle::TopLeft => (-1, -1),
            Handle::Top => (0, -1),
            Handle::TopRight => (1, -1),
            Handle::Right => (1, 0),
            Handle::BottomRight => (1, 1),
            Handle::Bottom => (0, 1),
            Handle::BottomLeft => (-1, 1),
            Handle::Left => (-1, 0),
            Handle::Rotate | Handle::Start | Handle::End => (0, 0),
        }
    }

    fn is_corner(self) -> bool {
        let (x, y) = self.pulls();
        x != 0 && y != 0
    }

    /// The pointer over the handle of a box turned `rotation` degrees: the
    /// resize arrow nearest the way it pulls on the screen.
    pub fn cursor(self, rotation: f64) -> CursorStyle {
        let (x, y) = self.pulls();
        if (x, y) == (0, 0) {
            return CursorStyle::Crosshair;
        }
        let angle = (f64::from(y).atan2(f64::from(x)).to_degrees() + rotation).rem_euclid(180.0);
        match ((angle + 22.5) / 45.0) as u32 % 4 {
            0 => CursorStyle::ResizeLeftRight,
            1 => CursorStyle::ResizeUpLeftDownRight,
            2 => CursorStyle::ResizeUpDown,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }
}

/// Handles on the screen: drawn this large, and caught a little wider.
pub const HANDLE_RADIUS: f32 = 4.5;
const HANDLE_REACH: f32 = 7.0;
/// How far above the top edge the rotation handle stands.
const ROTATE_GAP: f32 = 22.0;
/// How near a line the pointer has to be to catch it.
const LINE_REACH: f32 = 5.0;
/// How near a guide a moved box snaps to it.
const SNAP: f32 = 6.0;
/// A side shorter than this on the screen keeps only its corner handles.
const EDGE_HANDLES_FROM: f32 = 3.0 * 2.0 * HANDLE_REACH;

/// Where the page is on the screen: its top left corner, and how many
/// pixels a unit of it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub origin: Point<Pixels>,
    pub scale: f32,
}

impl View {
    pub fn screen(&self, at: Pt) -> Point<Pixels> {
        self.origin + point(px(at.x as f32 * self.scale), px(at.y as f32 * self.scale))
    }

    pub fn page(&self, at: Point<Pixels>) -> Pt {
        let scale = f64::from(self.scale.max(f32::EPSILON));
        Pt::new(
            f64::from(f32::from(at.x - self.origin.x)) / scale,
            f64::from(f32::from(at.y - self.origin.y)) / scale,
        )
    }

    /// A length on the screen, in the page's unit.
    fn units(&self, pixels: f32) -> f64 {
        f64::from(pixels / self.scale.max(f32::EPSILON))
    }
}

/// The handles a selected item shows, and where they are on the page.
pub fn handles(item: &Item, view: &View) -> Vec<(Handle, Pt)> {
    if item.kind == Kind::Line {
        let (start, end) = item.ends();
        return vec![(Handle::Start, start), (Handle::End, end)];
    }
    let f = &item.frame;
    let (w, h) = (f.width, f.height);
    let room = view.units(EDGE_HANDLES_FROM);
    let mut shown = Vec::with_capacity(9);
    for handle in Handle::FRAME {
        let (x, y) = handle.pulls();
        // Edge handles leave a short side to its corners.
        if (x == 0 && w < room) || (y == 0 && h < room) {
            continue;
        }
        let local = Pt::new(f64::from(x + 1) / 2.0 * w, f64::from(y + 1) / 2.0 * h);
        shown.push((handle, f.page_point(local)));
    }
    if item.kind == Kind::Box {
        let above = Pt::new(w / 2.0, -view.units(ROTATE_GAP));
        shown.push((Handle::Rotate, f.page_point(above)));
    }
    shown
}

/// What the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Handle(u64, Handle),
    Item(u64),
    Empty,
}

/// What is at `at` on the screen: a handle of a selected item first, then
/// the frontmost item there. `items` go from back to front.
pub fn hit(items: &[Item], selected: &[u64], at: Point<Pixels>, view: &View) -> Hit {
    let page = view.page(at);
    for item in items.iter().rev() {
        if !selected.contains(&item.key) {
            continue;
        }
        for (handle, place) in handles(item, view) {
            if place.minus(page).length() <= view.units(HANDLE_REACH) {
                return Hit::Handle(item.key, handle);
            }
        }
    }
    items
        .iter()
        .rev()
        .find(|item| holds(item, page, view))
        .map_or(Hit::Empty, |item| Hit::Item(item.key))
}

fn holds(item: &Item, page: Pt, view: &View) -> bool {
    if item.kind == Kind::Line {
        let (start, end) = item.ends();
        return distance_to_segment(page, start, end) <= view.units(LINE_REACH);
    }
    // A box thinner than the reach is caught like a line around it.
    let reach = view.units(LINE_REACH);
    let local = item.frame.local_point(page);
    let (w, h) = (item.frame.width, item.frame.height);
    let slack_x = if w < reach { reach } else { 0.0 };
    let slack_y = if h < reach { reach } else { 0.0 };
    local.x >= -slack_x && local.y >= -slack_y && local.x <= w + slack_x && local.y <= h + slack_y
}

fn distance_to_segment(p: Pt, a: Pt, b: Pt) -> f64 {
    let along = b.minus(a);
    let length = along.x * along.x + along.y * along.y;
    if length <= f64::EPSILON {
        return p.minus(a).length();
    }
    let t = ((p.x - a.x) * along.x + (p.y - a.y) * along.y) / length;
    let t = t.clamp(0.0, 1.0);
    p.minus(Pt::new(a.x + t * along.x, a.y + t * along.y))
        .length()
}

/// The keys held while dragging. `ctrl` is the platform's secondary key:
/// Ctrl, or Cmd on macOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    /// Moves along one axis; keeps a box's proportions; turns by 15°.
    pub shift: bool,
    /// Resizes about the centre.
    pub ctrl: bool,
    /// Moves without snapping.
    pub alt: bool,
}

/// A guide line on the page, drawn while a moved box lines up on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub from: Pt,
    pub to: Pt,
}

/// What a drag shows so far: the items' new frames, the guides they line
/// up on, and the marquee.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub frames: Vec<(u64, FrameBox)>,
    pub guides: Vec<Guide>,
    pub marquee: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Move,
    Resize { key: u64, handle: Handle },
    Rotate { key: u64 },
    Marquee,
}

/// A drag on the page, from where it started.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    action: Action,
    start: Pt,
    /// The items it changes, as they were when it started.
    items: Vec<Item>,
    /// Where a moved group can line up: the other items' edges and centres
    /// and the page's, each with the rectangle it comes from.
    xs: Vec<(f64, Rect)>,
    ys: Vec<(f64, Rect)>,
}

impl Gesture {
    /// Moving `items` from `start`, snapping to the edges and centres of
    /// `others` and of `page`.
    pub fn moving(start: Pt, items: Vec<Item>, others: &[Item], page: Rect) -> Self {
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        let mut targets = vec![page];
        targets.extend(others.iter().map(|other| other.frame.bounds()));
        for rect in targets {
            for x in [rect.x, rect.centre().x, rect.right()] {
                xs.push((x, rect));
            }
            for y in [rect.y, rect.centre().y, rect.bottom()] {
                ys.push((y, rect));
            }
        }
        Gesture {
            action: Action::Move,
            start,
            items,
            xs,
            ys,
        }
    }

    /// Pulling `handle` of the item `key`, resizing every item in `items`
    /// alike; a line's end moves that end alone.
    pub fn resizing(start: Pt, key: u64, handle: Handle, items: Vec<Item>) -> Self {
        let action = if handle == Handle::Rotate {
            Action::Rotate { key }
        } else {
            Action::Resize { key, handle }
        };
        Gesture {
            action,
            start,
            items,
            xs: Vec::new(),
            ys: Vec::new(),
        }
    }

    /// Drawing a marquee from `start`.
    pub fn marquee(start: Pt) -> Self {
        Gesture {
            action: Action::Marquee,
            start,
            items: Vec::new(),
            xs: Vec::new(),
            ys: Vec::new(),
        }
    }

    pub fn is_marquee(&self) -> bool {
        self.action == Action::Marquee
    }

    /// What the drag shows with the pointer at `at`.
    pub fn update(&self, at: Pt, mods: Mods, view: &View) -> Preview {
        match &self.action {
            Action::Marquee => Preview {
                marquee: Some(Rect::spanning(self.start, at)),
                ..Preview::default()
            },
            Action::Move => self.move_to(at, mods, view),
            Action::Resize { key, handle } => self.resize_to(*key, *handle, at, mods),
            Action::Rotate { key } => self.rotate_to(*key, at, mods),
        }
    }

    fn move_to(&self, at: Pt, mods: Mods, view: &View) -> Preview {
        let mut by = at.minus(self.start);
        let (mut lock_x, mut lock_y) = (false, false);
        if mods.shift {
            // Along whichever way it has gone further.
            if by.x.abs() >= by.y.abs() {
                by.y = 0.0;
                lock_y = true;
            } else {
                by.x = 0.0;
                lock_x = true;
            }
        }
        let Some(group) = self
            .items
            .iter()
            .map(|item| item.frame.bounds())
            .reduce(|a, b| a.union(&b))
        else {
            return Preview::default();
        };
        let mut guides = Vec::new();
        if !mods.alt {
            let reach = view.units(SNAP);
            let moved = group.moved(by);
            if !lock_x
                && let Some(shift) =
                    nearest(&[moved.x, moved.centre().x, moved.right()], &self.xs, reach)
            {
                by.x += shift;
            }
            if !lock_y
                && let Some(shift) = nearest(
                    &[moved.y, moved.centre().y, moved.bottom()],
                    &self.ys,
                    reach,
                )
            {
                by.y += shift;
            }
            let moved = group.moved(by);
            if !lock_x {
                for own in [moved.x, moved.centre().x, moved.right()] {
                    for (x, rect) in &self.xs {
                        if (own - x).abs() < 1e-6 {
                            let top = moved.y.min(rect.y);
                            let bottom = moved.bottom().max(rect.bottom());
                            guides.push(Guide {
                                from: Pt::new(*x, top),
                                to: Pt::new(*x, bottom),
                            });
                        }
                    }
                }
            }
            if !lock_y {
                for own in [moved.y, moved.centre().y, moved.bottom()] {
                    for (y, rect) in &self.ys {
                        if (own - y).abs() < 1e-6 {
                            let left = moved.x.min(rect.x);
                            let right = moved.right().max(rect.right());
                            guides.push(Guide {
                                from: Pt::new(left, *y),
                                to: Pt::new(right, *y),
                            });
                        }
                    }
                }
            }
            guides.dedup();
        }
        Preview {
            frames: self
                .items
                .iter()
                .map(|item| (item.key, item.frame.moved(by)))
                .collect(),
            guides,
            marquee: None,
        }
    }

    fn resize_to(&self, key: u64, handle: Handle, at: Pt, mods: Mods) -> Preview {
        let Some(grabbed) = self.items.iter().find(|item| item.key == key) else {
            return Preview::default();
        };
        if matches!(handle, Handle::Start | Handle::End) {
            let (start, end) = grabbed.ends();
            let (fixed, moved) = match handle {
                Handle::Start => (end, at),
                _ => (start, at),
            };
            let moved = if mods.shift {
                snap_angle(fixed, moved, 45.0)
            } else {
                moved
            };
            let (start, end) = match handle {
                Handle::Start => (moved, fixed),
                _ => (fixed, moved),
            };
            return Preview {
                frames: vec![(key, line_between(start, end))],
                ..Preview::default()
            };
        }
        let (scale_x, scale_y) = grabbed_scale(&grabbed.frame, handle, at, mods);
        Preview {
            frames: self
                .items
                .iter()
                .filter(|item| item.kind != Kind::Line || item.key == key)
                .map(|item| {
                    (
                        item.key,
                        scaled(&item.frame, handle, scale_x, scale_y, mods.ctrl),
                    )
                })
                .collect(),
            ..Preview::default()
        }
    }

    fn rotate_to(&self, key: u64, at: Pt, mods: Mods) -> Preview {
        let Some(grabbed) = self.items.iter().find(|item| item.key == key) else {
            return Preview::default();
        };
        let centre = grabbed.frame.centre();
        let angle = |p: Pt| {
            let d = p.minus(centre);
            d.y.atan2(d.x).to_degrees()
        };
        let mut turn = angle(at) - angle(self.start);
        if mods.shift {
            let wanted = ((grabbed.frame.rotation + turn) / 15.0).round() * 15.0;
            turn = wanted - grabbed.frame.rotation;
        }
        Preview {
            frames: self
                .items
                .iter()
                .filter(|item| item.kind == Kind::Box)
                .map(|item| {
                    let rotation = normal_angle(item.frame.rotation + turn);
                    (
                        item.key,
                        FrameBox {
                            rotation,
                            ..item.frame
                        },
                    )
                })
                .collect(),
            ..Preview::default()
        }
    }
}

/// The smallest shift within `reach` that brings one of `own` onto one of
/// `targets`.
fn nearest(own: &[f64], targets: &[(f64, Rect)], reach: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for value in own {
        for (target, _) in targets {
            let shift = target - value;
            if shift.abs() <= reach && best.is_none_or(|best| shift.abs() < best.abs()) {
                best = Some(shift);
            }
        }
    }
    best
}

/// An angle in degrees from 0 up to 360.
fn normal_angle(degrees: f64) -> f64 {
    let angle = degrees.rem_euclid(360.0);
    // Rounding can bring a hair under 360 up to it.
    if (360.0 - angle) < 1e-9 { 0.0 } else { angle }
}

/// `to`, moved round `from` onto the nearest multiple of `step` degrees.
fn snap_angle(from: Pt, to: Pt, step: f64) -> Pt {
    let d = to.minus(from);
    let length = d.length();
    let angle = (d.y.atan2(d.x).to_degrees() / step).round() * step;
    let (sin, cos) = angle.to_radians().sin_cos();
    Pt::new(from.x + length * cos, from.y + length * sin)
}

/// The upright frame of a line from `start` to `end`, mirrored to run that
/// way.
fn line_between(start: Pt, end: Pt) -> FrameBox {
    let bounds = Rect::spanning(start, end);
    FrameBox {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width,
        height: bounds.height,
        rotation: 0.0,
        flip_h: end.x < start.x,
        flip_v: end.y < start.y,
    }
}

/// How much the grabbed box grows each way, as a signed factor, with its
/// `handle` pulled to `at`: negative where it was pulled past the other
/// side.
fn grabbed_scale(frame: &FrameBox, handle: Handle, at: Pt, mods: Mods) -> (f64, f64) {
    let local = frame.local_point(at);
    let (pull_x, pull_y) = handle.pulls();
    let factor = |pull: i8, at: f64, size: f64| -> f64 {
        if pull == 0 || size <= f64::EPSILON {
            return 1.0;
        }
        let half = size / 2.0;
        // The grabbed side's distance from the side or centre that stays.
        let reach = match (pull, mods.ctrl) {
            (1, false) => at,
            (_, false) => size - at,
            (1, true) => (at - half) * 2.0,
            (_, true) => (half - at) * 2.0,
        };
        reach / size
    };
    let mut x = factor(pull_x, local.x, frame.width);
    let mut y = factor(pull_y, local.y, frame.height);
    if mods.shift && handle.is_corner() {
        // Both ways alike, by the way pulled further.
        let both = x.abs().max(y.abs());
        x = both.copysign(x);
        y = both.copysign(y);
    }
    (x, y)
}

/// `frame` grown `scale_x` and `scale_y` times by `handle`, the opposite
/// side staying, or the centre when `from_centre`; a negative factor
/// mirrors it, as pulling a side past the other does in PowerPoint.
fn scaled(
    frame: &FrameBox,
    handle: Handle,
    scale_x: f64,
    scale_y: f64,
    from_centre: bool,
) -> FrameBox {
    let (pull_x, pull_y) = handle.pulls();
    let (w, h) = (frame.width, frame.height);
    let (new_w, new_h) = ((w * scale_x).abs(), (h * scale_y).abs());
    // Where the new box's centre is, in the old box's own coordinates.
    let centre_along = |pull: i8, size: f64, scale: f64| -> f64 {
        let half = size / 2.0;
        match (pull, from_centre) {
            (0, _) | (_, true) => half,
            (1, false) => size * scale / 2.0,
            (_, false) => size - size * scale / 2.0,
        }
    };
    let centre = frame.page_point(Pt::new(
        centre_along(pull_x, w, scale_x),
        centre_along(pull_y, h, scale_y),
    ));
    let mut out = frame.centred(centre, new_w, new_h);
    if scale_x < 0.0 {
        out.flip_h = !out.flip_h;
    }
    if scale_y < 0.0 {
        out.flip_v = !out.flip_v;
    }
    out
}

/// The items a marquee takes: those wholly inside it.
pub fn inside(items: &[Item], area: Rect) -> Vec<u64> {
    items
        .iter()
        .filter(|item| area.holds(&item.frame.bounds()))
        .map(|item| item.key)
        .collect()
}

/// How the frames are drawn.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Frames, handle rims and the marquee's edge.
    pub accent: Hsla,
    /// Inside the handles.
    pub handle: Hsla,
    /// Smart guides.
    pub guide: Hsla,
    /// Inside the marquee.
    pub marquee: Hsla,
}

/// The places over the handles of the selected `items` where the pointer
/// becomes a resize arrow, made while the frame is laid out (prepaint) for
/// [`paint_selection`] to set.
pub fn handle_hitboxes(
    items: &[Item],
    view: &View,
    window: &mut Window,
) -> Vec<(Hitbox, CursorStyle)> {
    let reach = px(HANDLE_REACH);
    let mut hitboxes = Vec::new();
    for item in items {
        for (handle, place) in handles(item, view) {
            let centre = view.screen(place);
            let bounds = Bounds::new(centre - point(reach, reach), size(reach * 2.0, reach * 2.0));
            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            hitboxes.push((hitbox, handle.cursor(item.frame.rotation)));
        }
    }
    hitboxes
}

/// Draws the frames of the selected `items`, with their handles when
/// `with_handles`, and sets the pointer over the handles' `hitboxes`.
pub fn paint_selection(
    items: &[Item],
    with_handles: bool,
    hitboxes: &[(Hitbox, CursorStyle)],
    view: &View,
    look: &Look,
    window: &mut Window,
) {
    for item in items {
        if item.kind != Kind::Line {
            let corners = item.frame.corners().map(|corner| view.screen(corner));
            let mut frame = PathBuilder::stroke(px(1.0));
            frame.move_to(corners[0]);
            for corner in &corners[1..] {
                frame.line_to(*corner);
            }
            frame.close();
            if let Ok(path) = frame.build() {
                window.paint_path(path, look.accent);
            }
        }
        if !with_handles {
            continue;
        }
        let shown = handles(item, view);
        if let Some((_, rotate)) = shown.iter().find(|(handle, _)| *handle == Handle::Rotate) {
            // The stalk from the top edge up to the rotation handle.
            let top = view.screen(item.frame.page_point(Pt::new(item.frame.width / 2.0, 0.0)));
            let mut stalk = PathBuilder::stroke(px(1.0));
            stalk.move_to(top);
            stalk.line_to(view.screen(*rotate));
            if let Ok(path) = stalk.build() {
                window.paint_path(path, look.accent);
            }
        }
        for (handle, place) in shown {
            let centre = view.screen(place);
            if handle == Handle::Rotate {
                paint_rotate_handle(centre, look, window);
            } else {
                paint_circle(centre, HANDLE_RADIUS, look.handle, look.accent, window);
            }
        }
    }
    if with_handles {
        for (hitbox, cursor) in hitboxes {
            window.set_cursor_style(*cursor, hitbox);
        }
    }
}

/// Draws the guides a moved box lines up on, dashed.
pub fn paint_guides(guides: &[Guide], view: &View, look: &Look, window: &mut Window) {
    for guide in guides {
        let mut line = PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(3.0)]);
        line.move_to(view.screen(guide.from));
        line.line_to(view.screen(guide.to));
        if let Ok(path) = line.build() {
            window.paint_path(path, look.guide);
        }
    }
}

/// Draws a marquee.
pub fn paint_marquee(area: Rect, view: &View, look: &Look, window: &mut Window) {
    let corners = [
        Pt::new(area.x, area.y),
        Pt::new(area.right(), area.y),
        Pt::new(area.right(), area.bottom()),
        Pt::new(area.x, area.bottom()),
    ]
    .map(|corner| view.screen(corner));
    for stroke in [false, true] {
        let mut path = if stroke {
            PathBuilder::stroke(px(1.0))
        } else {
            PathBuilder::fill()
        };
        path.move_to(corners[0]);
        for corner in &corners[1..] {
            path.line_to(*corner);
        }
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, if stroke { look.accent } else { look.marquee });
        }
    }
}

/// A circle as four Bézier quarters.
fn circle(builder: &mut PathBuilder, centre: Point<Pixels>, radius: f32) {
    const K: f32 = 0.552_284_8;
    let (r, k) = (px(radius), px(radius * K));
    let (x, y) = (centre.x, centre.y);
    builder.move_to(point(x + r, y));
    builder.cubic_bezier_to(point(x, y + r), point(x + r, y + k), point(x + k, y + r));
    builder.cubic_bezier_to(point(x - r, y), point(x - k, y + r), point(x - r, y + k));
    builder.cubic_bezier_to(point(x, y - r), point(x - r, y - k), point(x - k, y - r));
    builder.cubic_bezier_to(point(x + r, y), point(x + k, y - r), point(x + r, y - k));
    builder.close();
}

pub fn paint_circle(
    centre: Point<Pixels>,
    radius: f32,
    inside: Hsla,
    rim: Hsla,
    window: &mut Window,
) {
    let mut fill = PathBuilder::fill();
    circle(&mut fill, centre, radius);
    if let Ok(path) = fill.build() {
        window.paint_path(path, inside);
    }
    let mut edge = PathBuilder::stroke(px(1.0));
    circle(&mut edge, centre, radius);
    if let Ok(path) = edge.build() {
        window.paint_path(path, rim);
    }
}

/// The rotation handle: a round arrow in a circle, as PowerPoint draws it.
fn paint_rotate_handle(centre: Point<Pixels>, look: &Look, window: &mut Window) {
    paint_circle(
        centre,
        HANDLE_RADIUS + 2.0,
        look.handle,
        look.accent,
        window,
    );
    // Three quarters of a small circle, from the top round to the left,
    // with an arrowhead at its end.
    let r = 3.0f32;
    let at = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        centre + point(px(r * cos), px(r * sin))
    };
    let mut arc = PathBuilder::stroke(px(1.2));
    arc.move_to(at(-90.0));
    let mut angle = -90.0f32;
    while angle < 180.0 {
        angle = (angle + 15.0).min(180.0);
        arc.line_to(at(angle));
    }
    if let Ok(path) = arc.build() {
        window.paint_path(path, look.accent);
    }
    let tip = at(-90.0);
    let mut head = PathBuilder::fill();
    head.move_to(tip + point(px(2.2), px(0.0)));
    head.line_to(tip + point(px(-1.2), px(-2.0)));
    head.line_to(tip + point(px(-1.2), px(2.0)));
    head.close();
    if let Ok(path) = head.build() {
        window.paint_path(path, look.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View {
            origin: point(px(100.0), px(50.0)),
            scale: 2.0,
        }
    }

    fn boxed(key: u64, x: f64, y: f64, width: f64, height: f64) -> Item {
        Item {
            key,
            frame: FrameBox {
                x,
                y,
                width,
                height,
                ..FrameBox::default()
            },
            kind: Kind::Box,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn a_turned_box_maps_to_and_from_its_own_coordinates() {
        let frame = FrameBox {
            x: 10.0,
            y: 20.0,
            width: 40.0,
            height: 20.0,
            rotation: 90.0,
            ..FrameBox::default()
        };
        // Turned a quarter clockwise, its top left corner is at the right
        // of the top.
        let corner = frame.page_point(Pt::new(0.0, 0.0));
        assert!(close(corner.x, 40.0) && close(corner.y, 10.0), "{corner:?}");
        let back = frame.local_point(corner);
        assert!(close(back.x, 0.0) && close(back.y, 0.0));
        let bounds = frame.bounds();
        assert!(close(bounds.width, 20.0) && close(bounds.height, 40.0));
        assert!(close(bounds.x, 20.0) && close(bounds.y, 10.0));
    }

    #[test]
    fn the_pointer_finds_handles_then_the_frontmost_item() {
        let items = [
            boxed(1, 0.0, 0.0, 100.0, 100.0),
            boxed(2, 50.0, 50.0, 100.0, 100.0),
        ];
        let view = view();
        // In both: the front one.
        assert_eq!(
            hit(&items, &[], view.screen(Pt::new(75.0, 75.0)), &view),
            Hit::Item(2)
        );
        assert_eq!(
            hit(&items, &[], view.screen(Pt::new(10.0, 10.0)), &view),
            Hit::Item(1)
        );
        assert_eq!(
            hit(&items, &[], view.screen(Pt::new(300.0, 10.0)), &view),
            Hit::Empty
        );
        // The back one's corner handle, once it is selected, over the front
        // one's body.
        assert_eq!(
            hit(&items, &[1], view.screen(Pt::new(100.0, 100.0)), &view),
            Hit::Handle(1, Handle::BottomRight)
        );
        // The rotation handle stands 22 pixels, 11 points, above the top.
        assert_eq!(
            hit(&items, &[1], view.screen(Pt::new(50.0, -11.0)), &view),
            Hit::Handle(1, Handle::Rotate)
        );
    }

    #[test]
    fn a_line_is_caught_near_it_and_has_two_ends() {
        let line = Item {
            key: 7,
            frame: FrameBox {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
                flip_h: true,
                ..FrameBox::default()
            },
            kind: Kind::Line,
        };
        let (start, end) = line.ends();
        assert_eq!((start, end), (Pt::new(100.0, 0.0), Pt::new(0.0, 100.0)));
        let view = view();
        assert_eq!(
            hit(&[line], &[], view.screen(Pt::new(51.0, 50.0)), &view),
            Hit::Item(7)
        );
        // A corner off the line is not on it.
        assert_eq!(
            hit(&[line], &[], view.screen(Pt::new(10.0, 10.0)), &view),
            Hit::Empty
        );
        let shown: Vec<Handle> = handles(&line, &view).into_iter().map(|(h, _)| h).collect();
        assert_eq!(shown, vec![Handle::Start, Handle::End]);
    }

    #[test]
    fn moving_snaps_to_the_page_centre_and_shows_the_guide() {
        let page = Rect::new(0.0, 0.0, 400.0, 300.0);
        let item = boxed(1, 10.0, 10.0, 100.0, 50.0);
        let gesture = Gesture::moving(Pt::new(20.0, 20.0), vec![item], &[], page);
        let view = view();
        // Its centre goes to x 148 by the pointer, 2 points from the page's
        // 200: it snaps there.
        let preview = gesture.update(Pt::new(158.0, 47.0), Mods::default(), &view);
        let (_, frame) = preview.frames[0];
        assert!(close(frame.x + 50.0, 200.0), "{frame:?}");
        assert!(close(frame.y, 37.0));
        assert!(preview.guides.contains(&Guide {
            from: Pt::new(200.0, 0.0),
            to: Pt::new(200.0, 300.0),
        }));
        // Alt moves it freely.
        let free = gesture.update(
            Pt::new(158.0, 47.0),
            Mods {
                alt: true,
                ..Mods::default()
            },
            &view,
        );
        assert!(close(free.frames[0].1.x, 148.0));
        assert!(free.guides.is_empty());
        // Shift keeps it on the axis it went further along.
        let level = gesture.update(
            Pt::new(80.0, 30.0),
            Mods {
                shift: true,
                alt: true,
                ..Mods::default()
            },
            &view,
        );
        assert!(close(level.frames[0].1.y, 10.0) && close(level.frames[0].1.x, 70.0));
    }

    #[test]
    fn moving_lines_up_with_another_items_edge() {
        let page = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let other = boxed(2, 300.0, 400.0, 50.0, 50.0);
        let item = boxed(1, 0.0, 0.0, 40.0, 40.0);
        let gesture = Gesture::moving(Pt::new(0.0, 0.0), vec![item], &[other], page);
        // Its top goes to 402: it lines up with the other's top at 400.
        let preview = gesture.update(Pt::new(100.0, 402.0), Mods::default(), &view());
        assert!(close(preview.frames[0].1.y, 400.0));
        assert!(
            preview
                .guides
                .iter()
                .any(|g| close(g.from.y, 400.0) && close(g.to.y, 400.0))
        );
    }

    #[test]
    fn a_corner_resizes_from_the_opposite_one_and_shift_keeps_proportions() {
        let item = boxed(1, 0.0, 0.0, 100.0, 50.0);
        let gesture = Gesture::resizing(Pt::new(100.0, 50.0), 1, Handle::BottomRight, vec![item]);
        let plain = gesture.update(Pt::new(150.0, 60.0), Mods::default(), &view());
        assert_eq!(
            plain.frames[0].1,
            FrameBox {
                width: 150.0,
                height: 60.0,
                ..FrameBox::default()
            }
        );
        let even = gesture.update(
            Pt::new(150.0, 60.0),
            Mods {
                shift: true,
                ..Mods::default()
            },
            &view(),
        );
        let frame = even.frames[0].1;
        assert!(
            close(frame.width, 150.0) && close(frame.height, 75.0),
            "{frame:?}"
        );
        // Ctrl grows it about its centre.
        let centred = gesture.update(
            Pt::new(110.0, 50.0),
            Mods {
                ctrl: true,
                ..Mods::default()
            },
            &view(),
        );
        let frame = centred.frames[0].1;
        assert!(
            close(frame.x, -10.0) && close(frame.width, 120.0),
            "{frame:?}"
        );
        assert!(close(frame.y, 0.0) && close(frame.height, 50.0));
    }

    #[test]
    fn pulling_a_side_past_the_other_mirrors_the_box() {
        let item = boxed(1, 0.0, 0.0, 100.0, 50.0);
        let gesture = Gesture::resizing(Pt::new(100.0, 25.0), 1, Handle::Right, vec![item]);
        let frame = gesture
            .update(Pt::new(-20.0, 25.0), Mods::default(), &view())
            .frames[0]
            .1;
        assert!(
            close(frame.x, -20.0) && close(frame.width, 20.0),
            "{frame:?}"
        );
        assert!(frame.flip_h && !frame.flip_v);
    }

    #[test]
    fn a_turned_box_resizes_along_its_own_sides() {
        let mut item = boxed(1, 0.0, 0.0, 100.0, 50.0);
        item.frame.rotation = 90.0;
        // Turned a quarter, its right side faces down: pulling it down
        // widens the box, and its left side stays where it was.
        let left = item.frame.page_point(Pt::new(0.0, 25.0));
        let gesture = Gesture::resizing(Pt::new(50.0, 75.0), 1, Handle::Right, vec![item]);
        let frame = gesture
            .update(Pt::new(50.0, 95.0), Mods::default(), &view())
            .frames[0]
            .1;
        assert!(
            close(frame.width, 120.0) && close(frame.height, 50.0),
            "{frame:?}"
        );
        assert!(close(frame.rotation, 90.0));
        let still = frame.page_point(Pt::new(0.0, 25.0));
        assert!(
            close(still.x, left.x) && close(still.y, left.y),
            "{still:?} {left:?}"
        );
    }

    #[test]
    fn every_selected_box_resizes_alike() {
        let items = vec![
            boxed(1, 0.0, 0.0, 100.0, 50.0),
            boxed(2, 200.0, 0.0, 40.0, 40.0),
        ];
        let gesture = Gesture::resizing(Pt::new(100.0, 25.0), 1, Handle::Right, items);
        let preview = gesture.update(Pt::new(150.0, 25.0), Mods::default(), &view());
        assert_eq!(preview.frames.len(), 2);
        let second = preview.frames[1].1;
        // Half as wide again, from its own left side.
        assert!(
            close(second.x, 200.0) && close(second.width, 60.0),
            "{second:?}"
        );
        assert!(close(second.height, 40.0));
    }

    #[test]
    fn turning_follows_the_pointer_and_shift_takes_fifteen_degrees() {
        let item = boxed(1, 0.0, 0.0, 100.0, 100.0);
        // From straight above the centre to straight right of it: a
        // quarter turn clockwise.
        let gesture = Gesture::resizing(Pt::new(50.0, -20.0), 1, Handle::Rotate, vec![item]);
        let turned = gesture.update(Pt::new(120.0, 50.0), Mods::default(), &view());
        assert!(close(turned.frames[0].1.rotation, 90.0));
        let stepped = gesture.update(
            Pt::new(120.0, 40.0),
            Mods {
                shift: true,
                ..Mods::default()
            },
            &view(),
        );
        let rotation = stepped.frames[0].1.rotation;
        assert!(close(rotation % 15.0, 0.0), "{rotation}");
        // Back past the start goes round from 360.
        let back = gesture.update(Pt::new(30.0, -20.0), Mods::default(), &view());
        assert!(back.frames[0].1.rotation > 300.0);
    }

    #[test]
    fn a_line_end_moves_alone_and_shift_keeps_it_to_45_degrees() {
        let line = Item {
            key: 1,
            frame: FrameBox {
                width: 100.0,
                height: 0.0,
                ..FrameBox::default()
            },
            kind: Kind::Line,
        };
        let gesture = Gesture::resizing(Pt::new(100.0, 0.0), 1, Handle::End, vec![line]);
        let frame = gesture
            .update(Pt::new(-50.0, 30.0), Mods::default(), &view())
            .frames[0]
            .1;
        assert!(frame.flip_h && !frame.flip_v);
        assert!(close(frame.x, -50.0) && close(frame.width, 50.0) && close(frame.height, 30.0));
        let level = gesture
            .update(
                Pt::new(150.0, 8.0),
                Mods {
                    shift: true,
                    ..Mods::default()
                },
                &view(),
            )
            .frames[0]
            .1;
        assert!(close(level.height, 0.0), "{level:?}");
    }

    #[test]
    fn a_marquee_takes_what_lies_wholly_inside() {
        let items = [
            boxed(1, 10.0, 10.0, 20.0, 20.0),
            boxed(2, 25.0, 25.0, 50.0, 50.0),
        ];
        let gesture = Gesture::marquee(Pt::new(0.0, 0.0));
        let preview = gesture.update(Pt::new(40.0, 40.0), Mods::default(), &view());
        let area = preview.marquee.unwrap();
        assert_eq!(inside(&items, area), vec![1]);
    }

    #[test]
    fn handle_cursors_turn_with_the_box() {
        assert_eq!(Handle::Right.cursor(0.0), CursorStyle::ResizeLeftRight);
        assert_eq!(Handle::Right.cursor(90.0), CursorStyle::ResizeUpDown);
        assert_eq!(
            Handle::BottomRight.cursor(0.0),
            CursorStyle::ResizeUpLeftDownRight
        );
        assert_eq!(
            Handle::TopRight.cursor(0.0),
            CursorStyle::ResizeUpRightDownLeft
        );
    }
}
