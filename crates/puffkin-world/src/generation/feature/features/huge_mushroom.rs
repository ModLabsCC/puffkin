use puffkin_data::tag;
use puffkin_data::{
    BlockState,
    block_properties::{BlockProperties, BrownMushroomBlockLikeProperties},
};
use puffkin_util::{
    math::position::BlockPos,
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::block_predicate::BlockPredicate;
use crate::generation::block_state_provider::BlockStateProvider;
use crate::generation::proto_chunk::GenerationCache;
use crate::world::WorldPortalExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HugeMushroomCap {
    /// A flat cap without corners.
    Brown,
    /// A dome that covers the upper part of the stem.
    Red,
}

/// Vanilla's `AbstractHugeMushroomFeature`.
#[derive(Debug)]
pub struct HugeMushroomFeature {
    pub cap: HugeMushroomCap,
    pub cap_provider: BlockStateProvider,
    pub stem_provider: BlockStateProvider,
    pub foliage_radius: i32,
    pub can_place_on: BlockPredicate,
}

impl HugeMushroomFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        origin: BlockPos,
    ) -> bool {
        let tree_height = Self::tree_height(random);
        if !self.is_valid_position(chunk, block_registry, origin, tree_height) {
            return false;
        }

        match self.cap {
            HugeMushroomCap::Brown => {
                self.make_brown_cap(chunk, block_registry, random, origin, tree_height);
            }
            HugeMushroomCap::Red => {
                self.make_red_cap(chunk, block_registry, random, origin, tree_height);
            }
        }
        for dy in 0..tree_height {
            let stem = self
                .stem_provider
                .get(random, origin, chunk, block_registry);
            Self::place_mushroom_block(chunk, origin.up_height(dy), stem);
        }
        true
    }

    fn tree_height(random: &mut RandomGenerator) -> i32 {
        let height = random.next_bounded_i32(3) + 4;
        if random.next_bounded_i32(12) == 0 {
            height * 2
        } else {
            height
        }
    }

    fn is_valid_position<T: GenerationCache>(
        &self,
        chunk: &T,
        block_registry: &dyn WorldPortalExt,
        origin: BlockPos,
        tree_height: i32,
    ) -> bool {
        let min_y = i32::from(chunk.bottom_y());
        let max_y = min_y + i32::from(chunk.height()) - 1;
        if origin.0.y < min_y + 1 || origin.0.y + tree_height + 1 > max_y {
            return false;
        }
        if !self
            .can_place_on
            .test(block_registry, chunk, &origin.down())
        {
            return false;
        }

        (0..=tree_height).all(|dy| {
            // Vanilla asks for the radius with a tree height of -1, for which a red mushroom
            // has no cap at all. So it only needs room for its stem.
            let radius = match self.cap {
                HugeMushroomCap::Brown if dy > 3 => self.foliage_radius,
                _ => 0,
            };
            (-radius..=radius).all(|dx| {
                (-radius..=radius).all(|dz| {
                    let state = GenerationCache::get_block_state(chunk, &origin.add(dx, dy, dz).0);
                    state.to_state().is_air()
                        || state.to_block_id().has_tag(tag::Block::MINECRAFT_LEAVES)
                })
            })
        })
    }

    fn make_brown_cap<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        origin: BlockPos,
        tree_height: i32,
    ) {
        let radius = self.foliage_radius;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let x_edge = dx.abs() == radius;
                let z_edge = dz.abs() == radius;
                if x_edge && z_edge {
                    continue;
                }
                let state = self.cap_provider.get(random, origin, chunk, block_registry);
                let state = Self::with_faces(state, |faces| {
                    faces.west = dx == -radius || z_edge && dx == 1 - radius;
                    faces.east = dx == radius || z_edge && dx == radius - 1;
                    faces.north = dz == -radius || x_edge && dz == 1 - radius;
                    faces.south = dz == radius || x_edge && dz == radius - 1;
                });
                Self::place_mushroom_block(chunk, origin.add(dx, tree_height, dz), state);
            }
        }
    }

    fn make_red_cap<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        origin: BlockPos,
        tree_height: i32,
    ) {
        let center = self.foliage_radius - 2;
        for dy in tree_height - 3..=tree_height {
            let radius = if dy < tree_height {
                self.foliage_radius
            } else {
                self.foliage_radius - 1
            };
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let x_edge = dx.abs() == radius;
                    let z_edge = dz.abs() == radius;
                    if dy < tree_height && x_edge == z_edge {
                        continue;
                    }
                    let state = self.cap_provider.get(random, origin, chunk, block_registry);
                    let state = Self::with_faces(state, |faces| {
                        faces.up = dy >= tree_height - 1;
                        faces.west = dx < -center;
                        faces.east = dx > center;
                        faces.north = dz < -center;
                        faces.south = dz > center;
                    });
                    Self::place_mushroom_block(chunk, origin.add(dx, dy, dz), state);
                }
            }
        }
    }

    /// Changes the faces of a mushroom block. Other blocks have none and stay as they are.
    fn with_faces(
        state: &'static BlockState,
        change: impl FnOnce(&mut BrownMushroomBlockLikeProperties),
    ) -> &'static BlockState {
        let block = state.id.to_block();
        if !BrownMushroomBlockLikeProperties::handles_block_id(block.id) {
            return state;
        }
        let mut faces = BrownMushroomBlockLikeProperties::from_state_id(state.id);
        change(&mut faces);
        faces.to_state_id(block).to_state()
    }

    fn place_mushroom_block<T: GenerationCache>(
        chunk: &mut T,
        pos: BlockPos,
        state: &'static BlockState,
    ) {
        let current = GenerationCache::get_block_state(chunk, &pos.0);
        if current.to_state().is_air()
            || current
                .to_block_id()
                .has_tag(tag::Block::MINECRAFT_REPLACEABLE_BY_MUSHROOMS)
        {
            chunk.set_block_state(&pos.0, state);
        }
    }
}
