use puffkin_data::BlockState;
use puffkin_data::effect::StatusEffect;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::Sound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;
use std::sync::Arc;

use crate::mob::skeleton::{SKELETON_PREY, SkeletonEntityBase};
use puffkin_core::entity::ai::target_match::TargetMatch;
use puffkin_core::entity::{
    Entity, EntityBase,
    mob::{
        Mob, MobEntity,
        equipment::RegionalDifficulty,
        spawn::{EntitySpawnReason, SpawnGroupData, SpawnRuleLevel},
    },
    projectile::arrow::ArrowEntity,
};

pub struct ParchedSkeletonEntity {
    entity: Arc<SkeletonEntityBase>,
}

impl ParchedSkeletonEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        let entity = SkeletonEntityBase::with_increased_attack_interval(entity);
        let parched = Self { entity };
        Arc::new(parched)
    }
}

impl Mob for ParchedSkeletonEntity {
    fn prey(&self) -> Option<TargetMatch> {
        Some(SKELETON_PREY)
    }

    fn has_audited_tick(&self) -> bool {
        true
    }

    fn get_ambient_sound(&self) -> Option<Sound> {
        self.get_entity().entity_type.ambient_sound
    }

    fn mob_ride_tick(&self) {
        puffkin_core::entity::mob::copy_steered_vehicle_body_yaw(self);
    }

    fn finalize_spawn(
        &self,
        level: &dyn SpawnRuleLevel,
        _reason: EntitySpawnReason,
        group_data: Option<SpawnGroupData>,
    ) -> Option<SpawnGroupData> {
        super::finalize_skeleton_spawn(self, level, group_data)
    }

    fn can_use_non_melee_weapon(&self, stack: &ItemStack) -> bool {
        super::can_use_non_melee_weapon(stack)
    }

    fn get_preferred_weapon_type(&self) -> Option<&'static puffkin_data::tag::Tag> {
        Some(&puffkin_data::tag::Item::MINECRAFT_SKELETON_PREFERRED_WEAPONS)
    }

    fn wants_to_pick_up(
        &self,
        stack: &ItemStack,
        _brain: Option<&puffkin_core::entity::ai::brain::BrainState>,
    ) -> bool {
        super::wants_to_pick_up(self, stack)
    }

    fn mob_play_step_sound(&self, _pos: &BlockPos, _state: &BlockState) {
        self.play_entity_sound(Sound::EntityParchedStep, 0.15, 1.0);
    }

    fn get_arrow(&self, arrow: ArrowEntity) -> ArrowEntity {
        // Vanilla `Parched.getArrow`; parched itself is immune, see `can_be_affected`.
        super::arrow_with_effect(arrow, &StatusEffect::WEAKNESS, 600)
    }

    fn get_mob_entity(&self) -> &MobEntity {
        &self.entity.mob_entity
    }

    fn populate_default_equipment_slots(
        &self,
        random: &RandomSource,
        difficulty: &RegionalDifficulty,
    ) {
        self.entity
            .populate_default_equipment_slots(random, difficulty);
    }
}
