use std::sync::Arc;

use puffkin_data::data_component_impl::IDSetContent;
use puffkin_data::effect::StatusEffect;
use puffkin_data::enchantment::LevelBasedValue;
use puffkin_data::loaded_tags::HolderSet;
use puffkin_data::potion::Effect;
use puffkin_util::math::vector3::Vector3;

use super::EnchantmentEntityEffectExt;
use crate::entity::Entity;
use crate::entity::player::Player;
use crate::world::World;

/// Enchantment entity effect that applies a status effect.
#[derive(Clone, Debug, PartialEq)]
pub struct ApplyMobEffect {
    pub to_apply: HolderSet,
    pub min_duration: LevelBasedValue,
    pub max_duration: LevelBasedValue,
    pub min_amplifier: LevelBasedValue,
    pub max_amplifier: LevelBasedValue,
}

impl ApplyMobEffect {
    #[must_use]
    pub const fn new(
        to_apply: HolderSet,
        min_duration: LevelBasedValue,
        max_duration: LevelBasedValue,
        min_amplifier: LevelBasedValue,
        max_amplifier: LevelBasedValue,
    ) -> Self {
        Self {
            to_apply,
            min_duration,
            max_duration,
            min_amplifier,
            max_amplifier,
        }
    }

    pub fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        _owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
    ) {
        let Some(entity) = entity else {
            return;
        };
        let target_player = world.get_player_by_id(entity.entity_id);
        let target_entity = world.get_entity_by_id(entity.entity_id);
        let living = target_entity
            .as_deref()
            .and_then(crate::entity::EntityBase::get_living_entity);
        if target_player.is_none() && living.is_none() {
            return;
        }

        let random = &entity.random;
        let Some(selected) = random
            .choose(&self.to_apply.ids())
            .and_then(|&id| StatusEffect::from_id(id))
        else {
            return;
        };
        let duration = random.next_inbetween_f32(
            self.min_duration.calculate(enchantment_level),
            self.max_duration.calculate(enchantment_level),
        );
        let ticks = (duration * 20.0).round() as i32;
        let amplifier = random.next_inbetween_f32(
            self.min_amplifier.calculate(enchantment_level),
            self.max_amplifier.calculate(enchantment_level),
        );
        let amplifier = (amplifier.round() as i32).max(0) as u8;

        let effect = Effect {
            effect_type: selected,
            duration: ticks,
            amplifier,
            ambient: false,
            show_particles: true,
            show_icon: true,
            blend: false,
        };

        if let Some(target_player) = target_player {
            target_player.add_effect(effect);
        } else if let Some(living) = living {
            living.add_effect(effect);
        }
    }
}

impl EnchantmentEntityEffectExt for ApplyMobEffect {
    fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        _position: Vector3<f64>,
    ) {
        self.apply(world, enchantment_level, owner, entity);
    }
}
