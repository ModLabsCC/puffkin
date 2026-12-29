#![expect(
    clippy::inline_always,
    reason = "`with_avx2!` only compiles code that is inlined for AVX2"
)]

use puffkin_util::{
    math::{block_box::BlockBox, vector3::Vector3},
    with_avx2,
};

use super::{
    chunk_noise_router::{ChunkNoiseFunctionComponent, MutableChunkNoiseFunctionComponentImpl},
    density_function::{
        NoiseFunctionComponentRange,
        beardifier::{Beardifier, BeardifierJunction, BeardifierStructure},
    },
    density_volume::{DensityBuffer, DensityVolume},
};

pub struct ChunkNoiseFunctionBuilderOptions {
    pub beardifier_structures: Vec<BeardifierStructure>,
    pub beardifier_junctions: Vec<BeardifierJunction>,
    pub affected_box: Option<BlockBox>,
}

impl ChunkNoiseFunctionBuilderOptions {
    #[must_use]
    pub const fn new(
        beardifier_structures: Vec<BeardifierStructure>,
        beardifier_junctions: Vec<BeardifierJunction>,
        affected_box: Option<BlockBox>,
    ) -> Self {
        Self {
            beardifier_structures,
            beardifier_junctions,
            affected_box,
        }
    }
}

pub struct Cache {
    pub(crate) input_index: usize,
    volume: Option<DensityVolume>,
    buffer: Option<DensityBuffer>,
    value_key: Option<Vector3<i32>>,
    value: f32,
    min_value: f32,
    max_value: f32,
}

impl Cache {
    #[must_use]
    pub const fn new(input_index: usize, min_value: f32, max_value: f32) -> Self {
        Self {
            input_index,
            volume: None,
            buffer: None,
            value_key: None,
            value: 0.0,
            min_value,
            max_value,
        }
    }
}

impl NoiseFunctionComponentRange for Cache {
    #[inline]
    fn min(&self) -> f32 {
        self.min_value
    }

    #[inline]
    fn max(&self) -> f32 {
        self.max_value
    }
}

impl MutableChunkNoiseFunctionComponentImpl for Cache {
    fn sample(
        &mut self,
        component_stack: &mut [ChunkNoiseFunctionComponent],
        pos: &Vector3<i32>,
    ) -> f32 {
        if self.value_key == Some(*pos) {
            return self.value;
        }
        if let (Some(volume), Some(buffer)) = (&self.volume, &self.buffer)
            && let Some(index) = volume.index_of_block(pos.x, pos.y, pos.z)
        {
            return buffer[index];
        }
        let value = ChunkNoiseFunctionComponent::sample_from_stack(
            &mut component_stack[..=self.input_index],
            pos,
        );
        self.value_key = Some(*pos);
        self.value = value;
        value
    }

    fn sample_volume(
        &mut self,
        component_stack: &mut [ChunkNoiseFunctionComponent],
        buffer: &mut [f32],
        volume: &DensityVolume,
    ) {
        if let (Some(cached_volume), Some(cached)) = (&self.volume, &self.buffer)
            && cached_volume.starts_with(volume)
        {
            for (column, cached) in buffer
                .chunks_exact_mut(volume.size_y)
                .zip(cached.chunks_exact(cached_volume.size_y))
            {
                column.copy_from_slice(&cached[..volume.size_y]);
            }
            return;
        }
        self.buffer = None;
        let mut cached = DensityBuffer::acquire(volume);
        ChunkNoiseFunctionComponent::sample_volume_from_stack(
            &mut component_stack[..=self.input_index],
            &mut cached,
            volume,
        );
        buffer.copy_from_slice(&cached);
        self.volume = Some(*volume);
        self.buffer = Some(cached);
    }
}

/// How the outputs along one axis lie between the samples, vanilla `Upscaler.AxisPlan`.
struct AxisPlan {
    /// Every output is a sample itself.
    exactly_aligned: bool,
    sample_count: usize,
    sample_min_block: i32,
    sample_step: i32,
    /// Where the first cell starts, in outputs.
    min_cell_output: i32,
    /// In outputs.
    cell_size: i32,
}

impl AxisPlan {
    /// Vanilla `UpscaleFunction.Axis.planUpsample`. `None` if the outputs don't hit the same
    /// places in every cell.
    fn new(cell_size: i32, min_block: i32, size: usize, step: i32) -> Option<Self> {
        let is_multiple = |value: i32, factor: i32| value.rem_euclid(factor) == 0;
        let step = if size == 1 { cell_size } else { step };
        let max_block = min_block + (size as i32 - 1) * step;
        if is_multiple(step, cell_size) && is_multiple(min_block, cell_size) {
            return Some(Self {
                exactly_aligned: true,
                sample_count: size,
                sample_min_block: min_block,
                sample_step: step,
                min_cell_output: 0,
                cell_size: 1,
            });
        }
        let min_cell = min_block.div_euclid(cell_size);
        let last_sample =
            max_block.div_euclid(cell_size) + i32::from(!is_multiple(max_block, cell_size));
        let min_cell_blocks = min_cell * cell_size - min_block;
        let output_step = if size == 1 { 1 } else { step };
        if !is_multiple(cell_size, step) || !is_multiple(min_cell_blocks, output_step) {
            return None;
        }
        Some(Self {
            exactly_aligned: false,
            sample_count: (last_sample - min_cell + 1) as usize,
            sample_min_block: min_cell * cell_size,
            sample_step: cell_size,
            min_cell_output: min_cell_blocks / output_step,
            cell_size: cell_size / output_step,
        })
    }

    fn next_sample(&self, sample: usize) -> usize {
        (sample + 1).min(self.sample_count - 1)
    }

    /// The cell of an output and the position in it.
    const fn cell(&self, output: usize) -> (usize, i32) {
        let output = output as i32 - self.min_cell_output;
        ((output / self.cell_size) as usize, output % self.cell_size)
    }

    /// `fill_column` for whole cells of a known size, which the compiler can vectorize.
    #[inline(always)]
    fn fill_cells<const SIZE: usize>(&self, samples: &[f32], cells: &mut [[f32; SIZE]]) {
        let in_cell: [f32; SIZE] = std::array::from_fn(|y| y as f32);
        for (sample, cell) in cells.iter_mut().enumerate() {
            let value = samples[sample];
            let step = (samples[self.next_sample(sample)] - value) * (1.0 / SIZE as f32);
            for (output, y) in cell.iter_mut().zip(in_cell) {
                *output = value + step * y;
            }
        }
    }

    /// Vanilla `PolymorphicUpscaler.fillCellY` for all cells of a column.
    #[inline(always)]
    fn fill_column(&self, samples: &[f32], column: &mut [f32]) {
        if self.exactly_aligned {
            column.copy_from_slice(samples);
            return;
        }
        if self.min_cell_output == 0 && column.len().is_multiple_of(8) {
            match self.cell_size {
                4 => return self.fill_cells(samples, column.as_chunks_mut::<4>().0),
                8 => return self.fill_cells(samples, column.as_chunks_mut::<8>().0),
                _ => {}
            }
        }
        let cell_size_inv = 1.0 / self.cell_size as f32;
        let mut rest = column;
        let mut start = -self.min_cell_output;
        for (sample, &value) in samples.iter().enumerate() {
            let count = rest.len().min((self.cell_size - start) as usize);
            let (outputs, above) = rest.split_at_mut(count);
            let step = (samples[self.next_sample(sample)] - value) * cell_size_inv;
            for (output, y) in outputs.iter_mut().zip(start..) {
                *output = value + step * y as f32;
            }
            rest = above;
            start = 0;
        }
    }
}

/// Vanilla `Upscaler.Coefficients.Linear`, which rounds differently from a `lerp`.
#[inline(always)]
fn interpolate(alpha: f32, first: f32, second: f32) -> f32 {
    (1.0 - alpha) * first + alpha * second
}

#[inline(always)]
fn interpolate_all(output: &mut [f32], alpha: f32, first: &[f32], second: &[f32]) {
    for ((output, first), second) in output.iter_mut().zip(first).zip(second) {
        *output = interpolate(alpha, *first, *second);
    }
}

/// Vanilla's `UpscaleFunction` with linear interpolation on every axis.
pub struct Interpolated {
    pub(crate) input_index: usize,
    cell_size_xz: i32,
    cell_size_y: i32,
    min_value: f32,
    max_value: f32,
}

impl Interpolated {
    #[must_use]
    pub const fn new(
        input_index: usize,
        cell_size_xz: i32,
        cell_size_y: i32,
        min_value: f32,
        max_value: f32,
    ) -> Self {
        Self {
            input_index,
            cell_size_xz,
            cell_size_y,
            min_value,
            max_value,
        }
    }

    /// `None` if only a volume of all blocks can be interpolated.
    fn plan(&self, volume: &DensityVolume) -> Option<[AxisPlan; 3]> {
        let (xz, y) = (self.cell_size_xz, self.cell_size_y);
        Some([
            AxisPlan::new(xz, volume.min_block_x, volume.size_x, volume.step_block_x)?,
            AxisPlan::new(y, volume.min_block_y, volume.size_y, volume.step_block_y)?,
            AxisPlan::new(xz, volume.min_block_z, volume.size_z, volume.step_block_z)?,
        ])
    }

    const fn sample_volume_of([x, y, z]: &[AxisPlan; 3]) -> DensityVolume {
        DensityVolume::new(
            x.sample_count,
            y.sample_count,
            z.sample_count,
            x.sample_min_block,
            y.sample_min_block,
            z.sample_min_block,
            x.sample_step,
            y.sample_step,
            z.sample_step,
        )
    }

    /// All blocks between the ones of `volume`.
    const fn block_volume(volume: &DensityVolume) -> DensityVolume {
        DensityVolume::with_block_step(
            (volume.size_x - 1) * volume.step_block_x as usize + 1,
            (volume.size_y - 1) * volume.step_block_y as usize + 1,
            (volume.size_z - 1) * volume.step_block_z as usize + 1,
            volume.min_block_x,
            volume.min_block_y,
            volume.min_block_z,
        )
    }

    /// The cell corners that the blocks of `volume` are interpolated from.
    pub(crate) fn corner_volume(&self, volume: &DensityVolume) -> DensityVolume {
        let plan = self.plan(volume);
        let plan = plan.or_else(|| self.plan(&Self::block_volume(volume)));
        plan.map_or(*volume, |plan| Self::sample_volume_of(&plan))
    }

    /// Vanilla `UpscaleFunction.Sampler.sampleAndUpscale`.
    fn sample_and_upscale(
        &self,
        component_stack: &mut [ChunkNoiseFunctionComponent],
        buffer: &mut [f32],
        volume: &DensityVolume,
        plan: &[AxisPlan; 3],
    ) {
        let input = &mut component_stack[..=self.input_index];
        let [x, y, z] = plan;
        if x.exactly_aligned && y.exactly_aligned && z.exactly_aligned {
            ChunkNoiseFunctionComponent::sample_volume_from_stack(input, buffer, volume);
            return;
        }
        let samples = Self::sample_volume_of(plan);
        let mut corners = DensityBuffer::acquire(&samples);
        ChunkNoiseFunctionComponent::sample_volume_from_stack(input, &mut corners, &samples);

        upscale(buffer, volume, &corners, &samples, plan);
    }
}

with_avx2! {
    /// Fills `buffer` from the `corners` of its cells.
    fn upscale(
        buffer: &mut [f32],
        volume: &DensityVolume,
        corners: &[f32],
        samples: &DensityVolume,
        plan: &[AxisPlan; 3],
    ) {
        let [x, y, z] = plan;
        let height = samples.size_y;
        let column = |x: usize, z: usize| &corners[samples.index_unchecked(x, 0, z)..][..height];
        let mut plane = DensityBuffer::with_len(height * samples.size_z);
        let mut edge = DensityBuffer::with_len(height);
        for output_x in 0..volume.size_x {
            let (cell, in_cell) = x.cell(output_x);
            let alpha = in_cell as f32 / x.cell_size as f32;
            for (sample_z, output) in plane.chunks_exact_mut(height).enumerate() {
                let next = x.next_sample(cell);
                interpolate_all(
                    output,
                    alpha,
                    column(cell, sample_z),
                    column(next, sample_z),
                );
            }
            for output_z in 0..volume.size_z {
                let (cell, in_cell) = z.cell(output_z);
                let first = &plane[cell * height..][..height];
                let second = &plane[z.next_sample(cell) * height..][..height];
                if y.exactly_aligned && !z.exactly_aligned {
                    // Vanilla has a faster way here, which rounds differently again.
                    let cell_size_inv = 1.0 / z.cell_size as f32;
                    for ((output, first), second) in edge.iter_mut().zip(first).zip(second) {
                        *output = first + (second - first) * cell_size_inv * in_cell as f32;
                    }
                } else {
                    let alpha = in_cell as f32 / z.cell_size as f32;
                    interpolate_all(&mut edge, alpha, first, second);
                }
                let start = volume.index_unchecked(output_x, 0, output_z);
                y.fill_column(&edge, &mut buffer[start..start + volume.size_y]);
            }
        }
    }
}

impl NoiseFunctionComponentRange for Interpolated {
    #[inline]
    fn min(&self) -> f32 {
        self.min_value
    }

    #[inline]
    fn max(&self) -> f32 {
        self.max_value
    }
}

impl MutableChunkNoiseFunctionComponentImpl for Interpolated {
    fn sample(
        &mut self,
        component_stack: &mut [ChunkNoiseFunctionComponent],
        pos: &Vector3<i32>,
    ) -> f32 {
        let x_in_cell = pos.x.rem_euclid(self.cell_size_xz);
        let y_in_cell = pos.y.rem_euclid(self.cell_size_y);
        let z_in_cell = pos.z.rem_euclid(self.cell_size_xz);
        if x_in_cell == 0 && y_in_cell == 0 && z_in_cell == 0 {
            return ChunkNoiseFunctionComponent::sample_from_stack(
                &mut component_stack[..=self.input_index],
                pos,
            );
        }
        let cell_volume = DensityVolume::new(
            2,
            2,
            2,
            pos.x - x_in_cell,
            pos.y - y_in_cell,
            pos.z - z_in_cell,
            self.cell_size_xz,
            self.cell_size_y,
            self.cell_size_xz,
        );
        let mut corners = DensityBuffer::acquire(&cell_volume);
        ChunkNoiseFunctionComponent::sample_volume_from_stack(
            &mut component_stack[..=self.input_index],
            &mut corners,
            &cell_volume,
        );
        let alpha = |in_cell: i32, cell_size: i32| in_cell as f32 / cell_size as f32;
        let edge = |y: usize, z: usize| {
            interpolate(
                alpha(x_in_cell, self.cell_size_xz),
                corners[cell_volume.index_unchecked(0, y, z)],
                corners[cell_volume.index_unchecked(1, y, z)],
            )
        };
        let [bottom, top] = [0, 1]
            .map(|y| interpolate(alpha(z_in_cell, self.cell_size_xz), edge(y, 0), edge(y, 1)));
        interpolate(alpha(y_in_cell, self.cell_size_y), bottom, top)
    }

    fn sample_volume(
        &mut self,
        component_stack: &mut [ChunkNoiseFunctionComponent],
        buffer: &mut [f32],
        volume: &DensityVolume,
    ) {
        if let Some(plan) = self.plan(volume) {
            self.sample_and_upscale(component_stack, buffer, volume, &plan);
            return;
        }
        let block_volume = Self::block_volume(volume);
        let Some(plan) = self.plan(&block_volume) else {
            return;
        };
        let mut blocks = DensityBuffer::acquire(&block_volume);
        self.sample_and_upscale(component_stack, &mut blocks, &block_volume, &plan);
        volume.fill_with(buffer, |pos| {
            block_volume
                .index_of_block(pos.x, pos.y, pos.z)
                .map_or(0.0, |index| blocks[index])
        });
    }
}

pub enum ChunkSpecificNoiseFunctionComponent {
    Cache(Cache),
    Interpolated(Interpolated),
    Beardifier(Beardifier),
}

impl NoiseFunctionComponentRange for ChunkSpecificNoiseFunctionComponent {
    #[inline]
    fn min(&self) -> f32 {
        match self {
            Self::Cache(c) => c.min(),
            Self::Interpolated(i) => i.min(),
            Self::Beardifier(b) => b.min(),
        }
    }

    #[inline]
    fn max(&self) -> f32 {
        match self {
            Self::Cache(c) => c.max(),
            Self::Interpolated(i) => i.max(),
            Self::Beardifier(b) => b.max(),
        }
    }
}

impl MutableChunkNoiseFunctionComponentImpl for ChunkSpecificNoiseFunctionComponent {
    #[inline]
    fn sample(
        &mut self,
        component_stack: &mut [ChunkNoiseFunctionComponent],
        pos: &Vector3<i32>,
    ) -> f32 {
        match self {
            Self::Cache(c) => c.sample(component_stack, pos),
            Self::Interpolated(i) => i.sample(component_stack, pos),
            Self::Beardifier(b) => b.sample(component_stack, pos),
        }
    }

    #[inline]
    fn sample_volume(
        &mut self,
        component_stack: &mut [ChunkNoiseFunctionComponent],
        buffer: &mut [f32],
        volume: &DensityVolume,
    ) {
        match self {
            Self::Cache(c) => c.sample_volume(component_stack, buffer, volume),
            Self::Interpolated(i) => i.sample_volume(component_stack, buffer, volume),
            Self::Beardifier(b) => b.sample_volume(component_stack, buffer, volume),
        }
    }
}
