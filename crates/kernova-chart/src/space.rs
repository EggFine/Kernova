//! The box a chart in three dimensions stands in: how it is turned, and
//! where its places come on the page.

use crate::model::View;
use kernova_drawing::Rect;

/// A place in the box or a direction: along it, up it, and into it.
pub(crate) type Vec3 = [f64; 3];

pub(crate) fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn less(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn unit(a: Vec3) -> Vec3 {
    let length = dot(a, a).sqrt();
    if length > 0.0 {
        a.map(|part| part / length)
    } else {
        a
    }
}

/// The middle of some places.
pub(crate) fn middle(places: &[Vec3]) -> Vec3 {
    let mut sum = [0.0; 3];
    for place in places {
        for (sum, part) in sum.iter_mut().zip(place) {
            *sum += part;
        }
    }
    sum.map(|sum| sum / places.len().max(1) as f64)
}

/// The direction a flat piece faces, or the opposite one; corners that fall
/// together do no harm.
pub(crate) fn normal(corners: &[Vec3]) -> Vec3 {
    let mut sum = [0.0; 3];
    for (i, a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        sum[0] += (a[1] - b[1]) * (a[2] + b[2]);
        sum[1] += (a[2] - b[2]) * (a[0] + b[0]);
        sum[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    unit(sum)
}

/// What the box holds, which is what its sides are measured by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Proportions {
    /// Its depth against the length of its axis of categories.
    pub depth: f64,
    /// Categories one above another, rather than side by side.
    pub sideways: bool,
}

#[derive(Clone, Copy, Debug)]
enum Way {
    /// The front upright and square, what is behind it off to a side: by so
    /// much to the right and up for each step into the box.
    Slanted { right: f64, up: f64, behind: bool },
    /// Turned about the upright and then tipped, seen from so far away.
    Turned {
        yaw: (f64, f64),
        tip: (f64, f64),
        away: Option<f64>,
    },
}

/// The box on the page.
#[derive(Clone, Debug)]
pub(crate) struct Space {
    /// How wide, high and deep it is.
    pub size: Vec3,
    way: Way,
    scale: f64,
    x: f64,
    y: f64,
    /// Where it is seen from.
    eye: Vec3,
    /// Where the light comes from.
    light: Vec3,
    /// How the light falls on what faces the viewer.
    front: f64,
}

impl Space {
    /// The box as it fills `room`, as far as its view lets it.
    pub fn new(view: &View, proportions: Proportions, room: Rect) -> Space {
        let rotation = f64::from(view.rotation).rem_euclid(360.0);
        let elevation = f64::from(view.elevation).clamp(-90.0, 90.0);
        let deep = proportions.depth.clamp(0.02, 20.0);
        let (wide, high) = (
            f64::from(room.width.max(1.0)),
            f64::from(room.height.max(1.0)),
        );
        let set = view.height.map(|height| f64::from(height).clamp(0.05, 5.0));
        let quarters = (rotation / 90.0).round() as i32 % 4;
        if view.right_angles {
            let behind = (90.0..270.0).contains(&rotation) && rotation != 90.0;
            let turned = if behind { rotation - 180.0 } else { rotation };
            let (right, up) = (turned.to_radians().sin(), elevation.to_radians().sin());
            let mut size = if proportions.sideways {
                let long = high / (1.0 + up.abs() * deep);
                [0.0, long, long * deep]
            } else {
                let long = wide / (1.0 + right.abs() * deep);
                [long, 0.0, long * deep]
            };
            // However deep it is, there is room left for its front.
            for (share, whole) in [(right.abs(), wide), (up.abs(), high)] {
                if share > 0.0 {
                    size[2] = size[2].min(whole * 0.5 / share);
                }
            }
            size[0] = wide - right.abs() * size[2];
            size[1] = high - up.abs() * size[2];
            if let Some(set) = set {
                let wanted = size[0] * set;
                if wanted < size[1] {
                    size[1] = wanted;
                } else {
                    let share = high / (wanted + up.abs() * size[2]);
                    size = [size[0] * share, wanted * share, size[2] * share];
                }
            }
            let eye = [right * 1e5, up * 1e5, -1e5];
            let way = Way::Slanted { right, up, behind };
            return Space::placed(size, way, eye, if behind { 2 } else { 0 }, room);
        }
        let (yaw, tip) = (
            rotation.to_radians().sin_cos(),
            elevation.to_radians().sin_cos(),
        );
        // Twice the angle, as files have it.
        let angle = f64::from(view.perspective).clamp(0.0, 240.0) / 2.0;
        let made = |size: Vec3| {
            let around = dot(size, size).sqrt() / 2.0;
            let away = (angle > 0.05).then(|| around / (angle / 2.0).to_radians().tan().min(1.2));
            let far = away.map_or(1e5, |away| away.max(around * 1.05));
            let away = away.map(|_| far);
            // Back from where one looks to the box's own directions.
            let level = -far * tip.1;
            let eye = [
                size[0] / 2.0 - level * yaw.0,
                size[1] / 2.0 + far * tip.0,
                size[2] / 2.0 + level * yaw.1,
            ];
            Space::placed(size, Way::Turned { yaw, tip, away }, eye, quarters, room)
        };
        let sized = |height: f64, deep: f64| {
            if proportions.sideways {
                [1.0, height, height * deep]
            } else {
                [1.0, height, deep]
            }
        };
        // Straight from above only its floor is seen, which can fill the
        // room.
        if elevation.abs() > 89.0 && (rotation % 90.0) == 0.0 {
            let deep = if quarters % 2 == 0 {
                high / wide
            } else {
                wide / high
            };
            return made([1.0, 0.5, deep]);
        }
        if let Some(set) = set {
            return made(sized(set, deep));
        }
        // As high as makes it fill the room both ways.
        let (mut low, mut most) = (0.38f64, 1.6f64);
        for _ in 0..24 {
            let height = (low + most) / 2.0;
            let space = made(sized(height, deep));
            let at = space.bounds();
            if f64::from(at.height) * wide < f64::from(at.width) * high {
                low = height;
            } else {
                most = height;
            }
        }
        made(sized(low, deep))
    }

    fn placed(size: Vec3, way: Way, eye: Vec3, quarters: i32, room: Rect) -> Space {
        // From above, the left and the front, whichever side that is.
        let light = unit([-0.35, 0.85, -0.6]);
        let light = (0..quarters).fold(light, |[x, y, z], _| [-z, y, x]);
        let toward = (0..quarters).fold([0.0, 0.0, -1.0], |[x, y, z], _| [-z, y, x]);
        let mut space = Space {
            size,
            way,
            scale: 1.0,
            x: 0.0,
            y: 0.0,
            eye,
            light,
            front: dot(light, toward),
        };
        let at = space.bounds();
        let share = (room.width / at.width.max(1e-6)).min(room.height / at.height.max(1e-6));
        space.scale = f64::from(share);
        let at = space.bounds();
        let (cx, cy) = room.center();
        space.x += f64::from(cx - at.center().0);
        space.y += f64::from(cy - at.center().1);
        space
    }

    /// Where a place is on the page.
    pub fn page(&self, place: Vec3) -> (f32, f32) {
        let (x, up) = match self.way {
            Way::Slanted { right, up, behind } => {
                let [x, y, z] = if behind {
                    [self.size[0] - place[0], place[1], self.size[2] - place[2]]
                } else {
                    place
                };
                (x + right * z, y + up * z)
            }
            Way::Turned { yaw, tip, away } => {
                let [x, y, z] = less(place, self.size.map(|side| side / 2.0));
                let (x, z) = (x * yaw.1 + z * yaw.0, z * yaw.1 - x * yaw.0);
                let (y, z) = (y * tip.1 + z * tip.0, z * tip.1 - y * tip.0);
                let nearer = away.map_or(1.0, |away| away / (away + z).max(away * 0.02));
                (x * nearer, y * nearer)
            }
        };
        (
            (self.x + x * self.scale) as f32,
            (self.y - up * self.scale) as f32,
        )
    }

    /// The box around the whole of it.
    pub fn bounds(&self) -> Rect {
        let [w, h, d] = self.size;
        let mut ends = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for x in [0.0, w] {
            for y in [0.0, h] {
                for z in [0.0, d] {
                    let (px, py) = self.page([x, y, z]);
                    ends = [
                        ends[0].min(px),
                        ends[1].min(py),
                        ends[2].max(px),
                        ends[3].max(py),
                    ];
                }
            }
        }
        Rect::new(ends[0], ends[1], ends[2] - ends[0], ends[3] - ends[1])
    }

    /// The box's front where that is square to the page, and otherwise what
    /// is as large as it looks.
    pub fn front(&self) -> Rect {
        let [w, h, d] = self.size;
        let near = if self.is_far(2, d) { 0.0 } else { d };
        let (a, b) = (self.page([0.0, 0.0, near]), self.page([w, h, near]));
        Rect::new(
            a.0.min(b.0),
            a.1.min(b.1),
            (a.0 - b.0).abs().max(1.0),
            (a.1 - b.1).abs().max(1.0),
        )
    }

    /// The side along an axis whose foot is lowest on the page: the near one,
    /// or from below the far one.
    pub fn lowest(&self, axis: usize) -> f64 {
        let (far, near) = self.sides(axis);
        if self.is_far(1, 0.0) { near } else { far }
    }

    /// Whether one looks straight down on it.
    pub fn is_level(&self) -> bool {
        matches!(self.way, Way::Turned { tip, .. } if tip.1.abs() < 0.02)
    }

    /// Whether the front is square to the page.
    pub fn is_square(&self) -> bool {
        matches!(self.way, Way::Slanted { .. })
    }

    /// Whether the side of the box at `at` along an axis is the one further
    /// away.
    pub fn is_far(&self, axis: usize, at: f64) -> bool {
        let middle = self.size[axis] / 2.0;
        (at > middle) != (self.eye[axis] >= middle)
    }

    /// The far side along an axis, and the near one.
    pub fn sides(&self, axis: usize) -> (f64, f64) {
        if self.is_far(axis, 0.0) {
            (0.0, self.size[axis])
        } else {
            (self.size[axis], 0.0)
        }
    }

    /// Whether a flat piece that faces `outward` shows that side.
    pub fn is_seen(&self, corner: Vec3, outward: Vec3) -> bool {
        dot(less(self.eye, corner), outward) > 1e-9
    }

    /// How much lighter or darker what faces `outward` is than what faces
    /// the viewer.
    pub fn shade(&self, outward: Vec3) -> f32 {
        let more = dot(outward, self.light) - self.front;
        let shade = if more > 0.0 { more * 0.75 } else { more * 0.34 };
        shade.clamp(-0.5, 0.3) as f32
    }

    /// How far a stretch along each axis is from the viewer: of two stretches
    /// that do not run into each other, the further one is drawn first.
    pub fn distance(&self, low: Vec3, high: Vec3) -> Vec3 {
        std::array::from_fn(|axis| {
            let eye = self.eye[axis];
            (low[axis] - eye).max(eye - high[axis]).max(0.0)
        })
    }

    /// Across the page to the left, and level towards the viewer.
    pub fn across(&self) -> (Vec3, Vec3) {
        match self.way {
            Way::Slanted { behind: false, .. } => ([-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            Way::Slanted { behind: true, .. } => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            Way::Turned { yaw, .. } => ([-yaw.1, 0.0, -yaw.0], [yaw.0, 0.0, -yaw.1]),
        }
    }
}

/// The corners of the smallest shape without dents around some places.
pub(crate) fn hull(places: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut places = places.to_vec();
    places.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    places.dedup();
    if places.len() < 3 {
        return places;
    }
    let turn = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    let mut around: Vec<(f32, f32)> = Vec::new();
    for back in [false, true] {
        let start = around.len();
        let mut add = |place: (f32, f32)| {
            while around.len() >= start + 2
                && turn(around[around.len() - 2], around[around.len() - 1], place) <= 0.0
            {
                around.pop();
            }
            around.push(place);
        };
        if back {
            places.iter().rev().for_each(|place| add(*place));
        } else {
            places.iter().for_each(|place| add(*place));
        }
        around.pop();
    }
    around
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVEN: Proportions = Proportions {
        depth: 0.5,
        sideways: false,
    };

    #[test]
    fn a_slanted_box_fills_its_room_with_a_square_front() {
        let room = Rect::new(10.0, 20.0, 400.0, 200.0);
        let space = Space::new(&View::default(), EVEN, room);
        let at = space.bounds();
        assert!((at.width - 400.0).abs() < 0.1 && (at.height - 200.0).abs() < 0.1);
        let front = space.front();
        assert!((front.x - 10.0).abs() < 0.1 && (front.bottom() - 220.0).abs() < 0.1);
        // The left wall and the back one are behind what stands in it.
        assert!(space.is_far(0, 0.0) && space.is_far(2, space.size[2]));
        assert!(space.is_far(1, 0.0));
        // Turned the other way, the right wall is.
        let view = View {
            rotation: 340.0,
            ..View::default()
        };
        let space = Space::new(&view, EVEN, room);
        assert!(!space.is_far(0, 0.0));
        assert!((space.front().right() - 410.0).abs() < 0.1);
    }

    #[test]
    fn a_turned_box_is_seen_from_its_corner() {
        let view = View {
            right_angles: false,
            ..View::default()
        };
        let room = Rect::new(0.0, 0.0, 400.0, 220.0);
        let space = Space::new(&view, EVEN, room);
        let at = space.bounds();
        assert!(at.width <= 400.1 && at.height <= 220.1);
        assert!(at.width > 399.0 && at.height > 215.0, "{at:?}");
        let [w, h, d] = space.size;
        // The corner in front at the right is the nearest: it is lower on
        // the page than the one at the left.
        assert!(space.page([w, 0.0, 0.0]).1 > space.page([0.0, 0.0, 0.0]).1);
        assert!(space.is_seen([w, 0.0, 0.0], [1.0, 0.0, 0.0]));
        assert!(!space.is_seen([0.0, 0.0, 0.0], [-1.0, 0.0, 0.0]));
        assert!(space.is_seen([0.0, h, d], [0.0, 1.0, 0.0]));
        // Lighter above, darker at the side, the front as it is.
        assert!(space.shade([0.0, 1.0, 0.0]) > 0.1);
        assert!(space.shade([1.0, 0.0, 0.0]) < -0.15);
        assert!(space.shade([0.0, 0.0, -1.0]).abs() < 1e-3);
    }

    #[test]
    fn the_shape_around_places_has_no_dents() {
        let places = [(0.0, 0.0), (4.0, 0.0), (2.0, 1.0), (4.0, 4.0), (0.0, 4.0)];
        assert_eq!(hull(&places).len(), 4);
    }
}
