use core::f32;

use puffkin_data::{BlockDirection, BlockState, BlockStateId};
use puffkin_util::{
    math::{floor_to_i32, lerp, position::BlockPos},
    random::{RandomGenerator, RandomImpl},
    with_avx2,
};

use crate::generation::proto_chunk::{GenerationCache, ProtoChunk};
use crate::{generation::rule::RuleTest, world::WorldPortalExt};

#[derive(Debug)]
pub struct OreFeature {
    pub size: i32,
    pub discard_chance_on_air_exposure: f32,
    pub targets: Vec<OreTarget>,
}

#[derive(Debug)]
pub struct OreTarget {
    pub target: RuleTest,
    pub state: &'static BlockState,
}

/// How many columns [`widen_spans`] looks at together.
const SPAN_LANES: usize = 4;

with_avx2! {
    /// Widens the spans of columns next to each other along z by the blocks whose center is
    /// inside of a sphere. `remaining` is its squared radius without the distance along x, and
    /// `center_y` is relative to the center of a block.
    #[expect(
        clippy::needless_bitwise_bool,
        reason = "with lazy operators the compiler does one column after the other"
    )]
    fn widen_spans(
        lows: &mut [f64],
        highs: &mut [f64],
        first_z: f64,
        center_z: f64,
        remaining: f64,
        center_y: f64,
        allowed_y: [f64; 2],
    ) {
        const OFFSETS: [f64; SPAN_LANES] = [0.0, 1.0, 2.0, 3.0];

        let mut z = first_z;
        let lows = lows.as_chunks_mut::<SPAN_LANES>().0;
        let highs = highs.as_chunks_mut::<SPAN_LANES>().0;
        for (lows, highs) in lows.iter_mut().zip(highs) {
            for lane in 0..SPAN_LANES {
                let dz = z + OFFSETS[lane] + 0.5 - center_z;
                let remaining = remaining - dz * dz;
                let half_span = remaining.sqrt();
                let low = (center_y - half_span).floor() + 1.0;
                let high = (center_y + half_span).ceil() - 1.0;
                let low = if low > allowed_y[0] { low } else { allowed_y[0] };
                let high = if high < allowed_y[1] { high } else { allowed_y[1] };
                let is_inside = (remaining > 0.0) & (low <= high);
                lows[lane] = if is_inside & (low < lows[lane]) { low } else { lows[lane] };
                highs[lane] = if is_inside & (high > highs[lane]) { high } else { highs[lane] };
            }
            z += SPAN_LANES as f64;
        }
    }
}

impl OreFeature {
    #[expect(clippy::too_many_arguments)]
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        _block_registry: &dyn WorldPortalExt,
        _min_y: i16,
        _height: u16,
        _feature: puffkin_data::placed_feature::PlacedFeature, // This placed feature
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let f = random.next_f32() * f32::consts::PI;
        let g = self.size as f32 / 8.0f32;
        let i = f32::midpoint(self.size as f32 / 16.0f32 * 2.0, 1.0).ceil() as i32;

        let d = pos.0.x as f64 + (f as f64).sin() * g as f64;
        let e = pos.0.x as f64 - (f as f64).sin() * g as f64;
        let h = pos.0.z as f64 + (f as f64).cos() * g as f64;
        let j = pos.0.z as f64 - (f as f64).cos() * g as f64;

        let l = pos.0.y as f64 + random.next_bounded_i32(3) as f64 - 2.0;
        let m = pos.0.y as f64 + random.next_bounded_i32(3) as f64 - 2.0;

        let x_start = pos.0.x - g.ceil() as i32 - i;
        let y_start = pos.0.y - 2 - i;
        let z_start = pos.0.z - g.ceil() as i32 - i;
        let size_xz = 2 * (g.ceil() as i32 + i);

        Self::terrain_reaches(chunk, x_start, z_start, size_xz, y_start)
            && self.generate_vein_part(chunk, random, d, e, h, j, l, m, x_start, z_start, size_xz)
    }

    /// Whether the ocean floor of any column of a square is at `y` or above.
    fn terrain_reaches<T: GenerationCache>(
        chunk: &T,
        x_start: i32,
        z_start: i32,
        size_xz: i32,
        y: i32,
    ) -> bool {
        let (x_end, z_end) = (x_start + size_xz, z_start + size_xz);
        (x_start >> 4..=(x_end - 1) >> 4).any(|chunk_x| {
            (z_start >> 4..=(z_end - 1) >> 4).any(|chunk_z| {
                let mut xs = x_start.max(chunk_x << 4)..x_end.min((chunk_x + 1) << 4);
                let zs = z_start.max(chunk_z << 4)..z_end.min((chunk_z + 1) << 4);
                let Some(proto) = chunk.get_chunk(chunk_x, chunk_z) else {
                    return xs.any(|x| {
                        zs.clone()
                            .any(|z| chunk.ocean_floor_wg_height_exclusive(x, z) >= y)
                    });
                };
                xs.any(|x| {
                    let row = ProtoChunk::local_position_to_height_map_index(x & 15, zs.start & 15);
                    proto.flat_ocean_floor_wg_height_map[row..row + zs.len()]
                        .iter()
                        .any(|&top| i32::from(top) + 1 >= y)
                })
            })
        })
    }

    #[expect(clippy::too_many_arguments)]
    #[expect(clippy::too_many_lines)]
    fn generate_vein_part<T: GenerationCache>(
        &self,
        chunk: &mut T,
        random: &mut RandomGenerator,
        start_x: f64,
        end_x: f64,
        start_z: f64,
        end_z: f64,
        start_y: f64,
        end_y: f64,
        x_start: i32,
        z_start: i32,
        size_xz: i32,
    ) -> bool {
        const STRIDE: usize = 4;
        const X_INDEX: usize = 0;
        const Y_INDEX: usize = 1;
        const Z_INDEX: usize = 2;
        const RADIUS_INDEX: usize = 3;

        let size = self.size as usize;
        let mut data = vec![0.0f64; size * STRIDE];
        let mut max_radius = 0.0f64;
        for i in 0..size {
            let step = i as f32 / self.size as f32;
            let ss = random.next_f64() * f64::from(self.size) / 16.0;
            let r = f64::midpoint(
                f64::from(puffkin_util::math::sin(f32::consts::PI * step) + 1.0) * ss,
                1.0,
            );
            data[i * STRIDE + X_INDEX] = lerp(f64::from(step), start_x, end_x);
            data[i * STRIDE + Y_INDEX] = lerp(f64::from(step), start_y, end_y);
            data[i * STRIDE + Z_INDEX] = lerp(f64::from(step), start_z, end_z);
            data[i * STRIDE + RADIUS_INDEX] = r;
            max_radius = max_radius.max(r);
        }

        let (dx, dy, dz) = (end_x - start_x, end_y - start_y, end_z - start_z);
        let step_dist = (dx * dx + dy * dy + dz * dz).sqrt() / f64::from(self.size);
        for i in 0..size.saturating_sub(1) {
            let radius = data[i * STRIDE + RADIUS_INDEX];
            if radius <= 0.0 {
                continue;
            }
            for j in i + 1..size {
                let other_radius = data[j * STRIDE + RADIUS_INDEX];
                if other_radius <= 0.0 {
                    continue;
                }
                let dist = (j - i) as f64 * step_dist;
                let dr = radius - other_radius;
                if dr * dr > dist * dist {
                    if dr <= 0.0 {
                        data[i * STRIDE + RADIUS_INDEX] = -1.0;
                        break;
                    }
                    data[j * STRIDE + RADIUS_INDEX] = -1.0;
                }
                if dist > max_radius {
                    break;
                }
            }
        }

        let bottom_y = i32::from(chunk.bottom_y());
        let allowed_y = [bottom_y, bottom_y + i32::from(chunk.height()) - 1].map(f64::from);
        let grid_max_x = x_start + size_xz - 1;
        let grid_max_z = z_start + size_xz - 1;
        // `widen_spans` looks at a few columns more at the end of a row.
        let row_len = size_xz as usize + SPAN_LANES - 1;
        let mut lows = vec![f64::INFINITY; size_xz as usize * row_len];
        let mut highs = vec![f64::NEG_INFINITY; size_xz as usize * row_len];
        let mut touched_min_x = size_xz;
        let mut touched_max_x = -1;
        let mut touched_min_z = size_xz;
        let mut touched_max_z = -1;

        for i in 0..size {
            let r = data[i * STRIDE + RADIUS_INDEX];
            if r < 0.0 {
                continue;
            }
            let r_sq = r * r;
            let xx = data[i * STRIDE + X_INDEX];
            let yy = data[i * STRIDE + Y_INDEX];
            let zz = data[i * STRIDE + Z_INDEX];
            let x_min = floor_to_i32(xx - r).max(x_start);
            let z_min = floor_to_i32(zz - r).max(z_start);
            let x_max = floor_to_i32(xx + r).clamp(x_min, grid_max_x);
            let z_max = floor_to_i32(zz + r).clamp(z_min, grid_max_z);
            touched_min_x = touched_min_x.min(x_min - x_start);
            touched_max_x = touched_max_x.max(x_max - x_start);
            touched_min_z = touched_min_z.min(z_min - z_start);
            touched_max_z = touched_max_z.max(z_max - z_start);

            let len = ((z_max - z_min) as usize + 1).next_multiple_of(SPAN_LANES);
            for x in x_min..=x_max {
                let dx = f64::from(x) + 0.5 - xx;
                let remaining = r_sq - dx * dx;
                if remaining <= 0.0 {
                    continue;
                }
                let start = (x - x_start) as usize * row_len + (z_min - z_start) as usize;
                widen_spans(
                    &mut lows[start..start + len],
                    &mut highs[start..start + len],
                    f64::from(z_min),
                    zz,
                    remaining,
                    yy - 0.5,
                    allowed_y,
                );
            }
        }

        let tests_only_state = self
            .targets
            .iter()
            .all(|target| target.target.tests_only_state());
        let mut last_match = None;
        let mut placed = 0;
        for grid_x in touched_min_x..=touched_max_x {
            let x = x_start + grid_x;
            let row = grid_x as usize * row_len;
            for grid_z in touched_min_z..=touched_max_z {
                let index = row + grid_z as usize;
                if lows[index] > highs[index] {
                    continue;
                }
                let z = z_start + grid_z;
                for y in lows[index] as i32..=highs[index] as i32 {
                    let ore_pos = BlockPos::new(x, y, z);
                    let block_state = GenerationCache::get_block_state(chunk, &ore_pos.0);
                    let target = match last_match {
                        Some((state, target)) if state == block_state => target,
                        _ => {
                            let target =
                                Self::matching_target(&self.targets, block_state, random, y);
                            last_match = tests_only_state.then_some((block_state, target));
                            target
                        }
                    };
                    if let Some(target) = target
                        && Self::check_air_exposure(
                            self.discard_chance_on_air_exposure,
                            chunk,
                            random,
                            &ore_pos,
                        )
                    {
                        chunk.set_known_shape(&ore_pos.0, target.state);
                        placed += 1;
                    }
                }
            }
        }
        placed > 0
    }

    pub fn matching_target<'t>(
        targets: &'t [OreTarget],
        state: BlockStateId,
        random: &mut RandomGenerator,
        y: i32,
    ) -> Option<&'t OreTarget> {
        targets
            .iter()
            .find(|target| target.target.test(state, y, random))
    }

    pub fn check_air_exposure<T: GenerationCache>(
        discard_chance: f32,
        chunk: &T,
        random: &mut RandomGenerator,
        pos: &BlockPos,
    ) -> bool {
        Self::should_not_discard(random, discard_chance) || !Self::is_exposed_to_air(chunk, pos)
    }

    pub fn should_not_discard(random: &mut RandomGenerator, chance: f32) -> bool {
        if chance <= 0.0f32 {
            return true;
        }
        if chance >= 1.0f32 {
            return false;
        }
        random.next_f32() >= chance
    }

    pub fn is_exposed_to_air<T: GenerationCache>(chunk: &T, pos: &BlockPos) -> bool {
        for dir in BlockDirection::all() {
            if GenerationCache::get_block_state(chunk, &pos.offset(dir.to_offset()).0)
                .to_state()
                .is_air()
            {
                return true;
            }
        }
        false
    }
}
