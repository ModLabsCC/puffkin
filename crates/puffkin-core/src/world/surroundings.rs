//! Reads the blocks around a position at once instead of one by one.

use puffkin_data::{Block, BlockState, BlockStateId};
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_world::chunk::{ChunkSections, palette::BlockPalette};

use super::World;

/// How many steps along the axes [`Surroundings`] reach.
const REACH: i32 = 2;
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
}

impl World {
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
