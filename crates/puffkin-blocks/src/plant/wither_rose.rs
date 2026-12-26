use crate::plant::PlantBlockBase;
use puffkin_core::block::GetStateForNeighborUpdateArgs;
use puffkin_core::block::common::wither_rose;
use puffkin_data::BlockStateId;
use puffkin_data::{
    damage::DamageType,
    tag::{self, Taggable},
};
use puffkin_macros::puffkin_block;
use puffkin_util::Difficulty;

use puffkin_core::block::{BlockBehaviour, CanPlaceAtArgs, OnEntityCollisionArgs};
#[puffkin_block("minecraft:wither_rose")]
pub struct WitherRoseBlock;

impl BlockBehaviour for WitherRoseBlock {
    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if args.world.level_info.load().difficulty != Difficulty::Peaceful
            && let Some(living_entity) = args.entity.get_living_entity()
            && !args
                .entity
                .is_invulnerable_to(&DamageType::WITHER, None, None)
        {
            living_entity.add_effect(wither_rose::bee_interaction_effect());
        }
    }
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        <Self as PlantBlockBase>::can_place_at(self, args.block_accessor, args.position)
    }
    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        <Self as PlantBlockBase>::get_state_for_neighbor_update(
            self,
            args.level,
            args.position,
            args.state_id,
        )
    }
}

impl PlantBlockBase for WitherRoseBlock {
    fn can_plant_on_top(
        &self,
        block_accessor: &dyn puffkin_world::world::BlockAccessor,
        pos: &puffkin_util::math::position::BlockPos,
    ) -> bool {
        let support_block = block_accessor.get_block(pos);
        support_block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_WITHER_ROSE)
    }
}
