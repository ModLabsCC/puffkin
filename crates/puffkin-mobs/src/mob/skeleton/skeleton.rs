use puffkin_data::BlockState;
use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::Sound;
use puffkin_data::tracked_data;
use puffkin_data::world::WorldEvent;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;
use std::sync::Arc;

use crate::mob::skeleton::{SKELETON_PREY, SkeletonEntityBase};
use puffkin_core::entity::ai::target_match::TargetMatch;
use puffkin_core::entity::{
    Entity, EntityBase,
    mob::{
        Mob, MobEntity,
        conversion::ConversionTracker,
        equipment::RegionalDifficulty,
        spawn::{EntitySpawnReason, SpawnGroupData, SpawnRuleLevel},
    },
};

/// Ticks in powder snow before the conversion starts.
const FREEZE_AFFLICTION_TICKS: i32 = 140;
/// Ticks of shaking before the skeleton becomes a stray.
const STRAY_CONVERSION_TICKS: i32 = 300;

pub struct SkeletonEntity {
    entity: Arc<SkeletonEntityBase>,
    freezing: ConversionTracker,
}

impl SkeletonEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        let entity = SkeletonEntityBase::new(entity);
        let skeleton = Self {
            entity,
            freezing: ConversionTracker::new(
                tracked_data::skeleton::DATA_STRAY_CONVERSION_ID,
                "FreezingTime",
                FREEZE_AFFLICTION_TICKS,
                "StrayConversionTime",
                STRAY_CONVERSION_TICKS,
            ),
        };
        Arc::new(skeleton)
    }
}

impl Mob for SkeletonEntity {
    fn prey(&self) -> Option<TargetMatch> {
        Some(SKELETON_PREY)
    }

    fn has_audited_tick(&self) -> bool {
        !self.freezing.is_converting()
    }

    /// Vanilla `Skeleton.tick` ticks the freezing tracker before the living entity tick.
    fn mob_tick(&self, _caller: &dyn EntityBase) {
        self.freezing.tick_conversion(
            self,
            self.get_entity().is_in_powder_snow(),
            &EntityType::STRAY,
            WorldEvent::SoundSkeletonToStray,
            |_| {},
        );
    }

    fn mob_can_freeze(&self) -> bool {
        false
    }

    fn mob_write_nbt(&self, nbt: &mut NbtCompound) {
        self.freezing
            .write_nbt(nbt, self.get_entity().is_in_powder_snow());
    }

    fn mob_read_nbt(&self, nbt: &NbtCompound) {
        self.freezing.read_nbt(self.get_entity(), nbt);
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
        self.play_entity_sound(Sound::EntitySkeletonStep, 0.15, 1.0);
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
