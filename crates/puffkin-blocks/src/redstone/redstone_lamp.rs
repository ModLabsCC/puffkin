use puffkin_core::block::{OnNeighborUpdateArgs, OnPlaceArgs, OnScheduledTickArgs};
use puffkin_data::BlockStateId;
use puffkin_macros::puffkin_block;
use puffkin_world::{
    tick::{TickPriority, TickSpeed},
    world::BlockFlags,
};

use puffkin_core::block::BlockBehaviour;

use puffkin_core::block::common::redstone::block_receives_redstone_power;

type RedstoneLampProperties = puffkin_data::block_properties::RedstoneOreLikeProperties;

#[puffkin_block("minecraft:redstone_lamp")]
pub struct RedstoneLamp;

impl BlockBehaviour for RedstoneLamp {
    fn tick_speed(&self) -> TickSpeed {
        TickSpeed::Redstone
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = RedstoneLampProperties::default(args.block);
        props.lit = block_receives_redstone_power(args.world, args.position);
        props.to_state_id(args.block)
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        {
            let state = args.world.get_block_state(args.position);
            let mut props = RedstoneLampProperties::from_state_id(state.id);
            let is_lit = props.lit;
            let is_receiving_power = block_receives_redstone_power(args.world, args.position);

            if is_lit != is_receiving_power {
                if is_lit {
                    args.world.schedule_block_tick(
                        args.block,
                        *args.position,
                        4,
                        TickPriority::Normal,
                    );
                } else {
                    props.lit = !props.lit;
                    args.world.set_block_state(
                        args.position,
                        props.to_state_id(args.block),
                        BlockFlags::NOTIFY_LISTENERS,
                    );
                }
            }
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let state = args.world.get_block_state(args.position);
        let props = RedstoneLampProperties::from_state_id(state.id);
        let is_lit = props.lit;
        let is_receiving_power = block_receives_redstone_power(args.world, args.position);

        if is_lit && !is_receiving_power {
            let block = args.world.get_block(args.position);
            let mut props = RedstoneLampProperties::from_state_id(state.id);
            props.lit = !props.lit;
            args.world.set_block_state(
                args.position,
                props.to_state_id(block),
                BlockFlags::NOTIFY_LISTENERS,
            );
        }
    }
}
