use puffkin_core::entity::mob::spawn::SpawnRuleLevel;
use std::sync::Arc;

use puffkin_core::entity::bucketable::Bucketable;
use puffkin_core::entity::passive::{
    abstract_fish::{AbstractFish, FishData},
    abstract_schooling_fish::{AbstractSchoolingFish, SchoolingFishData},
};
use puffkin_data::{item::Item, sound::Sound};
use puffkin_nbt::compound::NbtCompound;

use crate::ai::goal::follow_flock_leader::FollowFlockLeaderGoal;
use puffkin_core::entity::{
    Entity,
    mob::{Mob, MobEntity},
};

pub struct CodEntity {
    pub mob_entity: MobEntity,
    fish_data: FishData,
    schooling_data: SchoolingFishData,
}

impl CodEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        let mut mob_entity = MobEntity::new(entity);
        puffkin_core::entity::passive::abstract_fish::initialize_fish_movement(&mut mob_entity);
        let mob_arc = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| Self {
            mob_entity,
            fish_data: FishData::default(),
            schooling_data: SchoolingFishData::new(weak.clone()),
        });
        puffkin_core::entity::passive::abstract_fish::register_fish_goals(&mob_arc.mob_entity);
        let follow_leader = FollowFlockLeaderGoal::new(mob_arc.as_ref());
        mob_arc
            .mob_entity
            .goals_selector
            .add_goal(5, Box::new(follow_leader));

        mob_arc
    }
}

impl Mob for CodEntity {
    puffkin_core::fish_mob_hooks!();
    puffkin_core::schooling_fish_mob_hooks!();

    fn finalize_spawn(
        &self,
        level: &dyn SpawnRuleLevel,
        _reason: puffkin_core::entity::mob::spawn::EntitySpawnReason,
        group_data: Option<puffkin_core::entity::mob::spawn::SpawnGroupData>,
    ) -> Option<puffkin_core::entity::mob::spawn::SpawnGroupData> {
        self.finalize_school_spawn(level, group_data)
    }

    fn mob_write_nbt(&self, nbt: &mut NbtCompound) {
        self.fish_write_nbt(nbt);
    }

    fn mob_read_nbt(&self, nbt: &NbtCompound) {
        self.fish_read_nbt(nbt);
    }

    fn mob_init_data_tracker(&self) {
        self.set_from_bucket(self.is_from_bucket());
    }
}

puffkin_core::impl_abstract_fish!(
    CodEntity,
    bucket: &Item::COD_BUCKET,
    flop: Sound::EntityCodFlop,
    ambient: Some(Sound::EntityCodAmbient)
);
puffkin_core::impl_schooling_fish!(CodEntity);
