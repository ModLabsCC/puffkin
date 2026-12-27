use crate::mob::zombie::{ZOMBIE_PREY, ZombieEntityBase};
use puffkin_core::entity::ai::target_match::TargetMatch;
use puffkin_core::entity::mob::Mob;
use puffkin_core::entity::mob::equipment::RegionalDifficulty;
use puffkin_core::entity::mob::spawn::{EntitySpawnReason, SpawnGroupData, SpawnRuleLevel};
use puffkin_core::entity::mob::species_data::SpeciesData;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::BlockState;
use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::Sound;
use puffkin_data::world::WorldEvent;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;
use std::sync::Arc;

pub struct ZombieEntity {
    pub(super) entity: Arc<ZombieEntityBase>,
}

impl ZombieEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        let entity = ZombieEntityBase::new(entity);
        let zombie = Self { entity };
        Arc::new(zombie)
    }
}

impl Mob for ZombieEntity {
    fn species_data(&self) -> Option<SpeciesData> {
        Some(SpeciesData::Zombie {
            baby: self.is_baby(),
            can_break_doors: self.can_break_doors(),
        })
    }

    fn set_species_data(&self, data: &SpeciesData) -> bool {
        let SpeciesData::Zombie {
            baby,
            can_break_doors,
        } = *data
        else {
            return false;
        };
        self.set_baby(baby);
        self.set_can_break_doors(can_break_doors);
        true
    }

    fn prey(&self) -> Option<TargetMatch> {
        Some(ZOMBIE_PREY)
    }

    crate::zombie_mob_hooks!(entity);

    fn has_audited_tick(&self) -> bool {
        self.entity.has_audited_tick()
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
        self.play_entity_sound(Sound::EntityZombieStep, 0.15, 1.0);
    }

    fn finalize_spawn(
        &self,
        level: &dyn SpawnRuleLevel,
        reason: EntitySpawnReason,
        group_data: Option<SpawnGroupData>,
    ) -> Option<SpawnGroupData> {
        self.entity
            .finalize_zombie_spawn(self, level, reason, group_data)
    }

    fn do_hurt_target(&self, target: &dyn EntityBase) -> bool {
        self.entity.do_hurt_target(self, target)
    }

    fn post_tick(&self) {
        self.entity
            .tick_drowning(self, &EntityType::DROWNED, WorldEvent::SoundZombieToDrowned);
        self.entity.tick_freezing(
            self,
            &EntityType::FROSTBITE,
            WorldEvent::SoundZombieToFrostbite,
        );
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

impl ZombieEntity {
    #[must_use]
    pub fn can_break_doors(&self) -> bool {
        self.entity.can_break_doors()
    }

    pub fn set_can_break_doors(&self, can_break: bool) {
        self.entity.set_can_break_doors(can_break, self);
    }

    #[must_use]
    pub fn is_baby(&self) -> bool {
        self.entity.is_baby()
    }

    pub fn set_baby(&self, baby: bool) {
        self.entity.set_baby(baby);
    }
}
