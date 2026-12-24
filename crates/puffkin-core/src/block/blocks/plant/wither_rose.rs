use crate::block::{GetStateForNeighborUpdateArgs, blocks::plant::PlantBlockBase};
use puffkin_data::BlockStateId;
use puffkin_data::{
    damage::DamageType,
    effect::StatusEffect,
    entity::EntityType,
    tag::{self, Taggable},
};
use puffkin_macros::puffkin_block;
use puffkin_util::Difficulty;

use crate::block::{BlockBehaviour, CanPlaceAtArgs, OnEntityCollisionArgs};
#[puffkin_block("minecraft:wither_rose")]
pub struct WitherRoseBlock;

impl WitherRoseBlock {
    #[must_use]
    pub const fn bee_interaction_effect() -> puffkin_data::potion::Effect {
        puffkin_data::potion::Effect {
            effect_type: &StatusEffect::WITHER,
            duration: 40,
            amplifier: 0,
            ambient: false,
            show_particles: true,
            show_icon: true,
            blend: true,
        }
    }
}

impl BlockBehaviour for WitherRoseBlock {
    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if let Some(living_entity) = args.entity.get_living_entity() {
            if args.world.level_info.load().difficulty == Difficulty::Peaceful {
                return;
            }
            if !living_entity
                .entity
                .is_invulnerable_to(&DamageType::WITHER, None)
                && living_entity.entity.entity_type != &EntityType::WITHER
                && living_entity.entity.entity_type != &EntityType::WITHER_SKELETON
                && args.entity.damage(args.entity, 1.0, DamageType::WITHER)
            {
                living_entity.add_effect(Self::bee_interaction_effect());
            }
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
            args.world,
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
