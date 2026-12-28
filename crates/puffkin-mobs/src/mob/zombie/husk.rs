use puffkin_data::BlockState;
use puffkin_data::effect::StatusEffect;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::potion::Effect;
use puffkin_data::sound::Sound;
use puffkin_data::world::WorldEvent;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;
use std::sync::Arc;

use crate::mob::zombie::{ZOMBIE_PREY, ZombieEntityBase};
use puffkin_core::entity::ai::target_match::TargetMatch;
use puffkin_core::entity::mob::equipment::RegionalDifficulty;
use puffkin_core::entity::{
    Entity, EntityBase,
    mob::{
        Mob, MobEntity,
        spawn::{EntitySpawnReason, SpawnGroupData, SpawnRuleLevel, finalize_spawn},
    },
    r#type::from_type,
};
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_nbt::compound::NbtCompound;
use uuid::Uuid;

pub struct HuskEntity {
    pub(super) entity: Arc<ZombieEntityBase>,
}

impl HuskEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        let entity = ZombieEntityBase::new(entity);
        let zombie = Self { entity };
        Arc::new(zombie)
    }
}

const CAMEL_HUSK_JOCKEY_CHANCE: f32 = 0.1;
const HUNGER_TICKS_PER_DIFFICULTY: i32 = 140;

impl Mob for HuskEntity {
    fn prey(&self) -> Option<TargetMatch> {
        Some(ZOMBIE_PREY)
    }

    crate::zombie_mob_hooks!(entity);

    fn has_audited_tick(&self) -> bool {
        self.entity.has_audited_tick()
    }

    fn finalize_spawn(
        &self,
        level: &dyn SpawnRuleLevel,
        reason: EntitySpawnReason,
        group_data: Option<SpawnGroupData>,
    ) -> Option<SpawnGroupData> {
        let group_data = self
            .entity
            .finalize_zombie_spawn(self, level, reason, group_data);
        let random = level.random();
        let difficulty_modifier =
            RegionalDifficulty::at(level.world(), self.get_entity().pos.load()).special_multiplier;
        if reason != EntitySpawnReason::Conversion {
            self.get_mob_entity().set_can_pick_up_loot(
                random.next_f32() < MobEntity::MAX_PICKUP_LOOT_CHANCE * difficulty_modifier,
            );
        }
        let entity = self.get_entity();
        let pos = entity.pos.load();
        let block_pos = entity.block_pos.load();
        if group_data.is_some()
            && reason == EntitySpawnReason::Natural
            && level.is_space_empty(EntityType::CAMEL_HUSK.get_spawn_aabb(
                f64::from(block_pos.0.x) + 0.5,
                f64::from(block_pos.0.y),
                f64::from(block_pos.0.z) + 0.5,
            ))
            && random.next_f32() < CAMEL_HUSK_JOCKEY_CHANCE
        {
            self.get_mob_entity().set_item_slot(
                &EquipmentSlot::MAIN_HAND,
                ItemStack::new(1, &Item::IRON_SPEAR),
            );
            let camel_husk = from_type(&EntityType::CAMEL_HUSK, pos, level.world(), Uuid::new_v4());
            finalize_spawn(&camel_husk, level, reason, None);
            let parched = from_type(&EntityType::PARCHED, pos, level.world(), Uuid::new_v4());
            parched.get_entity().set_rotation(entity.yaw.load(), 0.0);
            finalize_spawn(&parched, level, reason, None);
            if let Some(camel_mob) = camel_husk.get_mob() {
                camel_mob.get_mob_entity().add_pending_rider(parched);
            }
            self.get_mob_entity().set_pending_vehicle(camel_husk);
        }
        group_data
    }

    fn wants_to_pick_up(
        &self,
        stack: &ItemStack,
        _brain: Option<&puffkin_core::entity::ai::brain::BrainState>,
    ) -> bool {
        super::wants_to_pick_up(self, stack)
    }

    fn get_ambient_sound(&self) -> Option<Sound> {
        self.get_entity().entity_type.ambient_sound
    }

    fn mob_play_step_sound(&self, _pos: &BlockPos, _state: &BlockState) {
        self.play_entity_sound(Sound::EntityHuskStep, 0.15, 1.0);
    }

    fn do_hurt_target(&self, target: &dyn EntityBase) -> bool {
        if !self.entity.do_hurt_target(self, target) {
            return false;
        }
        let main_hand_empty = self
            .get_mob_entity()
            .living_entity
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&EquipmentSlot::MAIN_HAND)
            .is_empty();
        if main_hand_empty && let Some(living) = target.get_living_entity() {
            let world = self.get_entity().world.load_full();
            let difficulty =
                RegionalDifficulty::at(&world, self.get_entity().pos.load()).effective_difficulty;
            living.add_effect_with_source(
                Effect {
                    effect_type: &StatusEffect::HUNGER,
                    duration: HUNGER_TICKS_PER_DIFFICULTY * difficulty as i32,
                    amplifier: 0,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                    blend: false,
                },
                Some(self),
            );
        }
        true
    }

    fn post_tick(&self) {
        self.entity
            .tick_drowning(self, &EntityType::ZOMBIE, WorldEvent::SoundHuskToZombie);
        self.entity
            .tick_freezing(self, &EntityType::ZOMBIE, WorldEvent::SoundHuskToZombie);
    }

    fn populate_default_equipment_slots(
        &self,
        random: &RandomSource,
        difficulty: &RegionalDifficulty,
    ) {
        self.entity
            .populate_default_equipment_slots(random, difficulty);
    }

    fn mob_write_nbt(&self, nbt: &mut NbtCompound) {
        self.entity.write_nbt(nbt);
    }

    fn mob_read_nbt(&self, nbt: &NbtCompound) {
        self.entity.read_nbt(self, nbt);
    }
}
