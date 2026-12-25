use crate::falling::FallingBlock;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{
    AttackArgs, BlockBehaviour, GetStateForNeighborUpdateArgs, NormalUseArgs, OnScheduledTickArgs,
    PathComputationType, PlacedArgs,
};
use puffkin_core::world::World;
use puffkin_data::world::WorldEvent;
use puffkin_data::{BlockState, BlockStateId};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use std::sync::Arc;

#[puffkin_block("minecraft:dragon_egg")]
pub struct DragonEggBlock;

impl DragonEggBlock {
    // DragonEggBlock.getDelayAfterPlace
    const DELAY_AFTER_PLACE: u8 = 5;
    const TELEPORT_RADIUS_XZ: i32 = 16;
    const TELEPORT_RADIUS_Y: i32 = 8;

    fn teleport(world: &Arc<World>, pos: &BlockPos) {
        let random = world.random();
        for _ in 0..1000 {
            let test_pos = pos.add(
                random.next_bounded_i32(Self::TELEPORT_RADIUS_XZ)
                    - random.next_bounded_i32(Self::TELEPORT_RADIUS_XZ),
                random.next_bounded_i32(Self::TELEPORT_RADIUS_Y)
                    - random.next_bounded_i32(Self::TELEPORT_RADIUS_Y),
                random.next_bounded_i32(Self::TELEPORT_RADIUS_XZ)
                    - random.next_bounded_i32(Self::TELEPORT_RADIUS_XZ),
            );

            if world.get_block_state(&test_pos).is_air()
                && !world.get_block_state(&test_pos.down()).is_air()
                && world
                    .worldborder
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains(f64::from(test_pos.0.x), f64::from(test_pos.0.z))
                && world.is_in_build_limit(test_pos)
            {
                let packed_diff = pos.pack_difference_in_position(
                    &test_pos,
                    Self::TELEPORT_RADIUS_XZ,
                    Self::TELEPORT_RADIUS_Y,
                    Self::TELEPORT_RADIUS_XZ,
                );
                world.sync_world_event(WorldEvent::ParticlesDragonEggTeleport, *pos, packed_diff);
                let current_state = world.get_block_state(pos);
                world.set_block_state(
                    &test_pos,
                    current_state.id,
                    puffkin_world::world::BlockFlags::NOTIFY_ALL,
                );
                world.set_block_state(
                    pos,
                    puffkin_data::Block::AIR.default_state.id,
                    puffkin_world::world::BlockFlags::NOTIFY_ALL,
                );
                return;
            }
        }
    }
}

impl BlockBehaviour for DragonEggBlock {
    fn placed(&self, args: PlacedArgs<'_>) {
        FallingBlock::placed_with_delay(&args, Self::DELAY_AFTER_PLACE);
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        FallingBlock::get_state_for_neighbor_update_with_delay(&args, Self::DELAY_AFTER_PLACE)
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        Self::teleport(args.world, args.position);
        BlockActionResult::Success
    }

    fn attack(&self, args: AttackArgs<'_>) {
        Self::teleport(args.world, args.position);
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        FallingBlock::on_scheduled_tick(&FallingBlock, args);
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}
