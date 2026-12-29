#![expect(
    clippy::inline_always,
    reason = "`with_avx2!` only compiles code that is inlined for AVX2"
)]

use std::ops::{Add, Mul, Range, Sub};

use crate::{
    math::{floor_to_i32, lerp},
    random::{RandomDeriverImpl, RandomImpl},
    with_avx2,
};

use super::volume::DensityVolume;
use crate::math::smoothstep;

const GRADIENTS: [[f32; 3]; 16] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [0.0, -1.0, -1.0],
];

const ROUND_OFF: f64 = 33_554_432.0;
const HALF_ROUND_OFF: f64 = f64::from_bits(0x416F_FFFF_FFFF_FFFF);
const NOISE_OFFSET_SCALE: f64 = 256.0;
const SHIFT_UP_EPSILON: f64 = 1.0E-7f32 as f64;
const STANDARD_DEVIATION: f64 = 0.270_224_783_124_521_1;
const TARGET_DEVIATION: f64 = 0.333_333_333_333_333_3;
const INPUT_FACTOR: f64 = 1.018_126_888_217_522_7;
const PERSISTENCE: f64 = 0.5;
const LACUNARITY: f64 = 2.0;
/// Heights sampled at once. Covers a whole overworld column of noise cells.
const HEIGHT_BATCH: usize = 64;
/// Samples that are computed together.
const LANES: usize = 8;
/// From here on, [`add_run`] is faster than one height after the other.
const MIN_RUN: usize = 3;
/// Shorter runs are faster with [`add_heights`].
const MIN_AVERAGE_RUN: usize = 4;
/// From here on, [`sample_lanes`] is faster than one sample after the other.
const MIN_LANES: usize = 3;

pub trait Noise: Sized {
    fn get(&self, x: f64, y: f64, z: f64) -> f32;

    fn sum_layers(layers: &[Layer<Self>], x: f64, y: f64, z: f64) -> f32 {
        let mut value = 0.0f32;
        for layer in layers {
            let frequency = layer.frequency;
            value += layer.amplitude * layer.noise.get(x * frequency, y * frequency, z * frequency);
        }
        value
    }

    fn add_to_volume(
        &self,
        buffer: &mut [f32],
        volume: &DensityVolume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    );
}

#[inline]
#[must_use]
pub fn wrap(x: f64) -> f64 {
    if (-HALF_ROUND_OFF..HALF_ROUND_OFF).contains(&x) {
        x
    } else {
        x - (x / ROUND_OFF + 0.5).floor() * ROUND_OFF
    }
}

/// The first one is there again at the end, so that two in a row can be read at once.
#[derive(Clone)]
struct Permutations([u8; 257]);

impl Permutations {
    #[inline(always)]
    fn get(&self, index: i32) -> i32 {
        i32::from(self.0[(index & 0xFF) as usize])
    }

    /// The one at `index` and the one after it.
    #[inline(always)]
    fn pair(&self, index: i32) -> [i32; 2] {
        let index = (index & 0xFF) as usize;
        [i32::from(self.0[index]), i32::from(self.0[index + 1])]
    }
}

#[derive(Clone)]
pub struct PerlinNoise {
    perms: Permutations,
    pub offset_x: f64,
    pub offset_y: f64,
    pub offset_z: f64,
}

/// Four values that fit one vector register.
#[derive(Clone, Copy)]
struct Lanes([f32; 4]);

impl Lanes {
    #[inline(always)]
    const fn splat(value: f32) -> Self {
        Self([value; 4])
    }

    #[inline(always)]
    fn zip(self, other: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        let (Self([a0, a1, a2, a3]), Self([b0, b1, b2, b3])) = (self, other);
        Self([f(a0, b0), f(a1, b1), f(a2, b2), f(a3, b3)])
    }
}

impl Add for Lanes {
    type Output = Self;

    #[inline(always)]
    fn add(self, other: Self) -> Self {
        self.zip(other, |a, b| a + b)
    }
}

impl Sub for Lanes {
    type Output = Self;

    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        self.zip(other, |a, b| a - b)
    }
}

impl Mul for Lanes {
    type Output = Self;

    #[inline(always)]
    fn mul(self, other: Self) -> Self {
        self.zip(other, |a, b| a * b)
    }
}

/// Where a column is in the lattice. Lanes are the corners `[x0 z0, x0 z1, x1 z0, x1 z1]`.
struct Column {
    x0: i32,
    x1: i32,
    floor_z: i32,
    relative_x: Lanes,
    relative_z: Lanes,
    alpha_x: f32,
    alpha_z: f32,
}

/// The gradients at the four corners of a column at one height of the lattice.
#[derive(Clone, Copy)]
struct Corners {
    xz: Lanes,
    y: Lanes,
}

impl Column {
    /// The noise between the corners below and above.
    #[inline(always)]
    fn lerp(&self, below: &Corners, above: &Corners, alpha_y: f32, relative_y: f32) -> f32 {
        let Lanes(below) = below.xz + below.y * Lanes::splat(relative_y);
        let Lanes(above) = above.xz + above.y * Lanes::splat(relative_y - 1.0);
        let x0 = Lanes([below[0], below[1], above[0], above[1]]);
        let x1 = Lanes([below[2], below[3], above[2], above[3]]);
        let Lanes([y0z0, y0z1, y1z0, y1z1]) = x0 + Lanes::splat(self.alpha_x) * (x1 - x0);
        lerp(
            self.alpha_z,
            lerp(alpha_y, y0z0, y1z0),
            lerp(alpha_y, y0z1, y1z1),
        )
    }
}

/// The part of a sample that depends only on its height, shared by all columns of a volume.
#[derive(Clone, Copy, Default)]
struct HeightSample {
    floor: i32,
    relative: f32,
    alpha: f32,
}

impl HeightSample {
    #[inline]
    fn new(y: f64) -> Self {
        let floor = floor_to_i32(y);
        let relative = (y - f64::from(floor)) as f32;
        Self {
            floor,
            relative,
            alpha: smoothstep(relative),
        }
    }
}

/// Heights from the bottom up, with room behind the last one, so that it can be read in whole lanes.
struct Heights {
    floor: [i32; HEIGHT_BATCH + LANES],
    relative: [f32; HEIGHT_BATCH + LANES],
    alpha: [f32; HEIGHT_BATCH + LANES],
    /// Where the heights end that have the same floor.
    run_end: [usize; HEIGHT_BATCH],
    has_long_runs: bool,
}

impl Heights {
    const fn new() -> Self {
        Self {
            floor: [0; HEIGHT_BATCH + LANES],
            relative: [0.0; HEIGHT_BATCH + LANES],
            alpha: [0.0; HEIGHT_BATCH + LANES],
            run_end: [0; HEIGHT_BATCH],
            has_long_runs: false,
        }
    }

    fn fill(&mut self, count: usize, height_sample: impl Fn(usize) -> HeightSample) {
        for i in 0..count {
            let height = height_sample(i);
            self.floor[i] = height.floor;
            self.relative[i] = height.relative;
            self.alpha[i] = height.alpha;
        }
        let mut runs = 0;
        for i in (0..count).rev() {
            self.run_end[i] = if i + 1 < count && self.floor[i] == self.floor[i + 1] {
                self.run_end[i + 1]
            } else {
                runs += 1;
                i + 1
            };
        }
        self.has_long_runs = count >= runs * MIN_AVERAGE_RUN;
    }
}

/// Where each lane is along one axis of the lattice.
struct LaneAxis {
    floor: [i32; LANES],
    relative: [f32; LANES],
    alpha: [f32; LANES],
}

impl LaneAxis {
    /// `positions` include the offsets.
    #[inline(always)]
    fn new(positions: &[f64; LANES]) -> Self {
        let mut axis = Self {
            floor: [0; LANES],
            relative: [0.0; LANES],
            alpha: [0.0; LANES],
        };
        for i in 0..LANES {
            axis.floor[i] = floor_to_i32(positions[i]);
            axis.relative[i] = (positions[i] - f64::from(axis.floor[i])) as f32;
            axis.alpha[i] = smoothstep(axis.relative[i]);
        }
        axis
    }
}

/// The product with the gradient that `hash` stands for in [`GRADIENTS`]. Each gradient only adds
/// or subtracts two of the values.
#[inline(always)]
fn gradient_dot(hash: i32, x: f32, y: f32, z: f32) -> f32 {
    let hash = hash as u32 & 15;
    let first = if hash < 8 { x } else { y };
    let second = if hash < 4 {
        y
    } else if hash & 0b1101 == 0b1100 {
        x
    } else {
        z
    };
    let first_sign = hash << 31;
    let second_sign = (hash >> 1) << 31;
    f32::from_bits(first.to_bits() ^ first_sign) + f32::from_bits(second.to_bits() ^ second_sign)
}

/// Like [`PerlinNoise::sample`] for a sample in each lane. `hashes` are the permutations at both
/// sides along x.
#[inline(always)]
fn sample_lanes<'a>(
    perms: impl Fn(usize) -> &'a Permutations,
    hashes: &[[i32; 2]; LANES],
    x: &LaneAxis,
    y: &LaneAxis,
    z: &LaneAxis,
) -> [f32; LANES] {
    // Of the corners, by their side along x, y and z.
    let mut corners = [[0; LANES]; 8];
    for i in 0..LANES {
        let perms = perms(i);
        for (side_x, hash) in hashes[i].into_iter().enumerate() {
            for (side_y, hash) in perms.pair(hash + y.floor[i]).into_iter().enumerate() {
                let [below, above] = perms.pair(hash + z.floor[i]);
                corners[side_x * 4 + side_y * 2][i] = below;
                corners[side_x * 4 + side_y * 2 + 1][i] = above;
            }
        }
    }
    let mut values = [0.0; LANES];
    for i in 0..LANES {
        let (x0, y0, z0) = (x.relative[i], y.relative[i], z.relative[i]);
        let (x1, y1, z1) = (x0 - 1.0, y0 - 1.0, z0 - 1.0);
        let along_x = |edge: usize, y: f32, z: f32| {
            lerp(
                x.alpha[i],
                gradient_dot(corners[edge][i], x0, y, z),
                gradient_dot(corners[edge + 4][i], x1, y, z),
            )
        };
        values[i] = lerp(
            z.alpha[i],
            lerp(y.alpha[i], along_x(0, y0, z0), along_x(2, y1, z0)),
            lerp(y.alpha[i], along_x(1, y0, z1), along_x(3, y1, z1)),
        );
    }
    values
}

with_avx2! {
    /// Adds the noise of a column at the heights from `first` on.
    fn add_heights(
        outputs: &mut [f32],
        perms: &Permutations,
        position: [f64; 2],
        heights: &Heights,
        first: usize,
        amplitude: f32,
    ) {
        let x = LaneAxis::new(&[position[0]; LANES]);
        let z = LaneAxis::new(&[position[1]; LANES]);
        let hashes = [perms.pair(x.floor[0]); LANES];
        for (outputs, first) in outputs.chunks_mut(LANES).zip((first..).step_by(LANES)) {
            let lanes = first..first + LANES;
            let mut y = LaneAxis {
                floor: [0; LANES],
                relative: [0.0; LANES],
                alpha: [0.0; LANES],
            };
            y.floor.copy_from_slice(&heights.floor[lanes.clone()]);
            y.relative.copy_from_slice(&heights.relative[lanes.clone()]);
            y.alpha.copy_from_slice(&heights.alpha[lanes]);
            let values = sample_lanes(|_| perms, &hashes, &x, &y, &z);
            for (out, value) in outputs.iter_mut().zip(values) {
                *out += amplitude * value;
            }
        }
    }
}

with_avx2! {
    /// The noise at several places of the same height.
    fn sample_places(
        perms: &Permutations,
        x: &[f64; LANES],
        z: &[f64; LANES],
        height: HeightSample,
    ) -> [f32; LANES] {
        let x = LaneAxis::new(x);
        let z = LaneAxis::new(z);
        let y = LaneAxis {
            floor: [height.floor; LANES],
            relative: [height.relative; LANES],
            alpha: [height.alpha; LANES],
        };
        let mut hashes = [[0; 2]; LANES];
        for i in 0..LANES {
            hashes[i] = perms.pair(x.floor[i]);
        }
        sample_lanes(|_| perms, &hashes, &x, &y, &z)
    }
}

with_avx2! {
    /// The noise of up to [`LANES`] layers at one place, without their amplitudes.
    fn sample_layers(layers: &[Layer<PerlinNoise>], x: f64, y: f64, z: f64) -> [f32; LANES] {
        let layer = |i: usize| &layers[i.min(layers.len() - 1)];
        let mut lanes_x = [0.0; LANES];
        let mut lanes_y = [0.0; LANES];
        let mut lanes_z = [0.0; LANES];
        for i in 0..LANES {
            let Layer { noise, frequency, .. } = layer(i);
            lanes_x[i] = wrap(x * frequency) + noise.offset_x;
            lanes_y[i] = wrap(y * frequency) + noise.offset_y;
            lanes_z[i] = wrap(z * frequency) + noise.offset_z;
        }
        let x = LaneAxis::new(&lanes_x);
        let y = LaneAxis::new(&lanes_y);
        let z = LaneAxis::new(&lanes_z);
        let mut hashes = [[0; 2]; LANES];
        for i in 0..LANES {
            hashes[i] = layer(i).noise.perms.pair(x.floor[i]);
        }
        sample_lanes(|i| &layer(i).noise.perms, &hashes, &x, &y, &z)
    }
}

with_avx2! {
    /// Adds the noise at the heights from `first` on, which are all between the same corners.
    fn add_run(
        outputs: &mut [f32],
        column: &Column,
        corners: &[Corners; 2],
        heights: &Heights,
        first: usize,
        amplitude: f32,
    ) {
        let [below, above] = corners;
        let relative = heights.relative[first..].as_chunks::<LANES>().0;
        let alpha = heights.alpha[first..].as_chunks::<LANES>().0;
        for ((outputs, relative), alpha) in outputs.chunks_mut(LANES).zip(relative).zip(alpha) {
            let mut values = [0.0; LANES];
            for i in 0..LANES {
                values[i] = amplitude * column.lerp(below, above, alpha[i], relative[i]);
            }
            if let Ok(outputs) = <&mut [f32; LANES]>::try_from(&mut *outputs) {
                for i in 0..LANES {
                    outputs[i] += values[i];
                }
            } else {
                for (out, value) in outputs.iter_mut().zip(values) {
                    *out += value;
                }
            }
        }
    }
}

impl PerlinNoise {
    pub fn new(random: &mut impl RandomImpl) -> Self {
        let offset_x = random.next_f64() * NOISE_OFFSET_SCALE;
        let offset_y = random.next_f64() * NOISE_OFFSET_SCALE;
        let offset_z = random.next_f64() * NOISE_OFFSET_SCALE;
        let mut perms = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            let offset = random.next_bounded_i32((256 - i) as i32) as usize;
            perms.swap(i, offset + i);
        }
        perms[256] = perms[0];
        Self {
            perms: Permutations(perms),
            offset_x,
            offset_y,
            offset_z,
        }
    }

    #[inline]
    fn permute_to_grad(&self, x: i32) -> &'static [f32; 3] {
        &GRADIENTS[(self.perms.get(x) & 15) as usize]
    }

    /// `x` and `z` include the offsets.
    #[inline(always)]
    fn column(&self, x: f64, z: f64) -> Column {
        let floor_x = floor_to_i32(x);
        let floor_z = floor_to_i32(z);
        let relative_x = (x - f64::from(floor_x)) as f32;
        let relative_z = (z - f64::from(floor_z)) as f32;
        let (x0, x1) = (relative_x, relative_x - 1.0);
        let (z0, z1) = (relative_z, relative_z - 1.0);
        let [x0_hash, x1_hash] = self.perms.pair(floor_x);
        Column {
            x0: x0_hash,
            x1: x1_hash,
            floor_z,
            relative_x: Lanes([x0, x0, x1, x1]),
            relative_z: Lanes([z0, z1, z0, z1]),
            alpha_x: smoothstep(relative_x),
            alpha_z: smoothstep(relative_z),
        }
    }

    #[inline(always)]
    fn corners(&self, column: &Column, y: i32) -> Corners {
        let x0 = self.perms.get(column.x0 + y) + column.floor_z;
        let x1 = self.perms.get(column.x1 + y) + column.floor_z;
        let x0z0 = self.permute_to_grad(x0);
        let x0z1 = self.permute_to_grad(x0 + 1);
        let x1z0 = self.permute_to_grad(x1);
        let x1z1 = self.permute_to_grad(x1 + 1);
        // `array::map` would not be inlined.
        let axis = |i: usize| Lanes([x0z0[i], x0z1[i], x1z0[i], x1z1[i]]);
        Corners {
            xz: axis(0) * column.relative_x + axis(2) * column.relative_z,
            y: axis(1),
        }
    }

    fn sample(&self, x: f64, z: f64, height: HeightSample) -> f32 {
        let column = self.column(x, z);
        let below = self.corners(&column, height.floor);
        let above = self.corners(&column, height.floor + 1);
        column.lerp(&below, &above, height.alpha, height.relative)
    }

    /// Adds the noise to every column of `volume`, at the heights that `needed` gives for its
    /// index. `height_sample` maps a block y to its sample.
    fn add_columns(
        &self,
        buffer: &mut [f32],
        volume: &DensityVolume,
        xz_scale: f64,
        amplitude: f32,
        needed: impl Fn(usize) -> Range<usize>,
        height_sample: impl Fn(i32) -> HeightSample,
    ) {
        let mut heights = Heights::new();
        for first_y in (0..volume.size_y).step_by(HEIGHT_BATCH) {
            let count = HEIGHT_BATCH.min(volume.size_y - first_y);
            heights.fill(count, |i| height_sample(volume.block_y(first_y + i)));
            for index_z in 0..volume.size_z {
                let z = wrap(f64::from(volume.block_z(index_z)) * xz_scale) + self.offset_z;
                for index_x in 0..volume.size_x {
                    let needed = needed(index_x + index_z * volume.size_x);
                    let mut first = needed.start.clamp(first_y, first_y + count) - first_y;
                    let end = needed.end.clamp(first_y, first_y + count) - first_y;
                    if first >= end {
                        continue;
                    }
                    let x = wrap(f64::from(volume.block_x(index_x)) * xz_scale) + self.offset_x;
                    let bottom = volume.index_unchecked(index_x, first_y, index_z);
                    let outputs = &mut buffer[bottom..bottom + end];
                    if !heights.has_long_runs && end - first >= MIN_LANES {
                        let outputs = &mut outputs[first..];
                        add_heights(outputs, &self.perms, [x, z], &heights, first, amplitude);
                        continue;
                    }
                    let column = self.column(x, z);
                    let mut floor = heights.floor[first];
                    let mut corners = [
                        self.corners(&column, floor),
                        self.corners(&column, floor + 1),
                    ];
                    while first < end {
                        let next_floor = heights.floor[first];
                        if next_floor != floor {
                            let below = if next_floor == floor + 1 {
                                corners[1]
                            } else {
                                self.corners(&column, next_floor)
                            };
                            floor = next_floor;
                            corners = [below, self.corners(&column, floor + 1)];
                        }
                        let run_end = heights.run_end[first].min(end);
                        let outputs = &mut outputs[first..run_end];
                        if outputs.len() >= MIN_RUN {
                            add_run(outputs, &column, &corners, &heights, first, amplitude);
                        } else {
                            let [below, above] = &corners;
                            for (i, out) in (first..).zip(outputs) {
                                let (alpha, relative) = (heights.alpha[i], heights.relative[i]);
                                *out += amplitude * column.lerp(below, above, alpha, relative);
                            }
                        }
                        first = run_end;
                    }
                }
            }
        }
    }
}

impl Noise for PerlinNoise {
    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let y = wrap(y) + self.offset_y;
        self.sample(
            wrap(x) + self.offset_x,
            wrap(z) + self.offset_z,
            HeightSample::new(y),
        )
    }

    fn sum_layers(layers: &[Layer<Self>], x: f64, y: f64, z: f64) -> f32 {
        let mut value = 0.0f32;
        for layers in layers.chunks(LANES) {
            let samples = if layers.len() >= MIN_LANES {
                sample_layers(layers, x, y, z)
            } else {
                let mut samples = [0.0; LANES];
                for (sample, layer) in samples.iter_mut().zip(layers) {
                    let frequency = layer.frequency;
                    *sample = layer.noise.get(x * frequency, y * frequency, z * frequency);
                }
                samples
            };
            for (layer, sample) in layers.iter().zip(samples) {
                value += layer.amplitude * sample;
            }
        }
        value
    }

    fn add_to_volume(
        &self,
        buffer: &mut [f32],
        volume: &DensityVolume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    ) {
        if y_scale == 0.0 {
            let height = HeightSample::new(self.offset_y);
            let columns = volume.size_x * volume.size_z;
            let place = |column: usize| {
                let x = f64::from(volume.block_x(column % volume.size_x)) * xz_scale;
                let z = f64::from(volume.block_z(column / volume.size_x)) * xz_scale;
                [wrap(x) + self.offset_x, wrap(z) + self.offset_z]
            };
            let mut outputs = buffer.chunks_exact_mut(volume.size_y);
            for first in (0..columns).step_by(LANES) {
                let count = LANES.min(columns - first);
                let values = if count >= MIN_LANES {
                    let places: [_; LANES] =
                        std::array::from_fn(|i| place(first + i.min(count - 1)));
                    let [x, z] = [0, 1].map(|axis: usize| places.map(|place| place[axis]));
                    sample_places(&self.perms, &x, &z, height)
                } else {
                    let mut values = [0.0; LANES];
                    for (i, value) in values[..count].iter_mut().enumerate() {
                        let [x, z] = place(first + i);
                        *value = self.sample(x, z, height);
                    }
                    values
                };
                for (value, outputs) in values[..count].iter().zip(outputs.by_ref()) {
                    let value = amplitude * value;
                    for out in outputs {
                        *out += value;
                    }
                }
            }
            return;
        }
        self.add_columns(
            buffer,
            volume,
            xz_scale,
            amplitude,
            |_| 0..volume.size_y,
            |block_y| HeightSample::new(wrap(f64::from(block_y) * y_scale) + self.offset_y),
        );
    }
}

#[derive(Clone)]
pub struct SmearedPerlinNoise {
    noise: PerlinNoise,
    fudge_y_scale: f64,
}

impl SmearedPerlinNoise {
    pub fn new(random: &mut impl RandomImpl, fudge_y_scale: f64) -> Self {
        Self {
            noise: PerlinNoise::new(random),
            fudge_y_scale,
        }
    }

    #[inline]
    fn compute_fudge_y(&self, original_y: f64, relative_y: f64) -> f64 {
        let fudge_limit = if original_y >= 0.0 && original_y < relative_y {
            original_y
        } else {
            relative_y
        };
        f64::from(floor_to_i32(
            fudge_limit / self.fudge_y_scale + SHIFT_UP_EPSILON,
        )) * self.fudge_y_scale
    }
}

impl SmearedPerlinNoise {
    #[inline]
    fn height_sample(&self, original_y: f64) -> HeightSample {
        let y = wrap(original_y) + self.noise.offset_y;
        let floor = floor_to_i32(y);
        let relative_y = y - f64::from(floor);
        HeightSample {
            floor,
            relative: (relative_y - self.compute_fudge_y(original_y, relative_y)) as f32,
            alpha: smoothstep(relative_y as f32),
        }
    }
}

impl Noise for SmearedPerlinNoise {
    fn get(&self, x: f64, original_y: f64, z: f64) -> f32 {
        self.noise.sample(
            wrap(x) + self.noise.offset_x,
            wrap(z) + self.noise.offset_z,
            self.height_sample(original_y),
        )
    }

    fn add_to_volume(
        &self,
        buffer: &mut [f32],
        volume: &DensityVolume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    ) {
        self.noise.add_columns(
            buffer,
            volume,
            xz_scale,
            amplitude,
            |_| 0..volume.size_y,
            |block_y| self.height_sample(f64::from(block_y) * y_scale),
        );
    }
}

pub struct Layer<N> {
    pub noise: N,
    pub frequency: f64,
    pub amplitude: f32,
}

pub struct NoiseStack<N> {
    pub layers: Box<[Layer<N>]>,
}

impl<N: Noise> NoiseStack<N> {
    #[must_use]
    pub fn new(layers: Vec<Layer<N>>) -> Self {
        Self {
            layers: layers.into_boxed_slice(),
        }
    }
}

impl NoiseStack<SmearedPerlinNoise> {
    /// Like `add_to_volume`, but only at the heights that `needed` has for each column.
    pub fn add_to_columns(
        &self,
        buffer: &mut [f32],
        volume: &DensityVolume,
        xz_scale: f64,
        y_scale: f64,
        needed: &[Range<usize>],
    ) {
        for layer in &self.layers {
            let y_scale = y_scale * layer.frequency;
            layer.noise.noise.add_columns(
                buffer,
                volume,
                xz_scale * layer.frequency,
                layer.amplitude,
                |column| needed[column].clone(),
                |block_y| layer.noise.height_sample(f64::from(block_y) * y_scale),
            );
        }
    }
}

impl<N: Noise> Noise for NoiseStack<N> {
    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        N::sum_layers(&self.layers, x, y, z)
    }

    fn add_to_volume(
        &self,
        buffer: &mut [f32],
        volume: &DensityVolume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    ) {
        for layer in &self.layers {
            let frequency = layer.frequency;
            layer.noise.add_to_volume(
                buffer,
                volume,
                xz_scale * frequency,
                y_scale * frequency,
                amplitude * layer.amplitude,
            );
        }
    }
}

struct OctaveInfo {
    index: i32,
    frequency: f64,
    amplitude: f64,
}

const fn amplitude_modifier(modifiers: &[f64], index: usize) -> f64 {
    if modifiers.is_empty() {
        1.0
    } else {
        modifiers[index]
    }
}

fn build_octaves(
    base_octave: i32,
    base_amplitude: f64,
    octave_count: usize,
    normalize: bool,
    modifiers: &[f64],
) -> Vec<OctaveInfo> {
    let mut frequency = LACUNARITY.powi(base_octave);
    let mut amplitude = if normalize {
        base_amplitude
            * (PERSISTENCE.powi(-(octave_count as i32 - 1))
                / (PERSISTENCE.powi(-(octave_count as i32)) - 1.0))
    } else {
        base_amplitude
    };
    let mut octaves = Vec::with_capacity(octave_count);
    for i in 0..octave_count {
        let modifier = amplitude_modifier(modifiers, i);
        if modifier != 0.0 {
            octaves.push(OctaveInfo {
                index: base_octave + i as i32,
                frequency,
                amplitude: amplitude * modifier,
            });
        }
        frequency *= LACUNARITY;
        amplitude *= PERSISTENCE;
    }
    octaves
}

fn estimate_deviation(octaves: &[OctaveInfo]) -> f64 {
    let mut variance = 0.0;
    for octave in octaves {
        let layer_deviation = STANDARD_DEVIATION * octave.amplitude.abs();
        variance += layer_deviation * layer_deviation;
    }
    variance.sqrt()
}

fn compute_normalization_factor(target_amplitude: f64, octaves: &[OctaveInfo]) -> f64 {
    let input_deviation = estimate_deviation(octaves);
    if input_deviation == 0.0 {
        0.0
    } else {
        let input_sum_deviation = input_deviation * 2.0f64.sqrt();
        let target_deviation = target_amplitude * TARGET_DEVIATION;
        target_deviation / input_sum_deviation
    }
}

fn parity_expected_deviation(octave_span: i32) -> f64 {
    0.1 * (1.0 + 1.0 / f64::from(octave_span + 1))
}

fn parity_normalization_factor(base_amplitude: f64, octave_count: usize, modifiers: &[f64]) -> f64 {
    let mut min_octave = i32::MAX;
    let mut max_octave = i32::MIN;
    for i in 0..octave_count {
        if amplitude_modifier(modifiers, i) != 0.0 {
            min_octave = min_octave.min(i as i32);
            max_octave = max_octave.max(i as i32);
        }
    }
    base_amplitude * 0.5 * TARGET_DEVIATION / parity_expected_deviation(max_octave - min_octave)
}

fn parity_base_amplitude(base_octave: i32, amplitudes: &[f64]) -> f64 {
    let octaves = build_octaves(base_octave, 1.0, amplitudes.len(), true, amplitudes);
    let target_amplitude: f64 = octaves.iter().map(|o| o.amplitude.abs()).sum();
    let new_normalization_factor = compute_normalization_factor(target_amplitude, &octaves);
    if new_normalization_factor == 0.0 {
        1.0
    } else {
        parity_normalization_factor(1.0, amplitudes.len(), amplitudes) / new_normalization_factor
    }
}

pub fn legacy_fbm(
    random: &mut impl RandomImpl,
    first_octave: i32,
    amplitudes: &[f64],
) -> NoiseStack<PerlinNoise> {
    let octaves = amplitudes.len();
    let zero_octave_index = -first_octave;
    let mut noise_levels: Vec<Option<PerlinNoise>> = (0..octaves).map(|_| None).collect();
    let zero_octave = PerlinNoise::new(random);
    if zero_octave_index >= 0
        && zero_octave_index < octaves as i32
        && amplitudes[zero_octave_index as usize] != 0.0
    {
        noise_levels[zero_octave_index as usize] = Some(zero_octave);
    }
    for i in (0..zero_octave_index).rev() {
        if i < octaves as i32 {
            if amplitudes[i as usize] == 0.0 {
                random.skip(262);
            } else {
                noise_levels[i as usize] = Some(PerlinNoise::new(random));
            }
        } else {
            random.skip(262);
        }
    }
    let mut factor = LACUNARITY.powi(-zero_octave_index);
    let mut value_factor =
        LACUNARITY.powi(octaves as i32 - 1) / (LACUNARITY.powi(octaves as i32) - 1.0);
    let mut layers = Vec::with_capacity(octaves);
    for (i, noise) in noise_levels.into_iter().enumerate() {
        if let Some(noise) = noise {
            layers.push(Layer {
                noise,
                frequency: factor,
                amplitude: (value_factor * amplitudes[i]) as f32,
            });
        }
        factor *= LACUNARITY;
        value_factor /= LACUNARITY;
    }
    NoiseStack::new(layers)
}

pub struct NormalNoise {
    stack: NoiseStack<PerlinNoise>,
    max_value: f32,
}

impl NormalNoise {
    pub fn new(
        random: &mut impl RandomImpl,
        first_octave: i32,
        amplitudes: &[f64],
        legacy: bool,
    ) -> Self {
        let octave_count = amplitudes.len();
        if legacy {
            let octaves = build_octaves(first_octave, 1.0, octave_count, true, amplitudes);
            let mut target_amplitude: f64 = octaves.iter().map(|o| o.amplitude.abs()).sum();
            let mut normalization_factor = compute_normalization_factor(target_amplitude, &octaves);
            if normalization_factor != 0.0 {
                let parity = parity_normalization_factor(1.0, octave_count, amplitudes);
                target_amplitude *= parity / normalization_factor;
                normalization_factor = parity;
            }
            let first = legacy_fbm(random, first_octave, amplitudes);
            let second = legacy_fbm(random, first_octave, amplitudes);
            let value_factor = normalization_factor as f32;
            let mut layers = Vec::new();
            for layer in first.layers {
                layers.push(Layer {
                    noise: layer.noise,
                    frequency: layer.frequency,
                    amplitude: layer.amplitude * value_factor,
                });
            }
            for layer in second.layers {
                layers.push(Layer {
                    noise: layer.noise,
                    frequency: layer.frequency * INPUT_FACTOR,
                    amplitude: layer.amplitude * value_factor,
                });
            }
            return Self {
                stack: NoiseStack::new(layers),
                max_value: (target_amplitude * TARGET_DEVIATION * 6.0) as f32,
            };
        }
        let base_amplitude = parity_base_amplitude(first_octave, amplitudes);
        let octaves = build_octaves(first_octave, base_amplitude, octave_count, true, amplitudes);
        let target_amplitude: f64 = octaves.iter().map(|o| o.amplitude.abs()).sum();
        let normalization_factor = compute_normalization_factor(target_amplitude, &octaves);
        let first_random = random.next_splitter();
        let second_random = random.next_splitter();
        let mut layers = Vec::with_capacity(octaves.len() * 2);
        for octave in &octaves {
            let seed = format!("octave_{}", octave.index);
            let value_factor = (normalization_factor * octave.amplitude) as f32;
            layers.push(Layer {
                noise: PerlinNoise::new(&mut first_random.split_string(&seed)),
                frequency: octave.frequency,
                amplitude: value_factor,
            });
            layers.push(Layer {
                noise: PerlinNoise::new(&mut second_random.split_string(&seed)),
                frequency: octave.frequency * INPUT_FACTOR,
                amplitude: value_factor,
            });
        }
        Self {
            stack: NoiseStack::new(layers),
            max_value: (target_amplitude * TARGET_DEVIATION * 6.0) as f32,
        }
    }

    #[must_use]
    pub const fn max_value(&self) -> f32 {
        self.max_value
    }
}

impl Noise for NormalNoise {
    #[inline]
    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        self.stack.get(x, y, z)
    }

    #[inline]
    fn add_to_volume(
        &self,
        buffer: &mut [f32],
        volume: &DensityVolume,
        xz_scale: f64,
        y_scale: f64,
        amplitude: f32,
    ) {
        self.stack
            .add_to_volume(buffer, volume, xz_scale, y_scale, amplitude);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::xoroshiro128::Xoroshiro;

    fn assert_volumes_match_samples<N: Noise>(mut new_noise: impl FnMut() -> N) {
        const XZ_SCALE: f64 = 0.75;
        let layers = (0..11)
            .map(|i| Layer {
                noise: new_noise(),
                frequency: LACUNARITY.powi(i - 7),
                amplitude: 1.0 / (i + 1) as f32,
            })
            .collect();
        let stack = NoiseStack::new(layers);
        let expected = |x: f64, y: f64, z: f64| {
            stack.layers.iter().fold(0.0, |sum, layer| {
                let [x, y, z] = [x, y, z].map(|position| position * layer.frequency);
                sum + layer.amplitude * layer.noise.get(x, y, z)
            })
        };
        for volume in [
            DensityVolume::with_block_step(16, 1, 16, -1250, 63, 3750),
            DensityVolume::with_block_step(2, 130, 3, 11, -64, -7),
            DensityVolume::with_block_step(7, 5, 1, -3, -2, 40_000_000),
            DensityVolume::new(5, 49, 5, -16, -64, 32, 4, 8, 4),
        ] {
            for y_scale in [0.0, 0.125, 1.0] {
                let mut values = vec![0.0; volume.size()];
                stack.add_to_volume(&mut values, &volume, XZ_SCALE, y_scale, 1.0);
                for z in 0..volume.size_z {
                    for x in 0..volume.size_x {
                        for y in 0..volume.size_y {
                            let value = values[volume.index_unchecked(x, y, z)];
                            let x = f64::from(volume.block_x(x)) * XZ_SCALE;
                            let y = f64::from(volume.block_y(y)) * y_scale;
                            let z = f64::from(volume.block_z(z)) * XZ_SCALE;
                            let expected = expected(x, y, z).to_bits();
                            assert_eq!(value.to_bits(), expected, "{x} {y} {z}");
                            assert_eq!(stack.get(x, y, z).to_bits(), expected, "{x} {y} {z}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn vectors_give_the_same_noise_as_single_samples() {
        let mut random = Xoroshiro::from_seed(42);
        assert_volumes_match_samples(|| PerlinNoise::new(&mut random));
        assert_volumes_match_samples(|| SmearedPerlinNoise::new(&mut random, 0.25));
    }
}
