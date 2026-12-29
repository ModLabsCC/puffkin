use puffkin_data::attributes::Attributes;
use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::Taggable;
use std::sync::Arc;

use puffkin_data::BlockState;
use puffkin_data::effect::StatusEffect;
use puffkin_data::potion::Effect;
use puffkin_data::sound::Sound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;

use crate::mob::skeleton::SkeletonEntityBase;
use puffkin_core::entity::{
    Entity, EntityBase,
    ai::{behavior::hunting::Hunt, pathfinder::node::PathType, target_match::TargetMatch},
    mob::{
        Mob, MobEntity,
        equipment::RegionalDifficulty,
        spawn::{EntitySpawnReason, SpawnGroupData, SpawnRuleLevel},
    },
    projectile::arrow::ArrowEntity,
};

const WITHER_SKELETON_PREY: TargetMatch = TargetMatch::AnyOf(&[
    &EntityType::PIGLIN,
    &EntityType::PIGLIN_BRUTE,
    &EntityType::IRON_GOLEM,
    &EntityType::TURTLE,
]);
const WITHER_SKELETON_HUNTS: &[Hunt] = &[Hunt::new(3, TargetMatch::PIGLIN_LIKE, true)];
const LAVA_MALUS: f32 = 8.0;
/// Vanilla sets this in `finalizeSpawn` only, so loaded and converted mobs keep their saved base.
const SPAWN_ATTACK_DAMAGE: f64 = 4.0;

pub struct WitherSkeletonEntity {
    entity: Arc<SkeletonEntityBase>,
}

impl WitherSkeletonEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        let entity = SkeletonEntityBase::with_hunts(entity, WITHER_SKELETON_HUNTS);
        entity
            .mob_entity
            .navigator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_pathfinding_malus(PathType::Lava, LAVA_MALUS);
        let skeleton = Self { entity };
        Arc::new(skeleton)
    }
}

impl Mob for WitherSkeletonEntity {
    fn prey(&self) -> Option<TargetMatch> {
        Some(WITHER_SKELETON_PREY)
    }

    fn get_ambient_sound(&self) -> Option<Sound> {
        self.get_entity().entity_type.ambient_sound
    }

    fn mob_ride_tick(&self) {
        puffkin_core::entity::mob::copy_steered_vehicle_body_yaw(self);
    }

    fn can_use_non_melee_weapon(&self, stack: &ItemStack) -> bool {
        super::can_use_non_melee_weapon(stack)
    }

    fn can_hold_item(&self, stack: &ItemStack) -> bool {
        !stack
            .item
            .has_tag(&puffkin_data::tag::Item::MINECRAFT_WITHER_SKELETON_DISLIKED_WEAPONS)
    }

    fn wants_to_pick_up(
        &self,
        stack: &ItemStack,
        _brain: Option<&puffkin_core::entity::ai::brain::BrainState>,
    ) -> bool {
        super::wants_to_pick_up(self, stack)
    }

    fn mob_play_step_sound(&self, _pos: &BlockPos, _state: &BlockState) {
        self.play_entity_sound(Sound::EntityWitherSkeletonStep, 0.15, 1.0);
    }

    fn get_mob_entity(&self) -> &MobEntity {
        &self.entity.mob_entity
    }

    fn finalize_spawn(
        &self,
        level: &dyn SpawnRuleLevel,
        _reason: EntitySpawnReason,
        group_data: Option<SpawnGroupData>,
    ) -> Option<SpawnGroupData> {
        let group_data = super::finalize_skeleton_spawn(self, level, group_data);
        self.entity
            .mob_entity
            .living_entity
            .set_attribute_base(&Attributes::ATTACK_DAMAGE, SPAWN_ATTACK_DAMAGE);
        group_data
    }

    fn populate_default_equipment_slots(
        &self,
        _random: &RandomSource,
        _difficulty: &RegionalDifficulty,
    ) {
        super::equip_spawn_weapon(self.get_mob_entity());
    }

    fn populate_default_equipment_enchantments(
        &self,
        _random: &RandomSource,
        _difficulty: &RegionalDifficulty,
    ) {
    }

    fn on_attack(&self, target: &dyn EntityBase) {
        if let Some(living) = target.get_living_entity() {
            living.add_effect_with_source(
                Effect {
                    effect_type: &StatusEffect::WITHER,
                    duration: 200,
                    amplifier: 0,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                    blend: false,
                },
                Some(self),
            );
        }
    }

    fn get_arrow(&self, arrow: ArrowEntity) -> ArrowEntity {
        // vanilla lights it for 100 seconds
        arrow.set_flame(true);
        arrow
    }
}
