use puffkin_data::{
    Block, BlockDirection, BlockStateId,
    block_properties::{BambooLeaves, BambooLikeProperties},
    tag::Taggable,
};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::{BlockAccessor, BlockFlags};

use crate::plant::{PlantBlockBase, growth::may_grow};
use puffkin_core::block::{BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs};

#[puffkin_block("minecraft:bamboo_sapling")]
pub struct BambooSaplingBlock;

impl BlockBehaviour for BambooSaplingBlock {
    fn is_valid_bonemeal_target(&self, args: puffkin_core::block::BonemealArgs<'_>) -> bool {
        let above = args.position.up();
        args.world.is_in_height_limit(above.0.y)
            && args.world.is_loaded(&above)
            && args.world.get_block_state(&above).is_air()
    }

    fn perform_bonemeal(&self, args: puffkin_core::block::BonemealArgs<'_>) {
        let above = args.position.up();
        args.world
            .set_block_state(&above, grown_bamboo(), BlockFlags::NOTIFY_ALL);
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        <Self as PlantBlockBase>::can_place_at(self, args.block_accessor, args.position)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if !<Self as PlantBlockBase>::can_place_at(self, args.level, args.position) {
            return Block::AIR.default_state.id;
        }
        if args.direction == BlockDirection::Up
            && args
                .level
                .get_block(args.neighbor_position)
                .works_like(&Block::BAMBOO)
        {
            return Block::BAMBOO.default_state.id;
        }
        args.state_id
    }

    fn random_tick(&self, args: puffkin_core::block::RandomTickArgs<'_>) {
        let above = args.position.up();
        let state_above = args.world.get_block_state(&above);
        if args.world.random().next_bounded_i32(3) == 0
            && state_above.is_air()
            && args.world.get_raw_brightness(&above, 0) >= 9
            && let Some(bamboo) = may_grow(args.world, args.position, &above, grown_bamboo())
        {
            args.world
                .set_block_state(&above, bamboo, BlockFlags::NOTIFY_ALL);
        }
    }
}

/// The bamboo that a sapling puts on top of itself.
fn grown_bamboo() -> BlockStateId {
    let mut props = BambooLikeProperties::from_state_id(Block::BAMBOO.default_state.id);
    props.leaves = BambooLeaves::Small;
    props.to_state_id(&Block::BAMBOO)
}

impl PlantBlockBase for BambooSaplingBlock {
    fn can_place_at(&self, block_accessor: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
        <Self as PlantBlockBase>::can_plant_on_top(self, block_accessor, &block_pos.down())
    }

    fn can_plant_on_top(&self, block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
        let block = block_accessor.get_block(pos);
        block.has_tag(&puffkin_data::tag::Block::MINECRAFT_SUPPORTS_BAMBOO)
    }
}
