//! Reads the blocks around a position at once instead of one by one.

use puffkin_data::{Block, BlockState, BlockStateId, block_properties::is_air};
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_world::chunk::{ChunkSections, palette::BlockPalette};

use super::World;

/// How many steps along the axes [`Surroundings`] reach.
pub(super) const REACH: i32 = 2;
const SIDE: i32 = 2 * REACH + 1;

/// The blocks up to two steps away from a position, itself included, as they were when they were
/// read. Blocks that aren't loaded are air, as in [`World::get_block_state`].
#[derive(Clone)]
pub struct Surroundings {
    states: [BlockStateId; (SIDE * SIDE * SIDE) as usize],
}

impl Surroundings {
    const fn index(offset: Vector3<i32>) -> usize {
        (((offset.y + REACH) * SIDE + offset.z + REACH) * SIDE + offset.x + REACH) as usize
    }

    /// The block `offset` away from the center, at most two steps in total.
    #[must_use]
    pub fn get(&self, offset: Vector3<i32>) -> &'static BlockState {
        debug_assert!(offset.x.abs() + offset.y.abs() + offset.z.abs() <= REACH);
        BlockState::from_id(self.states[Self::index(offset)])
    }

    /// Whether one of them can change what it does without a new state.
    pub(super) fn have_block_entity(&self) -> bool {
        let states = self.states.iter().filter(|&&state| !is_air(state));
        states
            .copied()
            .any(|state| state.to_block().has_block_entity())
    }
}

/// The most blocks that [`BlocksInBox`] holds without an allocation, enough for most entities.
const FEW_BLOCKS: usize = 64;
/// The most blocks that [`BlocksInBox`] reads at once.
const MANY_BLOCKS: usize = 512;

/// The blocks between two corners as they were when they were read, each like
/// [`World::get_block_state_id`]. Those outside and in larger boxes are read one by one.
pub struct BlocksInBox<'w> {
    world: &'w World,
    min: BlockPos,
    max: BlockPos,
    /// The blocks along each axis, 0 in a larger box.
    size: Vector3<i32>,
    /// The blocks in the order of [`BlockPos::iterate`].
    few: [BlockStateId; FEW_BLOCKS],
    /// Holds them instead if there are more.
    many: Vec<BlockStateId>,
}

impl BlocksInBox<'_> {
    const fn count(&self) -> usize {
        (self.size.x * self.size.y * self.size.z) as usize
    }

    fn states(&self) -> &[BlockStateId] {
        if self.many.is_empty() {
            &self.few[..self.count()]
        } else {
            &self.many
        }
    }

    #[must_use]
    pub fn get(&self, pos: &BlockPos) -> BlockStateId {
        let offset = pos.0.sub(&self.min.0);
        let is_inside = (0..self.size.x).contains(&offset.x)
            && (0..self.size.y).contains(&offset.y)
            && (0..self.size.z).contains(&offset.z);
        if !is_inside {
            return self.world.get_block_state_id(pos);
        }
        let index = (offset.z * self.size.y + offset.y) * self.size.x + offset.x;
        self.states()[index as usize]
    }

    /// Every block but air, in the order of [`BlockPos::iterate`].
    pub fn without_air(&self) -> impl Iterator<Item = (BlockPos, BlockStateId)> {
        let (length, height) = (self.size.x as usize, self.size.y as usize);
        let read = self.states().iter().enumerate();
        let read = read.filter(|(_, state)| !is_air(**state));
        let read = read.map(move |(index, &state)| {
            let (row, x) = (index / length, index % length);
            let (z, y) = (row / height, row % height);
            let offset = Vector3::new(x as i32, y as i32, z as i32);
            (self.min.offset(offset), state)
        });
        let unread = (length == 0).then(|| BlockPos::iterate(self.min, self.max));
        let unread = unread.into_iter().flatten();
        let unread = unread.map(|pos| (pos, self.world.get_block_state_id(&pos)));
        read.chain(unread.filter(|(_, state)| !is_air(*state)))
    }

    /// Whether all blocks are known to be air. Those of larger boxes never are.
    #[must_use]
    pub fn is_air(&self) -> bool {
        self.size.x > 0 && self.states().iter().all(|&state| is_air(state))
    }
}

impl World {
    /// Reads the blocks from `min` to `max`. Finds and locks each chunk only once, which costs
    /// more than reading the blocks.
    #[must_use]
    pub fn read_box(&self, min: BlockPos, max: BlockPos) -> BlocksInBox<'_> {
        let mut blocks = BlocksInBox {
            world: self,
            min,
            max,
            size: Vector3::new(0, 0, 0),
            few: [BlockStateId::AIR; FEW_BLOCKS],
            many: Vec::new(),
        };
        let length = |min: i32, max: i32| i64::from(max) - i64::from(min) + 1;
        let (x, y, z) = (
            length(min.0.x, max.0.x),
            length(min.0.y, max.0.y),
            length(min.0.z, max.0.z),
        );
        let limit = MANY_BLOCKS as i64;
        if [x, y, z].iter().any(|&length| length < 1 || length > limit) || x * y * z > limit {
            return blocks;
        }
        blocks.size = Vector3::new(x as i32, y as i32, z as i32);
        if blocks.count() > FEW_BLOCKS {
            blocks.many = vec![BlockStateId::AIR; blocks.count()];
        }

        let (first, last) = (min.chunk_position(), max.chunk_position());
        for chunk_x in first.x..=last.x {
            for chunk_z in first.y..=last.y {
                let origin = BlockPos::new(chunk_x * 16, 0, chunk_z * 16);
                if Self::is_valid_horizontally(origin) {
                    self.level
                        .read_chunk_sync(&Vector2::new(chunk_x, chunk_z), |chunk| {
                            blocks.read_chunk(&chunk.section, &origin);
                        });
                }
            }
        }
        blocks
    }

    /// Finds and locks each chunk only once, which costs more than reading the blocks.
    #[must_use]
    pub fn read_surroundings(&self, center: &BlockPos) -> Surroundings {
        let mut states = [Block::AIR.default_state.id; (SIDE * SIDE * SIDE) as usize];
        let corner = |reach| BlockPos(center.0.add_raw(reach, 0, reach)).chunk_position();
        let (first, last) = (corner(-REACH), corner(REACH));
        for chunk_x in first.x..=last.x {
            for chunk_z in first.y..=last.y {
                let origin = BlockPos::new(chunk_x * 16, 0, chunk_z * 16);
                if Self::is_valid_horizontally(origin) {
                    self.level
                        .read_chunk_sync(&Vector2::new(chunk_x, chunk_z), |chunk| {
                            let relative = center.0.sub(&origin.0);
                            read_chunk(&chunk.section, relative, &mut states);
                        });
                }
            }
        }
        Surroundings { states }
    }

    /// The blocks at `offsets` from `pos`, each like [`World::get_block_state_id`]. Finds and
    /// locks every chunk only once.
    #[must_use]
    pub fn read_blocks<const N: usize>(
        &self,
        pos: &BlockPos,
        offsets: &[Vector3<i32>; N],
    ) -> [BlockStateId; N] {
        const { assert!(N <= u32::BITS as usize) };
        let mut states = [Block::AIR.default_state.id; N];
        // A bit for each block that wasn't read yet.
        let mut waiting = ((1u64 << N) - 1) as u32;
        while waiting != 0 {
            let chunk_pos = pos
                .offset(offsets[waiting.trailing_zeros() as usize])
                .chunk_position();
            let origin = BlockPos::new(chunk_pos.x * 16, 0, chunk_pos.y * 16);
            let center = pos.0.sub(&origin.0);
            let mut here = 0;
            for (index, offset) in offsets.iter().enumerate() {
                let is_here = ((center.x + offset.x) | (center.z + offset.z)) & !15 == 0;
                here |= u32::from(is_here) << index;
            }
            waiting &= !here;
            if !Self::is_valid_horizontally(origin) {
                continue;
            }
            self.level.read_chunk_sync(&chunk_pos, |chunk| {
                chunk.section.with_blocks(|sections| {
                    while here != 0 {
                        let index = here.trailing_zeros() as usize;
                        here &= here - 1;
                        let relative = center.add(&offsets[index]);
                        if let Ok(y) = usize::try_from(relative.y - chunk.section.min_y)
                            && let Some(section) = sections.get(y / BlockPalette::SIZE)
                        {
                            states[index] = section.get(
                                relative.x as usize,
                                y % BlockPalette::SIZE,
                                relative.z as usize,
                            );
                        }
                    }
                });
            });
        }
        states
    }
}

impl BlocksInBox<'_> {
    /// Reads the part that is in the chunk with its lowest corner at `origin`.
    fn read_chunk(&mut self, chunk: &ChunkSections, origin: &BlockPos) {
        let (min, max) = (self.min.0.sub(&origin.0), self.max.0.sub(&origin.0));
        let last = BlockPalette::SIZE as i32 - 1;
        let (first_x, end_x) = (min.x.max(0), max.x.min(last) + 1);
        let size = self.size;
        let states = if self.many.is_empty() {
            &mut self.few[..]
        } else {
            &mut self.many
        };
        chunk.with_blocks(|sections| {
            for y in min.y.max(chunk.min_y)..=max.y {
                let relative_y = (y - chunk.min_y) as usize;
                let Some(section) = sections.get(relative_y / BlockPalette::SIZE) else {
                    return;
                };
                for z in min.z.max(0)..=max.z.min(last) {
                    let row = ((z - min.z) * size.y + y - min.y) * size.x - min.x;
                    for x in first_x..end_x {
                        states[(row + x) as usize] =
                            section.get(x as usize, relative_y % BlockPalette::SIZE, z as usize);
                    }
                }
            }
        });
    }
}

/// Reads the part that is in one chunk. `center` counts from the chunk's lowest corner and can be
/// outside of it.
fn read_chunk(
    chunk: &ChunkSections,
    center: Vector3<i32>,
    states: &mut [BlockStateId; (SIDE * SIDE * SIDE) as usize],
) {
    let size = BlockPalette::SIZE as i32;
    let inside = |center: i32, reach: i32| (-reach).max(-center)..(reach + 1).min(size - center);
    chunk.with_blocks(|sections| {
        for y in -REACH..=REACH {
            let relative_y = center.y + y - chunk.min_y;
            let Some(section) = usize::try_from(relative_y.div_euclid(size))
                .ok()
                .and_then(|index| sections.get(index))
            else {
                continue;
            };
            let section_y = relative_y.rem_euclid(size) as usize;
            let reach_z = REACH - y.abs();
            for z in inside(center.z, reach_z) {
                for x in inside(center.x, reach_z - z.abs()) {
                    states[Surroundings::index(Vector3::new(x, y, z))] =
                        section.get((center.x + x) as usize, section_y, (center.z + z) as usize);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::REACH;
    use puffkin_data::{BlockStateId, dimension::Dimension};
    use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
    use puffkin_world::chunk::ChunkData;

    /// The corner of four chunks, with one of them missing, and both ends of the build height.
    #[tokio::test]
    async fn surroundings_are_the_blocks_that_single_reads_give() {
        let folder = tempfile::tempdir().unwrap();
        let world = crate::test_support::world(&folder);
        let (bottom, top) = (Dimension::OVERWORLD.min_y, world.get_top_y());
        for (chunk_x, chunk_z) in [(-1, -1), (0, -1), (0, 0)] {
            let chunk = ChunkData::empty_sync(chunk_x, chunk_z);
            for y in (bottom..bottom + 4).chain(60..70).chain(top - 3..=top) {
                for x in 0..16 {
                    for z in 0..16 {
                        // Every block near a center has a different state.
                        let id = (y & 15) as usize * 256 + z * 16 + x + 1;
                        let state = BlockStateId::new(id as u16).unwrap();
                        chunk.section.set_block_absolute_y(x, y, z, state);
                    }
                }
            }
            let position = Vector2::new(chunk_x, chunk_z);
            world.level.loaded_chunks.insert(position, chunk);
        }

        for (x, z) in [(0, 0), (-1, -1), (1, -2), (-2, 1), (8, 8), (14, -8)] {
            for y in [bottom - 1, bottom, 64, top, top + 1] {
                let center = BlockPos::new(x, y, z);
                let row = [0, 1, 2, 3, 4, 5].map(|step| Vector3::new(step - 3, step % 2, 3 - step));
                let single = row.map(|offset| world.get_block_state_id(&center.offset(offset)));
                assert_eq!(
                    world.read_blocks(&center, &row),
                    single,
                    "row at {center:?}"
                );
                for (reach, size) in [(0, 1), (1, 3), (2, 4), (4, 7), (4, 9)] {
                    let min = center.offset(Vector3::new(-reach, -reach, -reach));
                    let max = min.offset(Vector3::new(size - 1, size - 1, size - 1));
                    let mut single: Vec<_> = BlockPos::iterate(min, max)
                        .map(|pos| (pos, world.get_block_state_id(&pos)))
                        .collect();
                    let read = world.read_box(min, max);
                    for (pos, state) in &single {
                        assert_eq!(read.get(pos), *state, "{pos:?} in a box at {center:?}");
                    }
                    single.retain(|(_, state)| *state != BlockStateId::AIR);
                    assert_eq!(read.without_air().collect::<Vec<_>>(), single);
                    assert_eq!(read.is_air(), single.is_empty() && size < 9);
                }
                let blocks = world.read_surroundings(&center);
                for dx in -REACH..=REACH {
                    for dy in -REACH..=REACH {
                        for dz in -REACH..=REACH {
                            let offset = Vector3::new(dx, dy, dz);
                            if dx.abs() + dy.abs() + dz.abs() <= REACH {
                                let single = world.get_block_state(&center.offset(offset));
                                let read = blocks.get(offset);
                                assert_eq!(read.id, single.id, "{offset:?} from {center:?}");
                            }
                        }
                    }
                }
            }
        }
    }
}
