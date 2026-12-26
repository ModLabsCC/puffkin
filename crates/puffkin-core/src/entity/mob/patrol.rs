use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam::atomic::AtomicCell;
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkHeightmapType;

use crate::entity::ai::brain::memory::codec::{block_pos_from_tag, block_pos_to_tag};
use crate::entity::ai::goal::{Controls, Goal};
use crate::entity::mob::Mob;
use crate::entity::mob::raider::{Raider, create_ominous_banner};
use crate::entity::mob::spawn::{EntitySpawnReason, SpawnRuleLevel};
use crate::entity::{EntityBase, y_rot};
use crate::world::World;

pub struct PatrolData {
    pub patrol_target: AtomicCell<Option<BlockPos>>,
    pub patrol_leader: AtomicBool,
    pub patrolling: AtomicBool,
}

impl Default for PatrolData {
    fn default() -> Self {
        Self {
            patrol_target: AtomicCell::new(None),
            patrol_leader: AtomicBool::new(false),
            patrolling: AtomicBool::new(false),
        }
    }
}

pub trait PatrollingMonster: Mob {
    fn get_patrol_data(&self) -> &PatrolData;

    fn can_be_leader(&self) -> bool {
        true
    }

    fn is_patrol_leader(&self) -> bool {
        self.get_patrol_data().patrol_leader.load(Ordering::Relaxed)
    }

    fn set_patrol_leader(&self, is_leader: bool) {
        self.get_patrol_data()
            .patrol_leader
            .store(is_leader, Ordering::Relaxed);
        self.set_patrolling(true);
    }

    fn is_patrolling(&self) -> bool {
        self.get_patrol_data().patrolling.load(Ordering::Relaxed)
    }

    fn set_patrolling(&self, patrolling: bool) {
        self.get_patrol_data()
            .patrolling
            .store(patrolling, Ordering::Relaxed);
    }

    fn get_patrol_target(&self) -> Option<BlockPos> {
        self.get_patrol_data().patrol_target.load()
    }

    fn set_patrol_target(&self, target: BlockPos) {
        self.get_patrol_data().patrol_target.store(Some(target));
        self.set_patrolling(true);
    }

    fn has_patrol_target(&self) -> bool {
        self.get_patrol_data().patrol_target.load().is_some()
    }

    fn can_join_patrol(&self) -> bool {
        !self.as_raider().is_some_and(Raider::has_active_raid)
    }

    fn find_patrol_target(&self) {
        let block_pos = self.get_mob_entity().living_entity.entity.block_pos.load();
        let random = self.get_random();
        let dx = -500 + random.next_bounded_i32(1000);
        let dz = -500 + random.next_bounded_i32(1000);
        let target = BlockPos(Vector3::new(
            block_pos.0.x + dx,
            block_pos.0.y,
            block_pos.0.z + dz,
        ));
        self.set_patrol_target(target);
    }

    fn finalize_patrol_spawn(&self, level: &dyn SpawnRuleLevel, reason: EntitySpawnReason) {
        if !matches!(
            reason,
            EntitySpawnReason::Patrol | EntitySpawnReason::Event | EntitySpawnReason::Structure
        ) && level.random().next_f32() < 0.06
            && self.can_be_leader()
        {
            self.get_patrol_data()
                .patrol_leader
                .store(true, Ordering::Relaxed);
        }

        if self.is_patrol_leader() {
            self.get_mob_entity()
                .set_item_slot_and_drop_when_killed(&EquipmentSlot::HEAD, create_ominous_banner());
        }

        if reason == EntitySpawnReason::Patrol {
            self.set_patrolling(true);
        }
    }

    fn write_patrol_nbt(&self, nbt: &mut NbtCompound) {
        let data = self.get_patrol_data();
        if let Some(target) = data.patrol_target.load() {
            nbt.put("patrol_target", block_pos_to_tag(target));
        }
        nbt.put_bool("PatrolLeader", data.patrol_leader.load(Ordering::Relaxed));
        nbt.put_bool("Patrolling", data.patrolling.load(Ordering::Relaxed));
    }

    fn read_patrol_nbt(&self, nbt: &NbtCompound) {
        let data = self.get_patrol_data();
        let target = nbt
            .get("patrol_target")
            .and_then(block_pos_from_tag)
            .or_else(|| {
                Some(BlockPos(Vector3::new(
                    nbt.get_int("PatrolTargetX")?,
                    nbt.get_int("PatrolTargetY")?,
                    nbt.get_int("PatrolTargetZ")?,
                )))
            });
        data.patrol_target.store(target);
        if let Some(leader) = nbt.get_bool("PatrolLeader") {
            data.patrol_leader.store(leader, Ordering::Relaxed);
        }
        if let Some(patrolling) = nbt.get_bool("Patrolling") {
            data.patrolling.store(patrolling, Ordering::Relaxed);
        }
    }
}

const NAVIGATION_FAILED_COOLDOWN: i64 = 200;
const PATROL_TARGET_REACHED_DISTANCE: f64 = 10.0;

pub struct LongDistancePatrolGoal {
    speed_modifier: f64,
    leader_speed_modifier: f64,
    cooldown_until: i64,
}

impl LongDistancePatrolGoal {
    #[must_use]
    pub const fn new(speed_modifier: f64, leader_speed_modifier: f64) -> Self {
        Self {
            speed_modifier,
            leader_speed_modifier,
            cooldown_until: -1,
        }
    }

    fn move_randomly(&self, mob: &dyn Mob) {
        let entity = mob.get_entity();
        let block_pos = entity.block_pos.load();
        let random = mob.get_random();
        let x = block_pos.0.x - 8 + random.next_bounded_i32(16);
        let z = block_pos.0.z - 8 + random.next_bounded_i32(16);
        let target = surface_pos(&entity.world.load(), BlockPos::new(x, block_pos.0.y, z));
        move_to(mob, target.0.to_f64(), self.speed_modifier);
    }
}

/// Vanilla `LevelReader.getHeightmapPos` on `MOTION_BLOCKING_NO_LEAVES`.
fn surface_pos(world: &World, pos: BlockPos) -> BlockPos {
    let height =
        world.get_heightmap_height(ChunkHeightmapType::MotionBlockingNoLeaves, pos.0.x, pos.0.z);
    BlockPos::new(pos.0.x, height + 1, pos.0.z)
}

/// Vanilla `PathNavigation.moveTo(double, double, double, double)`.
pub fn move_to(mob: &dyn Mob, target: Vector3<f64>, speed: f64) -> bool {
    let steered = mob.get_mob_entity().steered();
    let living = &steered.mob_entity().living_entity;
    let mut navigator = steered.navigator();
    let path = navigator.create_path(living, target, 1);
    navigator.move_to_path(path, speed, living)
}

fn find_patrol_companions(mob: &dyn Mob) -> Vec<Arc<dyn EntityBase>> {
    let entity = mob.get_entity();
    let bounds = entity.bounding_box.load().expand(16.0, 16.0, 16.0);
    let mut companions = entity.world.load().get_entities_at_box(&bounds);
    companions.retain(|companion| {
        companion.get_entity().entity_id != entity.entity_id
            && companion
                .get_mob()
                .and_then(Mob::as_patrolling_monster)
                .is_some_and(PatrollingMonster::can_join_patrol)
    });
    companions
}

fn in_non_stopped_raid(mob: &dyn Mob) -> bool {
    let Some(raider) = mob.as_raider() else {
        return false;
    };
    let Some(raid_id) = raider.get_raider_data().raid_id.load() else {
        return false;
    };
    let world = mob.get_entity().world.load();
    world
        .raids
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(raid_id)
        .is_some_and(|raid| !raid.is_stopped())
}

impl Goal for LongDistancePatrolGoal {
    fn can_start(&mut self, mob: &dyn Mob) -> bool {
        let Some(patrol) = mob.as_patrolling_monster() else {
            return false;
        };
        if in_non_stopped_raid(mob) {
            return false;
        }
        let is_on_cooldown = mob.get_entity().world.load().get_world_age() < self.cooldown_until;

        let target = mob.get_mob_entity().get_target().clone();
        patrol.is_patrolling() && target.is_none() && patrol.has_patrol_target() && !is_on_cooldown
    }

    fn should_continue(&mut self, mob: &dyn Mob) -> bool {
        let Some(patrol) = mob.as_patrolling_monster() else {
            return false;
        };
        if in_non_stopped_raid(mob) {
            return false;
        }
        let target = mob.get_mob_entity().get_target().clone();
        patrol.is_patrolling() && target.is_none() && patrol.has_patrol_target()
    }

    fn controls(&self) -> Controls {
        Controls::MOVE
    }

    fn tick(&mut self, mob: &dyn Mob) {
        let Some(patrol) = mob.as_patrolling_monster() else {
            return;
        };
        if !mob.is_navigator_idle() {
            return;
        }
        let is_leader = patrol.is_patrol_leader();
        let companions = find_patrol_companions(mob);
        if patrol.is_patrolling() && companions.is_empty() {
            patrol.set_patrolling(false);
            return;
        }
        let Some(patrol_target) = patrol.get_patrol_target() else {
            return;
        };

        let entity = mob.get_entity();
        let pos = entity.pos.load();
        if is_leader
            && pos.squared_distance_to_vec(&patrol_target.to_centered_f64())
                < PATROL_TARGET_REACHED_DISTANCE * PATROL_TARGET_REACHED_DISTANCE
        {
            patrol.find_patrol_target();
            return;
        }

        let target = patrol_target.to_f64();
        let target = y_rot(pos - target, 90.0) * 0.4 + target;
        let world = entity.world.load();
        let path_target = surface_pos(
            &world,
            BlockPos::floored_v((target - pos).normalize() * 10.0 + pos),
        );
        let speed = if is_leader {
            self.leader_speed_modifier
        } else {
            self.speed_modifier
        };
        if !move_to(mob, path_target.0.to_f64(), speed) {
            self.move_randomly(mob);
            self.cooldown_until = world.get_world_age() + NAVIGATION_FAILED_COOLDOWN;
        } else if is_leader {
            for companion in &companions {
                if let Some(companion) = companion.get_mob().and_then(Mob::as_patrolling_monster) {
                    companion.set_patrol_target(path_target);
                }
            }
        }
    }
}
