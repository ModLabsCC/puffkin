use crate::random::RandomImpl;

use super::GRADIENTS;

/// A 2D Simplex noise sampler implementation.
///
/// Simplex noise is an improved gradient noise function developed by Ken Perlin as an
/// alternative to classic Perlin noise. It has several advantages:
/// - Lower computational complexity (O(n²) vs O(2ⁿ)).
/// - No directional artifacts (better isotropy).
/// - Well-defined and continuous gradients.
/// - Easier to implement for higher dimensions.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SimplexNoiseSampler {
    /// Permutation table for hashing coordinates (size 256, duplicated for easy wrapping).
    permutation: [u8; 256],
}

impl SimplexNoiseSampler {
    /// √3 constant used for skewing and unskewing factors.
    const SQRT_3: f64 = 1.7320508075688772f64;
    /// Skew factor for 2D simplex transformation (maps square grid to simplex grid).
    const SKEW_FACTOR_2D: f64 = 0.5f64 * (Self::SQRT_3 - 1f64);
    /// Unskew factor for 2D simplex transformation (maps simplex grid back to square grid).
    const UNSKEW_FACTOR_2D: f64 = (3f64 - Self::SQRT_3) / 6f64;

    /// Creates a new Simplex noise sampler with a randomized permutation table.
    ///
    /// # Arguments
    /// - `random` – The random number generator to use for initialization.
    ///
    /// # Returns
    /// A new `SimplexNoiseSampler` instance.
    pub fn new(random: &mut impl RandomImpl) -> Self {
        // Vanilla draws an offset for each axis and multiplies it by zero.
        for _ in 0..3 {
            random.next_f64();
        }

        let mut permutation = [0u8; 256];

        permutation
            .iter_mut()
            .enumerate()
            .for_each(|(i, x)| *x = i as u8);

        for i in 0..256 {
            let j = random.next_bounded_i32(256 - i) as usize;
            permutation.swap(i as usize, i as usize + j);
        }

        Self { permutation }
    }

    /// Maps an integer coordinate through the permutation table.
    ///
    /// # Arguments
    /// - `input` – The input coordinate.
    ///
    /// # Returns
    /// A hashed value in the range [0, 255].
    #[inline]
    fn map(&self, input: i32) -> i32 {
        i32::from(self.permutation[(input & 0xFF) as usize])
    }

    /// Computes the contribution of a single simplex corner.
    ///
    /// This function applies the simplex noise falloff kernel: (r² - |dist|²)⁴ · gradient.
    ///
    /// # Arguments
    /// - `gradient_index` – Index into the gradients array for this corner.
    /// - `x` – The X offset from the corner.
    /// - `y` – The Y offset from the corner.
    /// - `z` – The Z offset from the corner.
    /// - `distance` – The kernel radius (typically 0.5 for 2D, 0.6 for 3D).
    ///
    /// # Returns
    /// The contribution of this corner to the final noise value.
    const fn grad(gradient_index: usize, x: f64, y: f64, z: f64, distance: f64) -> f64 {
        let d = distance - x * x - y * y - z * z;
        if d < 0f64 {
            0f64
        } else {
            let d = d * d;
            d * d * GRADIENTS[gradient_index].dot(x, y, z)
        }
    }

    /// Samples 2D Simplex noise at the given coordinates.
    ///
    /// The noise value is in the approximate range [-1, 1].
    ///
    /// # Arguments
    /// - `x` – The X coordinate.
    /// - `y` – The Y coordinate.
    ///
    /// # Returns
    /// A noise value in the range [-1, 1].
    #[must_use]
    #[expect(clippy::many_single_char_names)]
    #[expect(clippy::suboptimal_flops)]
    pub fn sample_2d(&self, x: f64, y: f64) -> f32 {
        let d = (x + y) * Self::SKEW_FACTOR_2D;
        let i = (x + d).floor() as i32;
        let j = (y + d).floor() as i32;

        let e = f64::from(i.wrapping_add(j)) * Self::UNSKEW_FACTOR_2D;
        let f = f64::from(i) - e;
        let g = f64::from(j) - e;

        let h = x - f;
        let k = y - g;

        let (l, m) = if h > k { (1, 0) } else { (0, 1) };

        let n = h - f64::from(l) + Self::UNSKEW_FACTOR_2D;
        let o = k - f64::from(m) + Self::UNSKEW_FACTOR_2D;
        let p = 2.0 * Self::UNSKEW_FACTOR_2D + (h - 1.0);
        let q = 2.0 * Self::UNSKEW_FACTOR_2D + (k - 1.0);

        let r = i & 0xFF;
        let s = j & 0xFF;

        let t = self.map(r.wrapping_add(self.map(s))) % 12;
        let u = self.map(r.wrapping_add(l).wrapping_add(self.map(s.wrapping_add(m)))) % 12;
        let v = self.map(r.wrapping_add(1).wrapping_add(self.map(s.wrapping_add(1)))) % 12;

        let w = Self::grad(t as usize, h, k, 0.0, 0.5);
        let z = Self::grad(u as usize, n, o, 0.0, 0.5);
        let aa = Self::grad(v as usize, p, q, 0.0, 0.5);

        (70.0 * (w + z + aa)) as f32
    }
}

/// Simplex noise octaves, each with half the frequency and twice the amplitude of the one before.
#[derive(Clone)]
pub struct OctaveSimplexNoiseSampler {
    octaves: Vec<SimplexNoiseSampler>,
    /// The amplitude of the first octave. All amplitudes add up to one.
    amplitude: f32,
}

impl OctaveSimplexNoiseSampler {
    pub fn new(random: &mut impl RandomImpl, octaves: u32) -> Self {
        Self {
            octaves: (0..octaves)
                .map(|_| SimplexNoiseSampler::new(random))
                .collect(),
            amplitude: 1.0 / ((1u32 << octaves) - 1) as f32,
        }
    }

    #[must_use]
    pub fn sample(&self, x: f64, y: f64) -> f32 {
        let mut value = 0.0;
        let mut frequency = 1.0;
        let mut amplitude = self.amplitude;
        for octave in &self.octaves {
            value += octave.sample_2d(x * frequency, y * frequency) * amplitude;
            frequency /= 2.0;
            amplitude *= 2.0;
        }
        value
    }
}
