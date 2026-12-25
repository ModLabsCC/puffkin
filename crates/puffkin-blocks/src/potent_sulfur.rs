use puffkin_core::block::common::potent_sulfur;
use std::sync::atomic::Ordering;

use puffkin_data::{
    Block, BlockDirection, BlockStateId,
    block_properties::{PotentSulfurLikeProperties, PotentSulfurState},
    tag::{self, Taggable},
};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;

use puffkin_core::{
    block::{
        BlockBehaviour, GetStateForNeighborUpdateArgs, OnPlaceArgs, OnSyncedBlockEventArgs,
        PlacedArgs, entities::potent_sulfur::PotentSulfurBlockEntity,
    },
    world::World,
};

#[puffkin_block("minecraft:potent_sulfur")]
pub struct PotentSulfurBlock;

impl PotentSulfurBlock {
    #[must_use]
    pub fn valid_block_state(
        world: &World,
        pos: &BlockPos,
        state_id: BlockStateId,
    ) -> BlockStateId {
        let mut props = PotentSulfurLikeProperties::from_state_id(state_id);
        if !potent_sulfur::is_water_source_block(world, &pos.up()) {
            props.potent_sulfur_state = PotentSulfurState::Dry;
            return props.to_state_id(&Block::POTENT_SULFUR);
        }

        let below_pos = pos.down();
        let below_block = world.get_block(&below_pos);
        let (_, below_fluid_state) = world.get_fluid_and_fluid_state(&below_pos);
        let is_source_if_fluid = below_fluid_state.is_empty || below_fluid_state.is_source;

        if below_block.has_tag(&tag::Block::MINECRAFT_CAUSES_CONTINUOUS_GEYSER_ERUPTIONS)
            && is_source_if_fluid
        {
            props.potent_sulfur_state = PotentSulfurState::Continuous;
        } else if below_block.has_tag(&tag::Block::MINECRAFT_CAUSES_PERIODIC_GEYSER_ERUPTIONS)
            && is_source_if_fluid
        {
            let current_state = props.potent_sulfur_state;
            let is_geyser = matches!(
                current_state,
                PotentSulfurState::Erupting | PotentSulfurState::Dormant
            );
            if !is_geyser
                && let Some(entity) = world.get_block_entity(pos)
                && let Some(sulfur) = entity.as_any().downcast_ref::<PotentSulfurBlockEntity>()
            {
                sulfur.waiting_countdown.store(-1, Ordering::Relaxed);
            }
            props.potent_sulfur_state = if current_state == PotentSulfurState::Erupting {
                PotentSulfurState::Erupting
            } else {
                PotentSulfurState::Dormant
            };
        } else {
            props.potent_sulfur_state = PotentSulfurState::Wet;
        }

        props.to_state_id(&Block::POTENT_SULFUR)
    }
}

impl BlockBehaviour for PotentSulfurBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        Self::valid_block_state(args.world, args.position, args.block.default_state.id)
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        let props = PotentSulfurLikeProperties::from_state_id(args.state_id);
        potent_sulfur::notify_eruption_started(
            args.world,
            args.position,
            props.potent_sulfur_state,
        );
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if matches!(args.direction, BlockDirection::Up | BlockDirection::Down) {
            let new_state_id = Self::valid_block_state(args.world, args.position, args.state_id);
            if new_state_id != args.state_id {
                let new_props = PotentSulfurLikeProperties::from_state_id(new_state_id);
                potent_sulfur::notify_eruption_started(
                    args.world,
                    args.position,
                    new_props.potent_sulfur_state,
                );
            }
            new_state_id
        } else {
            args.state_id
        }
    }

    fn on_synced_block_event(&self, _args: OnSyncedBlockEventArgs<'_>) -> bool {
        true
    }
}
