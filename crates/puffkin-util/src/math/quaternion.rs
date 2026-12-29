//! The functions of JOML's `Quaternionf` and `Vector3f` that vanilla's server uses, with the same
//! rounding.

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::ops::Mul;

use super::vector3::Vector3;

/// JOML's `Math.sin` and `Math.cosFromSin`.
#[must_use]
pub fn sin_cos(angle: f32) -> (f32, f32) {
    let sin = f64::from(angle).sin() as f32;
    let cos = (1.0 - sin * sin).sqrt();
    let turned = angle + FRAC_PI_2;
    let mut turned = turned - (turned / TAU).trunc() * TAU;
    if turned < 0.0 {
        turned += TAU;
    }
    (sin, if turned >= PI { -cos } else { cos })
}

/// JOML's `Vector3f.normalize`.
#[must_use]
pub fn normalize(vector: Vector3<f32>) -> Vector3<f32> {
    let Vector3 { x, y, z } = vector;
    vector * (1.0 / (x * x + (y * y + z * z)).sqrt())
}

/// JOML's `Vector3f.rotateY`.
#[must_use]
pub fn rotate_y(vector: Vector3<f32>, angle: f32) -> Vector3<f32> {
    let (sin, cos) = sin_cos(angle);
    Vector3::new(
        vector.x * cos + vector.z * sin,
        vector.y,
        -vector.x * sin + vector.z * cos,
    )
}

/// JOML's `Vector3f.rotateAxis`. It expects a unit axis, but vanilla also passes shorter ones.
#[must_use]
pub fn rotate_axis(vector: Vector3<f32>, angle: f32, axis: Vector3<f32>) -> Vector3<f32> {
    let (sin, w) = sin_cos(angle * 0.5);
    let q = axis * sin;
    let (w2, x2, y2, z2) = (w * w, q.x * q.x, q.y * q.y, q.z * q.z);
    let (xy, xz, yz) = (q.x * q.y, q.x * q.z, q.y * q.z);
    let (xw, yw, zw) = (q.x * w, q.y * w, q.z * w);
    let Vector3 { x, y, z } = vector;
    Vector3::new(
        (w2 + x2 - z2 - y2) * x + (-zw + xy - zw + xy) * y + (yw + xz + xz + yw) * z,
        (xy + zw + zw + xy) * x + (y2 - z2 + w2 - x2) * y + (yz + yz - xw - xw) * z,
        (xz - yw + xz - yw) * x + (yz + yz + xw + xw) * y + (z2 - y2 - x2 + w2) * z,
    )
}

/// JOML's `Quaternionf`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quaternion {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quaternion {
    pub const IDENTITY: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    /// `Quaternionf(AxisAngle4f)`. `AxisAngle4f` wraps the angle, but neither normalizes the axis.
    #[must_use]
    pub fn from_axis_angle(angle: f32, axis: Vector3<f32>) -> Self {
        let angle = if angle < 0.0 {
            TAU + angle % TAU
        } else {
            angle
        } % TAU;
        let (sin, cos) = sin_cos(angle * 0.5);
        Self::new(axis.x * sin, axis.y * sin, axis.z * sin, cos)
    }

    #[must_use]
    pub fn normalize(self) -> Self {
        let Self { x, y, z, w } = self;
        let inverse_norm = 1.0 / (x * x + (y * y + (z * z + w * w))).sqrt();
        Self::new(
            x * inverse_norm,
            y * inverse_norm,
            z * inverse_norm,
            w * inverse_norm,
        )
    }

    /// `lengthSquared`
    #[must_use]
    pub fn length_squared(self) -> f32 {
        let Self { x, y, z, w } = self;
        x * x + (y * y + (z * z + w * w))
    }

    #[must_use]
    pub fn slerp(self, target: Self, alpha: f32) -> Self {
        let cos = self.x * target.x + (self.y * target.y + (self.z * target.z + self.w * target.w));
        let (from, to) = if 1.0 - cos.abs() > 1.0e-6 {
            let sin_squared = 1.0 - cos * cos;
            let inverse_sin = 1.0 / sin_squared.sqrt();
            let omega = (sin_squared * inverse_sin).atan2(cos.abs());
            (
                (((1.0 - f64::from(alpha)) * f64::from(omega)).sin() * f64::from(inverse_sin))
                    as f32,
                f64::from(alpha * omega).sin() as f32 * inverse_sin,
            )
        } else {
            (1.0 - alpha, alpha)
        };
        let to = if cos >= 0.0 { to } else { -to };
        Self::new(
            from * self.x + to * target.x,
            from * self.y + to * target.y,
            from * self.z + to * target.z,
            from * self.w + to * target.w,
        )
    }

    #[must_use]
    pub fn conjugate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }

    /// `setAngleAxis` with an angle of at most half a turn.
    #[must_use]
    pub fn from_angle_axis(angle: f32, axis: Vector3<f64>) -> Self {
        let sin = (f64::from(angle) * 0.5).sin();
        Self {
            x: (axis.x * sin) as f32,
            y: (axis.y * sin) as f32,
            z: (axis.z * sin) as f32,
            w: (1.0 - sin * sin).sqrt() as f32,
        }
    }

    /// Vanilla `Entity.calculateViewQuaternion`: turns the positive z axis to a pitch and yaw in
    /// degrees.
    #[must_use]
    pub fn from_rotation(pitch: f32, yaw: f32) -> Self {
        let (y_sin, y_cos) = sin_cos(-yaw.to_radians() * 0.5);
        let (x_sin, x_cos) = sin_cos(pitch.to_radians() * 0.5);
        Self {
            x: y_cos * x_sin,
            y: y_sin * x_cos,
            z: -(y_sin * x_sin),
            w: y_cos * x_cos,
        }
    }

    fn matrix(&self) -> [Vector3<f32>; 3] {
        let Self { x, y, z, w } = *self;
        let (xx, yy, zz, ww) = (x * x, y * y, z * z, w * w);
        let (xy, xz, yz) = (x * y, x * z, y * z);
        let (xw, yw, zw) = (x * w, y * w, z * w);
        let k = 1.0 / (xx + yy + zz + ww);
        [
            Vector3::new(
                (xx - yy - zz + ww) * k,
                2.0 * (xy - zw) * k,
                2.0 * (xz + yw) * k,
            ),
            Vector3::new(
                2.0 * (xy + zw) * k,
                (yy - xx - zz + ww) * k,
                2.0 * (yz - xw) * k,
            ),
            Vector3::new(
                2.0 * (xz - yw) * k,
                2.0 * (yz + xw) * k,
                (zz - xx - yy + ww) * k,
            ),
        ]
    }

    /// `transform` with doubles.
    #[must_use]
    pub fn transform(&self, vector: Vector3<f64>) -> Vector3<f64> {
        let [x, y, z] = self.matrix().map(|row| {
            let row = row.to_f64();
            row.x * vector.x + (row.y * vector.y + row.z * vector.z)
        });
        Vector3::new(x, y, z)
    }

    /// `transform` with floats.
    #[must_use]
    pub fn transform_f32(&self, vector: Vector3<f32>) -> Vector3<f32> {
        let [x, y, z] = self
            .matrix()
            .map(|row| row.x * vector.x + (row.y * vector.y + row.z * vector.z));
        Vector3::new(x, y, z)
    }
}

impl Mul for Quaternion {
    type Output = Self;

    fn mul(self, q: Self) -> Self {
        let Self { x, y, z, w } = self;
        Self::new(
            w * q.x + (x * q.w + (y * q.z + -z * q.y)),
            w * q.y + (-x * q.z + (y * q.w + z * q.x)),
            w * q.z + (x * q.y + (-y * q.x + z * q.w)),
            w * q.w + (-x * q.x + (-y * q.y + -z * q.z)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected values are the output of JOML 1.10.9.
    #[test]
    fn matches_joml() {
        let looked = Quaternion::from_rotation(20.0, 30.0).transform(Vector3::new(0.3, -0.7, 1.1));
        assert_eq!(
            looked,
            Vector3::new(
                -0.137_316_250_801_086_5,
                -1.034_007_042_646_408,
                0.837_838_792_800_903_5
            )
        );

        let view = normalize(Vector3::new(1.0, 2.0, 3.0));
        let right = view.cross(&Vector3::new(0.0, 1.0, 0.0));
        let axis = rotate_axis(view, FRAC_PI_2, right);
        assert_eq!(
            rotate_axis(view, 10.0f32.to_radians(), axis),
            Vector3::new(0.402_740_6, 0.529_195_13, 0.744_127_7)
        );

        let from = Quaternion::new(0.125_988_17, 0.881_917_1, -0.377_964_5, 0.251_976_34);
        let to = Quaternion::new(-0.555_555_5, -0.222_222_21, 0.666_666_6, -0.444_444_42);
        for (to, alpha, expected) in [
            (
                to,
                0.3,
                Quaternion::new(0.283_180_06, 0.737_561, -0.510_076_64, 0.340_051_1),
            ),
            (from, 0.25, from),
        ] {
            let turned = from.slerp(to, alpha);
            for (turned, expected) in [
                (turned.x, expected.x),
                (turned.y, expected.y),
                (turned.z, expected.z),
                (turned.w, expected.w),
            ] {
                assert!((turned - expected).abs() < 1.0e-6, "{turned} {expected}");
            }
        }
    }
}
