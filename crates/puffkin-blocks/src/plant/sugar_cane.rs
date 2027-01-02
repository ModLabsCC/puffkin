use puffkin_data::BlockStateId;
use puffkin_data::block_properties::HorizontalFacing;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, block_properties::CactusLikeProperties, tag};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::{BlockAccessor, BlockFlags};

use crate::plant::growth::may_grow;
use puffkin_core::block::{
    BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, OnScheduledTickArgs,
    RandomTickArgs,
};

#[puffkin_block("minecraft:sugar_cane")]
pub struct SugarCaneBlock;

impl BlockBehaviour for SugarCaneBlock {
    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        if !can_place_at(args.world.as_ref(), args.position) {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        if args.world.get_block_state(&args.position.up()).is_air()
            && !(args
                .world
                .get_block(&args.position.down())
                .works_like(&Block::SUGAR_CANE)
                && args
                    .world
                    .get_block(&args.position.down().down())
                    .works_like(&Block::SUGAR_CANE))
        {
            let state_id = args.world.get_block_state(args.position).id;
            let age = CactusLikeProperties::from_state_id(state_id).age;
            if age == 15 {
                let above = args.position.up();
                let new_state_id = args.block.default_state.id;
                let Some(new_state_id) = may_grow(args.world, args.position, &above, new_state_id)
                else {
                    return;
                };
                args.world
                    .set_block_state(&above, new_state_id, BlockFlags::NOTIFY_ALL);
                let props = CactusLikeProperties { age: 0 };
                args.world.set_block_state(
                    args.position,
                    props.to_state_id(args.block),
                    BlockFlags::NOTIFY_ALL,
                );
            } else {
                let props = CactusLikeProperties { age: age + 1 };
                args.world.set_block_state(
                    args.position,
                    props.to_state_id(args.block),
                    BlockFlags::NOTIFY_ALL,
                );
            }
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if !can_place_at(args.level, args.position) {
            args.level
                .schedule_block_tick(args.block, *args.position, 1, TickPriority::Normal);
        }
        args.state_id
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        can_place_at(args.block_accessor, args.position)
    }
}

fn can_place_at(block_accessor: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
    let block_below = block_accessor.get_block(&block_pos.down());

    if block_below.works_like(&Block::SUGAR_CANE) {
        return true;
    }

    if block_below.has_tag(&tag::Block::MINECRAFT_SUPPORTS_SUGAR_CANE) {
        let below = block_pos.down();
        for direction in HorizontalFacing::all() {
            let neighbor_pos = below.offset(direction.to_offset());
            let (block, state) = block_accessor.get_block_and_state(&neighbor_pos);
            let fluid = puffkin_data::fluid::Fluid::of_block_state(state.id);
            if fluid.has_tag(&tag::Fluid::MINECRAFT_SUPPORTS_SUGAR_CANE_ADJACENTLY)
                || block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_SUGAR_CANE_ADJACENTLY)
            {
                return true;
            }
        }
    }

    false
}
