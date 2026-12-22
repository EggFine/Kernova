//! Affine transforms, in points with y going down.

/// An affine transform `[a, b, c, d, e, f]`: `x' = a x + c y + e`,
/// `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f32; 6]);

impl Default for Affine {
    fn default() -> Self {
        Affine::IDENTITY
    }
}

impl Affine {
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn translate(x: f32, y: f32) -> Self {
        Affine([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub fn scale(x: f32, y: f32) -> Self {
        Affine([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    /// Clockwise, as seen on the page.
    pub fn rotate(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Affine([cos, sin, -sin, cos, 0.0, 0.0])
    }

    /// Slants by the given angles: x moves with y, and y with x.
    pub fn skew(x_degrees: f32, y_degrees: f32) -> Self {
        Affine([
            1.0,
            y_degrees.to_radians().tan(),
            x_degrees.to_radians().tan(),
            1.0,
            0.0,
            0.0,
        ])
    }

    /// `self` after `other`.
    pub fn then(self, other: Affine) -> Affine {
        let [a, b, c, d, e, f] = self.0;
        let [p, q, r, s, t, u] = other.0;
        Affine([
            a * p + c * q,
            b * p + d * q,
            a * r + c * s,
            b * r + d * s,
            a * t + c * u + e,
            b * t + d * u + f,
        ])
    }

    /// Where `(x, y)` goes.
    pub fn apply(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// The transform that undoes this one, unless this one flattens
    /// everything onto a line or a point.
    pub fn inverse(self) -> Option<Affine> {
        let [a, b, c, d, e, f] = self.0;
        let determinant = a * d - b * c;
        if !determinant.is_finite() || determinant.abs() < 1e-12 {
            return None;
        }
        let i = 1.0 / determinant;
        Some(Affine([
            d * i,
            -b * i,
            -c * i,
            a * i,
            (c * f - d * e) * i,
            (b * e - a * f) * i,
        ]))
    }

    /// How much lengths grow, on average over directions: the square root
    /// of the determinant's size.
    pub fn uniform_scale(self) -> f32 {
        let [a, b, c, d, _, _] = self.0;
        (a * d - b * c).abs().sqrt()
    }

    /// Whether it only moves and scales, keeping the axes and their
    /// directions: no turn, no mirror.
    pub fn is_upright(self) -> bool {
        let [a, b, c, d, _, _] = self.0;
        b.abs() < 1e-4 && c.abs() < 1e-4 && a > 0.0 && d > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inverse_undoes_a_transform() {
        let there = Affine::translate(30.0, -4.0)
            .then(Affine::rotate(33.0))
            .then(Affine::scale(-2.0, 0.5));
        let back = there.inverse().unwrap();
        let (x, y) = there.apply(7.0, 11.0);
        let (x, y) = back.apply(x, y);
        assert!((x - 7.0).abs() < 1e-3 && (y - 11.0).abs() < 1e-3);
        assert_eq!(Affine::scale(0.0, 1.0).inverse(), None);
    }
}
