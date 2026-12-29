//! Vanilla `Transformation` with the parts of `MatrixUtil` and `GivensParameters` that decompose a
//! matrix, with the same rounding.

use std::f32::consts::{FRAC_PI_4, SQRT_2};
use std::ops::Mul;

use super::quaternion::{Quaternion, sin_cos};
use super::vector3::Vector3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transformation {
    pub translation: Vector3<f32>,
    pub left_rotation: Quaternion,
    pub scale: Vector3<f32>,
    pub right_rotation: Quaternion,
}

impl Transformation {
    pub const IDENTITY: Self = Self {
        translation: Vector3::new(0.0, 0.0, 0.0),
        left_rotation: Quaternion::IDENTITY,
        scale: Vector3::new(1.0, 1.0, 1.0),
        right_rotation: Quaternion::IDENTITY,
    };

    /// `MatrixUtil.svdDecompose` of a row-major matrix.
    #[must_use]
    pub fn from_matrix(rows: &[f32; 16]) -> Self {
        let scale_factor = 1.0 / rows[15];
        let column = |i: usize| [rows[i], rows[4 + i], rows[8 + i]].map(|v| v * scale_factor);
        let [x, y, z] = column(3);
        let (left_rotation, scale, right_rotation) =
            svd_decompose(Matrix3([column(0), column(1), column(2)]));
        Self {
            translation: Vector3::new(x, y, z),
            left_rotation,
            scale,
            right_rotation,
        }
    }

    #[must_use]
    pub fn slerp(self, that: Self, progress: f32) -> Self {
        Self {
            translation: self.translation.lerp(&that.translation, progress),
            left_rotation: self.left_rotation.slerp(that.left_rotation, progress),
            scale: self.scale.lerp(&that.scale, progress),
            right_rotation: self.right_rotation.slerp(that.right_rotation, progress),
        }
    }

    /// The same with unit quaternions. JOML also scales by the squared length of others.
    #[must_use]
    pub fn with_unit_rotations(self) -> Self {
        let unit = |rotation: Quaternion| {
            let length_squared = rotation.length_squared();
            if length_squared > 0.0 {
                (rotation.normalize(), length_squared)
            } else {
                (Quaternion::IDENTITY, 0.0)
            }
        };
        let (left_rotation, left_scale) = unit(self.left_rotation);
        let (right_rotation, right_scale) = unit(self.right_rotation);
        Self {
            translation: self.translation,
            left_rotation,
            scale: self.scale * (left_scale * right_scale),
            right_rotation,
        }
    }

    /// Turns and scales a vector without moving it. The rotations have to be unit quaternions.
    #[must_use]
    pub fn transform_direction(&self, vector: Vector3<f64>) -> Vector3<f64> {
        let Vector3 { x, y, z } = self.right_rotation.transform(vector);
        let scale = self.scale.to_f64();
        self.left_rotation
            .transform(Vector3::new(x * scale.x, y * scale.y, z * scale.z))
    }
}

/// JOML's `Matrix3f`, as columns.
#[derive(Clone, Copy)]
struct Matrix3([[f32; 3]; 3]);

impl Matrix3 {
    const fn transpose(self) -> Self {
        let Self([a, b, c]) = self;
        Self([[a[0], b[0], c[0]], [a[1], b[1], c[1]], [a[2], b[2], c[2]]])
    }

    /// `rotate`. It adds up in another order than `mul`.
    fn rotate(self, quat: Quaternion) -> Self {
        let Quaternion { x, y, z, w } = quat;
        let (w2, x2, y2, z2) = (w * w, x * x, y * y, z * z);
        let [dzw, dxy, dxz, dyw, dyz, dxw] =
            [z * w, x * y, x * z, y * w, y * z, x * w].map(|v| v + v);
        let Self([a, b, c]) = self;
        Self(
            [
                [w2 + x2 - z2 - y2, dxy + dzw, dxz - dyw],
                [dxy - dzw, y2 - z2 + w2 - x2, dyz + dxw],
                [dyw + dxz, dyz - dxw, z2 - y2 - x2 + w2],
            ]
            .map(|r| std::array::from_fn(|i| a[i] * r[0] + b[i] * r[1] + c[i] * r[2])),
        )
    }
}

impl Mul for Matrix3 {
    type Output = Self;

    fn mul(self, right: Self) -> Self {
        let Self([a, b, c]) = self;
        Self(
            right
                .0
                .map(|r| std::array::from_fn(|i| a[i] * r[0] + (b[i] * r[1] + c[i] * r[2]))),
        )
    }
}

#[derive(Clone, Copy)]
struct GivensParameters {
    sin_half: f32,
    cos_half: f32,
}

impl GivensParameters {
    #[expect(clippy::imprecise_flops, reason = "has to round like vanilla")]
    fn from_unnormalized(sin_half: f32, cos_half: f32) -> Self {
        let w = 1.0 / (sin_half * sin_half + cos_half * cos_half).sqrt();
        Self {
            sin_half: w * sin_half,
            cos_half: w * cos_half,
        }
    }

    fn from_positive_angle(angle: f32) -> Self {
        let (sin_half, cos_half) = sin_cos(angle / 2.0);
        Self { sin_half, cos_half }
    }

    fn inverse(self) -> Self {
        Self {
            sin_half: -self.sin_half,
            ..self
        }
    }

    fn cos(self) -> f32 {
        self.cos_half * self.cos_half - self.sin_half * self.sin_half
    }

    fn sin(self) -> f32 {
        2.0 * self.sin_half * self.cos_half
    }

    fn around_x(self) -> (Quaternion, Matrix3) {
        let (c, s) = (self.cos(), self.sin());
        (
            Quaternion::new(self.sin_half, 0.0, 0.0, self.cos_half),
            Matrix3([[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]]),
        )
    }

    fn around_y(self) -> (Quaternion, Matrix3) {
        let (c, s) = (self.cos(), self.sin());
        (
            Quaternion::new(0.0, self.sin_half, 0.0, self.cos_half),
            Matrix3([[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]]),
        )
    }

    fn around_z(self) -> (Quaternion, Matrix3) {
        let (c, s) = (self.cos(), self.sin());
        (
            Quaternion::new(0.0, 0.0, self.sin_half, self.cos_half),
            Matrix3([[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]),
        )
    }
}

/// Vanilla writes this as a literal in each of these methods.
const EPSILON: f32 = 1.0E-6;

fn approx_givens_quat(a11: f32, a12: f32, a22: f32) -> GivensParameters {
    const G: f32 = 3.0 + 2.0 * SQRT_2;
    let ch = 2.0 * (a11 - a22);
    if G * a12 * a12 < ch * ch {
        GivensParameters::from_unnormalized(a12, ch)
    } else {
        GivensParameters::from_positive_angle(FRAC_PI_4)
    }
}

fn qr_givens_quat(a1: f32, a2: f32) -> GivensParameters {
    let p = f64::from(a1).hypot(f64::from(a2)) as f32;
    let sh = if p > EPSILON { a2 } else { 0.0 };
    let ch = a1.abs() + p.max(EPSILON);
    if a1 < 0.0 {
        GivensParameters::from_unnormalized(ch, sh)
    } else {
        GivensParameters::from_unnormalized(sh, ch)
    }
}

#[expect(clippy::manual_midpoint, reason = "has to round like vanilla")]
fn step_jacobi(m: &mut Matrix3, output: &mut Quaternion) {
    let mut turn = |m: &mut Matrix3, (quaternion, matrix): (Quaternion, Matrix3)| {
        *output = *output * quaternion;
        *m = matrix.transpose() * (*m * matrix);
    };
    let off_diagonal = |m: &Matrix3, i: usize, j: usize| {
        let (a, b) = (m.0[i][j], m.0[j][i]);
        (a * a + b * b > EPSILON).then_some(0.5 * (a + b))
    };
    if let Some(a12) = off_diagonal(m, 0, 1) {
        let p = approx_givens_quat(m.0[0][0], a12, m.0[1][1]);
        turn(m, p.around_z());
    }
    if let Some(a12) = off_diagonal(m, 0, 2) {
        let p = approx_givens_quat(m.0[0][0], a12, m.0[2][2]).inverse();
        turn(m, p.around_y());
    }
    if let Some(a12) = off_diagonal(m, 1, 2) {
        let p = approx_givens_quat(m.0[1][1], a12, m.0[2][2]);
        turn(m, p.around_x());
    }
}

fn eigenvalue_jacobi(m: &mut Matrix3, steps: usize) -> Quaternion {
    let mut result = Quaternion::IDENTITY;
    for _ in 0..steps {
        step_jacobi(m, &mut result);
    }
    result.normalize()
}

fn svd_decompose(input: Matrix3) -> (Quaternion, Vector3<f32>, Quaternion) {
    let mut squares = input.transpose() * input;
    let v = eigenvalue_jacobi(&mut squares, 5);
    let is_zero = |square: f32| f64::from(square) < 1.0E-6;
    let zero_column_0 = is_zero(squares.0[0][0]);
    let zero_column_1 = is_zero(squares.0[1][1]);

    let m = input.rotate(v);
    let p = if zero_column_0 {
        qr_givens_quat(m.0[1][1], -m.0[1][0])
    } else {
        qr_givens_quat(m.0[0][0], m.0[0][1])
    };
    let (rotation, matrix) = p.around_z();
    let u = Quaternion::IDENTITY * rotation;
    let m = matrix.transpose() * m;

    let p = if zero_column_0 {
        qr_givens_quat(m.0[2][2], -m.0[2][0])
    } else {
        qr_givens_quat(m.0[0][0], m.0[0][2])
    };
    let (rotation, matrix) = p.inverse().around_y();
    let u = u * rotation;
    let m = matrix.transpose() * m;

    let p = if zero_column_1 {
        qr_givens_quat(m.0[2][2], -m.0[2][1])
    } else {
        qr_givens_quat(m.0[1][1], m.0[1][2])
    };
    let (rotation, matrix) = p.around_x();
    let u = u * rotation;
    let m = matrix.transpose() * m;

    let scale = Vector3::new(m.0[0][0], m.0[1][1], m.0[2][2]);
    (u, scale, v.conjugate())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected value is the output of JOML 1.10.9.
    #[test]
    fn rotations_of_any_length_scale_like_joml() {
        let moved = Transformation {
            translation: Vector3::new(0.0, 0.0, 0.0),
            left_rotation: Quaternion::new(1.0, 2.0, 3.0, -0.5),
            scale: Vector3::new(0.5, -2.0, 1.5),
            right_rotation: Quaternion::new(0.2, 0.0, -0.1, 0.9),
        }
        .with_unit_rotations()
        .transform_direction(Vector3::new(1.0, 0.5, -1.0));
        let error = moved - Vector3::new(-17.378_75, -5.555, -12.52);
        assert!(error.length() < 1.0e-5, "{moved:?}");
    }

    /// The expected values are the output of `MatrixUtil.svdDecompose` in Minecraft 26.4.1.
    #[test]
    fn matrices_decompose_like_vanilla() {
        let skewed = Transformation::from_matrix(&[
            1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 11.0, 0.0, 0.0, 0.0, 2.0,
        ]);
        assert_eq!(
            skewed,
            Transformation {
                translation: Vector3::new(2.0, 4.0, 5.5),
                left_rotation: Quaternion::new(
                    0.626_344_44,
                    0.584_679_4,
                    0.269_598_13,
                    -0.439_499_23
                ),
                scale: Vector3::new(10.582_954, 0.491_802_7, -0.096_066_736),
                right_rotation: Quaternion::new(
                    -0.506_135_8,
                    0.124_734_55,
                    -0.490_731_3,
                    0.698_176_7
                ),
            }
        );

        // Only one direction is left, so the columns for the others are zero.
        let flat = Transformation::from_matrix(&[
            1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        assert_eq!(
            flat,
            Transformation {
                translation: Vector3::new(0.0, 0.0, 0.0),
                left_rotation: Quaternion::new(
                    0.880_476_3,
                    0.364_705_23,
                    0.279_848_13,
                    -0.115_916_89
                ),
                scale: Vector3::new(3.000_000_2, 0.0, 2.842_171e-14),
                right_rotation: Quaternion::new(
                    -0.115_916_97,
                    0.279_848_28,
                    -0.364_705_2,
                    0.880_476_24
                ),
            }
        );
    }
}
