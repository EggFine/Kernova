//! Where shapes are: their frames, and frames inside groups.

use crate::affine::Affine;
use crate::style::points;
use serde::{Deserialize, Serialize};

/// Where a shape is, in EMU (914 400 to the inch, 12 700 to the point) from
/// the top left corner of what it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Frame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    /// Clockwise about the frame's centre, in degrees.
    #[serde(skip_serializing_if = "is_zero")]
    pub rotation: f64,
    /// Mirrored left to right, before the rotation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flip_h: bool,
    /// Mirrored top to bottom, before the rotation.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flip_v: bool,
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

impl Frame {
    /// An unrotated frame.
    pub fn new(x: i64, y: i64, width: i64, height: i64) -> Self {
        Frame {
            x,
            y,
            width,
            height,
            ..Frame::default()
        }
    }

    /// The size in points.
    pub fn size(&self) -> (f32, f32) {
        (points(self.width).max(0.0), points(self.height).max(0.0))
    }

    /// From the shape's own coordinates, `(0, 0)` to its size, to those it
    /// is placed in; in points.
    pub fn transform(&self) -> Affine {
        let (width, height) = self.size();
        let rotation = if self.rotation.is_finite() {
            self.rotation as f32
        } else {
            0.0
        };
        Affine::translate(points(self.x) + width / 2.0, points(self.y) + height / 2.0)
            .then(Affine::rotate(rotation))
            .then(Affine::scale(
                if self.flip_h { -1.0 } else { 1.0 },
                if self.flip_v { -1.0 } else { 1.0 },
            ))
            .then(Affine::translate(-width / 2.0, -height / 2.0))
    }

    /// The same for the shape's text, which mirroring does not turn
    /// backwards; mirrored top to bottom it is upside down, as PowerPoint
    /// writes it.
    pub fn text_transform(&self) -> Affine {
        Frame {
            rotation: self.rotation + if self.flip_v { 180.0 } else { 0.0 },
            flip_h: false,
            flip_v: false,
            ..*self
        }
        .transform()
    }
}

/// A group's place, and the coordinates its members' frames are in: the
/// rectangle at `inner` fills the group's frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupFrame {
    pub frame: Frame,
    pub inner_x: i64,
    pub inner_y: i64,
    pub inner_width: i64,
    pub inner_height: i64,
}

impl GroupFrame {
    /// A group around members whose frames are where the group itself is.
    pub fn around(frame: Frame) -> Self {
        GroupFrame {
            frame,
            inner_x: frame.x,
            inner_y: frame.y,
            inner_width: frame.width,
            inner_height: frame.height,
        }
    }

    /// A member's frame in the coordinates the group's own frame is in: as
    /// Office draws it, moved, scaled, mirrored and turned with the group
    /// but never slanted.
    pub fn place(&self, member: &Frame) -> Frame {
        let group = &self.frame;
        let scale = |outer: i64, inner: i64| {
            if inner > 0 {
                outer as f64 / inner as f64
            } else {
                1.0
            }
        };
        let sx = scale(group.width, self.inner_width);
        let sy = scale(group.height, self.inner_height);
        let center = |start: i64, length: i64| start as f64 + length as f64 / 2.0;
        // The member's middle from the group's, in the group's own size.
        let mut dx = (center(member.x, member.width) - center(self.inner_x, self.inner_width)) * sx;
        let mut dy =
            (center(member.y, member.height) - center(self.inner_y, self.inner_height)) * sy;
        // A member lying on its side takes the other direction's scale.
        let turned = member.rotation.rem_euclid(180.0);
        let on_side = (45.0..135.0).contains(&turned);
        let (width, height) = if on_side {
            (member.width as f64 * sy, member.height as f64 * sx)
        } else {
            (member.width as f64 * sx, member.height as f64 * sy)
        };
        // Each mirror turns the member's rotation the other way round.
        let mut rotation = member.rotation;
        if group.flip_h {
            dx = -dx;
            rotation = -rotation;
        }
        if group.flip_v {
            dy = -dy;
            rotation = -rotation;
        }
        let (sin, cos) = group.rotation.to_radians().sin_cos();
        let x = center(group.x, group.width) + dx * cos - dy * sin;
        let y = center(group.y, group.height) + dx * sin + dy * cos;
        Frame {
            x: (x - width / 2.0).round() as i64,
            y: (y - height / 2.0).round() as i64,
            width: width.round() as i64,
            height: height.round() as i64,
            rotation: (rotation + group.rotation).rem_euclid(360.0),
            flip_h: member.flip_h != group.flip_h,
            flip_v: member.flip_v != group.flip_v,
        }
    }

    /// The other way: the frame a member needs in the group's coordinates
    /// to be at `placed` outside it.
    pub fn unplace(&self, placed: &Frame) -> Frame {
        let group = &self.frame;
        // Undoing a group is placing in the group turned inside out.
        let center = |start: i64, length: i64| start as f64 + length as f64 / 2.0;
        let scale = |inner: i64, outer: i64| {
            if outer > 0 {
                inner as f64 / outer as f64
            } else {
                1.0
            }
        };
        let sx = scale(self.inner_width, group.width);
        let sy = scale(self.inner_height, group.height);
        let dx = center(placed.x, placed.width) - center(group.x, group.width);
        let dy = center(placed.y, placed.height) - center(group.y, group.height);
        let (sin, cos) = (-group.rotation).to_radians().sin_cos();
        let (mut dx, mut dy) = (dx * cos - dy * sin, dx * sin + dy * cos);
        let mut rotation = placed.rotation - group.rotation;
        if group.flip_h {
            dx = -dx;
            rotation = -rotation;
        }
        if group.flip_v {
            dy = -dy;
            rotation = -rotation;
        }
        let on_side = (45.0..135.0).contains(&rotation.rem_euclid(180.0));
        let (width, height) = if on_side {
            (placed.width as f64 * sy, placed.height as f64 * sx)
        } else {
            (placed.width as f64 * sx, placed.height as f64 * sy)
        };
        let x = center(self.inner_x, self.inner_width) + dx * sx;
        let y = center(self.inner_y, self.inner_height) + dy * sy;
        Frame {
            x: (x - width / 2.0).round() as i64,
            y: (y - height / 2.0).round() as i64,
            width: width.round() as i64,
            height: height.round() as i64,
            rotation: rotation.rem_euclid(360.0),
            flip_h: placed.flip_h != group.flip_h,
            flip_v: placed.flip_v != group.flip_v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PT: i64 = 12_700;

    #[test]
    fn members_scale_with_their_group() {
        let group = GroupFrame {
            frame: Frame::new(100 * PT, 100 * PT, 200 * PT, 100 * PT),
            inner_x: 0,
            inner_y: 0,
            inner_width: 100 * PT,
            inner_height: 100 * PT,
        };
        let placed = group.place(&Frame::new(50 * PT, 50 * PT, 50 * PT, 50 * PT));
        assert_eq!(placed, Frame::new(200 * PT, 150 * PT, 100 * PT, 50 * PT));
    }

    #[test]
    fn a_member_goes_where_its_groups_transform_takes_it() {
        // Without uneven scales, a member's own transform after placing is
        // the group's after the member's.
        let mut frame = Frame::new(40 * PT, 10 * PT, 200 * PT, 120 * PT);
        frame.rotation = 30.0;
        frame.flip_h = true;
        let group = GroupFrame::around(frame);
        let mut member = Frame::new(60 * PT, 30 * PT, 40 * PT, 20 * PT);
        member.rotation = 20.0;
        let placed = group.place(&member).transform();
        let outer = frame.transform().then(Affine::translate(-40.0, -10.0));
        let inner = member.transform();
        for (x, y) in [(0.0, 0.0), (40.0, 0.0), (13.0, 20.0)] {
            let (ax, ay) = placed.apply(x, y);
            let (bx, by) = inner.apply(x, y);
            let (bx, by) = outer.apply(bx, by);
            assert!((ax - bx).abs() < 0.01 && (ay - by).abs() < 0.01);
        }
    }

    #[test]
    fn unplacing_undoes_placing() {
        let mut frame = Frame::new(40 * PT, 10 * PT, 200 * PT, 60 * PT);
        frame.rotation = 75.0;
        frame.flip_v = true;
        let group = GroupFrame {
            frame,
            inner_x: 5 * PT,
            inner_y: 7 * PT,
            inner_width: 100 * PT,
            inner_height: 90 * PT,
        };
        for rotation in [0.0, 20.0, 90.0, 200.0] {
            let mut member = Frame::new(20 * PT, 30 * PT, 40 * PT, 25 * PT);
            member.rotation = rotation;
            member.flip_h = true;
            let back = group.unplace(&group.place(&member));
            assert!((back.x - member.x).abs() <= 2 && (back.y - member.y).abs() <= 2);
            assert!((back.width - member.width).abs() <= 2);
            assert!((back.rotation - member.rotation).abs() < 1e-6);
            assert_eq!((back.flip_h, back.flip_v), (true, false));
        }
    }
}
