use puffkin_core::block::common::scaffolding;
use puffkin_data::block_properties::ScaffoldingLikeProperties;
use puffkin_data::{Block, BlockStateId};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::{BlockAccessor, BlockFlags};

use puffkin_core::block::{
    BlockBehaviour, CanPlaceAtArgs, CanUpdateAtArgs, GetStateForNeighborUpdateArgs, OnPlaceArgs,
    OnScheduledTickArgs, PlacedArgs,
};
use puffkin_core::entity::falling::FallingEntity;

const TICK_DELAY: u8 = 1;
#[puffkin_block("minecraft:scaffolding")]
pub struct ScaffoldingBlock;

impl ScaffoldingBlock {
    #[must_use]
    pub fn is_bottom(world: &dyn BlockAccessor, pos: &BlockPos, distance: u8) -> bool {
        distance > 0 && !world.get_block(&pos.down()).works_like(&Block::SCAFFOLDING)
    }
}

impl BlockBehaviour for ScaffoldingBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        scaffolding::get_distance(args.block_accessor, args.position) < 7
    }

    // `canBeReplaced`: true while holding scaffolding, the only time this is called.
    fn can_update_at(&self, _args: CanUpdateAtArgs<'_>) -> bool {
        true
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let distance = scaffolding::get_distance(args.world, args.position);
        let mut props = ScaffoldingLikeProperties::default(args.block);
        props.distance = distance;
        props.bottom = Self::is_bottom(args.world, args.position, distance);
        props.waterlogged = args.world.is_water_source(args.position);
        props.to_state_id(args.block)
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        args.world.schedule_block_tick(
            args.block,
            *args.position,
            TICK_DELAY,
            TickPriority::Normal,
        );
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        args.level.schedule_block_tick(
            args.block,
            *args.position,
            TICK_DELAY.into(),
            TickPriority::Normal,
        );
        args.state_id
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let state_id = args.world.get_block_state_id(args.position);
        let props = ScaffoldingLikeProperties::from_state_id(state_id);
        let distance = scaffolding::get_distance(args.world.as_ref(), args.position);
        let mut new_props = props;
        new_props.distance = distance;
        new_props.bottom = Self::is_bottom(args.world.as_ref(), args.position, distance);
        let new_state_id = new_props.to_state_id(args.block);

        if distance == scaffolding::STABILITY_MAX_DISTANCE {
            if props.distance == scaffolding::STABILITY_MAX_DISTANCE {
                FallingEntity::replace_spawn(args.world, *args.position, new_state_id);
            } else {
                args.world
                    .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
            }
        } else if new_state_id != state_id {
            args.world
                .set_block_state(args.position, new_state_id, BlockFlags::NOTIFY_ALL);
        }
    }

    // `getCollisionShape` is empty for a placement context, so entities never block placing it.
    fn has_placement_collision(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::BlockState;
    use std::collections::HashMap;

    use super::*;

    struct TestWorld(HashMap<BlockPos, BlockStateId>);

    impl BlockAccessor for TestWorld {
        fn get_block(&self, position: &BlockPos) -> &'static Block {
            Block::from_state_id(self.get_block_state_id(position))
        }

        fn get_block_state(&self, position: &BlockPos) -> &'static BlockState {
            BlockState::from_id(self.get_block_state_id(position))
        }

        fn get_block_state_id(&self, position: &BlockPos) -> BlockStateId {
            self.0
                .get(position)
                .copied()
                .unwrap_or(Block::AIR.default_state.id)
        }

        fn get_block_and_state(
            &self,
            position: &BlockPos,
        ) -> (&'static Block, &'static BlockState) {
            (self.get_block(position), self.get_block_state(position))
        }
    }

    fn scaffolding(distance: u8) -> BlockStateId {
        let mut props = ScaffoldingLikeProperties::default(&Block::SCAFFOLDING);
        props.distance = distance;
        props.to_state_id(&Block::SCAFFOLDING)
    }

    #[test]
    fn distance_prefers_closer_horizontal_support_over_scaffolding_below() {
        let world = TestWorld(HashMap::from([
            (BlockPos::new(0, 0, 0), scaffolding(5)),
            (BlockPos::new(1, 1, 0), scaffolding(0)),
        ]));
        assert_eq!(
            scaffolding::get_distance(&world, &BlockPos::new(0, 1, 0)),
            1
        );
    }
}
