use std::sync::Arc;

use puffkin_core::block::{
    EmitsRedstonePowerArgs, GetRedstonePowerArgs, GetStateForNeighborUpdateArgs, OnPlaceArgs,
    OnScheduledTickArgs, OnStateReplacedArgs, PlacedArgs,
};
use puffkin_core::entity::EntityBase;
use puffkin_data::{Block, BlockStateId, FacingExt, block_properties::ObserverLikeProperties};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_world::{
    tick::{TickPriority, TickSpeed},
    world::BlockFlags,
};

use puffkin_core::{block::BlockBehaviour, world::World};

#[puffkin_block("minecraft:observer")]
pub struct ObserverBlock;

impl BlockBehaviour for ObserverBlock {
    fn tick_speed(&self) -> TickSpeed {
        TickSpeed::Redstone
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = ObserverLikeProperties::default(args.block);
        // Vanilla `getNearestLookingDirection`: the face looks where the player looks.
        props.facing = args.player.get_entity().get_entity_facing_order()[0];
        props.to_state_id(args.block)
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let state = args.world.get_block_state(args.position);
        let mut props = ObserverLikeProperties::from_state_id(state.id);

        if props.powered {
            props.powered = false;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_LISTENERS,
            );
        } else {
            props.powered = true;
            args.world.set_block_state(
                args.position,
                props.to_state_id(args.block),
                BlockFlags::NOTIFY_LISTENERS,
            );
            args.world
                .schedule_block_tick(args.block, *args.position, 2, TickPriority::Normal);
        }
        Self::update_neighbors(args.world, args.block, args.position, props);
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let props = ObserverLikeProperties::from_state_id(args.state_id);

        if props.facing.to_block_direction() == args.direction
            && !props.powered
            && !args
                .level
                .is_block_tick_scheduled(args.position, args.block)
        {
            match args.world {
                Some(world) => {
                    Self::schedule_tick(world, args.block, args.position, args.neighbor_position);
                }
                None => args.level.schedule_block_tick(
                    args.block,
                    *args.position,
                    2,
                    TickPriority::Normal,
                ),
            }
        }

        args.state_id
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let props = ObserverLikeProperties::from_state_id(args.state.id);
        if props.facing.to_block_direction() == args.direction && props.powered {
            15
        } else {
            0
        }
    }

    fn get_strong_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        self.get_weak_redstone_power(args)
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        if args.old_state_id != args.state_id {
            let mut props = ObserverLikeProperties::from_state_id(args.state_id);
            if props.powered
                && !args
                    .world
                    .is_block_tick_scheduled(args.position, args.block)
            {
                props.powered = false;
                args.world.set_block_state(
                    args.position,
                    props.to_state_id(args.block),
                    // Vanilla flags 18: no shape updates, so watching observers stay quiet.
                    BlockFlags::NOTIFY_LISTENERS | BlockFlags::UPDATE_KNOWN_SHAPE,
                );
                Self::update_neighbors(args.world, args.block, args.position, props);
            }
        }
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        let props = ObserverLikeProperties::from_state_id(args.old_state_id);
        if props.powered
            && args
                .world
                .is_block_tick_scheduled(args.position, &Block::OBSERVER)
        {
            Self::update_neighbors(args.world, args.block, args.position, props);
        }
    }
}

impl ObserverBlock {
    fn update_neighbors(
        world: &Arc<World>,
        block: &Block,
        block_pos: &BlockPos,
        props: ObserverLikeProperties,
    ) {
        let facing = props.facing.to_block_direction();
        let opposite_facing_pos = block_pos.offset(facing.opposite().to_offset());

        // Vanilla `updateNeighborsInFront`: the observer is the source of both updates.
        world.update_neighbor(&opposite_facing_pos, block);
        world.update_neighbors_at(&opposite_facing_pos, block, Some(facing));
    }

    /// Vanilla `startSignal`. A change in another chunk dirties only that chunk, so the tick
    /// dirties this one too and survives a save or unload.
    fn schedule_tick(world: &World, block: &Block, block_pos: &BlockPos, observed: &BlockPos) {
        if observed.chunk_position() == block_pos.chunk_position() {
            world.schedule_block_tick(block, *block_pos, 2, TickPriority::Normal);
        } else {
            world.level.schedule_persistent_block_tick(
                Block::from_id(block.id),
                *block_pos,
                2,
                TickPriority::Normal,
            );
        }
    }
}
