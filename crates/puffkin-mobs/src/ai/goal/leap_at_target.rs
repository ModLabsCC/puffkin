use puffkin_core::entity::EntityBase;
use puffkin_core::entity::ai::goal::{Controls, Goal, GoalReach, to_goal_ticks, watched};
use puffkin_core::entity::mob::Mob;
use puffkin_util::math::vector3::Vector3;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

const MIN_DISTANCE: f64 = 2.0;
const MAX_DISTANCE: f64 = 4.0;
/// Distance by which the target can come closer before the mob's turn.
const TARGET_MOTION: f64 = 2.0;
const HORIZONTAL_SPEED: f64 = 0.4;

pub struct LeapAtTargetGoal {
    goal_control: Controls,
    yd: f32,
    target: Option<Weak<dyn EntityBase>>,
}

impl LeapAtTargetGoal {
    #[must_use]
    pub const fn new(yd: f32) -> Self {
        Self {
            goal_control: Controls::MOVE.union(Controls::JUMP),
            yd,
            target: None,
        }
    }
}

impl Goal for LeapAtTargetGoal {
    fn tick_reach(&self, mob: &dyn Mob, _running: bool) -> Option<GoalReach> {
        let target = mob.get_mob_entity().get_target();
        let in_range = target.is_some_and(|target| {
            let distance_sq = target
                .get_entity()
                .pos
                .load()
                .squared_distance_to_vec(&mob.get_entity().pos.load());
            distance_sq <= (MAX_DISTANCE + TARGET_MOTION) * (MAX_DISTANCE + TARGET_MOTION)
        });
        Some(GoalReach {
            leap: if in_range {
                HORIZONTAL_SPEED.max(f64::from(self.yd))
            } else {
                0.0
            },
            watched: watched(self.target.as_ref()),
            ..GoalReach::default()
        })
    }

    fn can_start(&mut self, mob: &dyn Mob) -> bool {
        if mob.get_controlling_passenger().is_some() {
            return false;
        }

        let mob_entity = mob.get_mob_entity();
        let entity = &mob_entity.living_entity.entity;

        if !entity.on_ground.load(Ordering::Relaxed) {
            return false;
        }

        let target = mob_entity.get_target();
        let Some(target) = target else {
            return false;
        };

        if !target.get_entity().is_alive() {
            return false;
        }

        let mob_pos = entity.pos.load();
        let target_pos = target.get_entity().pos.load();
        let dist_sq = mob_pos.squared_distance_to_vec(&target_pos);

        if !(MIN_DISTANCE * MIN_DISTANCE..=MAX_DISTANCE * MAX_DISTANCE).contains(&dist_sq) {
            return false;
        }

        if mob.get_random().next_bounded_i32(to_goal_ticks(5)) != 0 {
            return false;
        }

        self.target = Some(Arc::downgrade(&target));
        true
    }

    fn should_continue(&mut self, mob: &dyn Mob) -> bool {
        let entity = &mob.get_mob_entity().living_entity.entity;
        !entity.on_ground.load(Ordering::Relaxed)
    }

    fn start(&mut self, mob: &dyn Mob) {
        let Some(target) = self.target.as_ref().and_then(Weak::upgrade) else {
            return;
        };

        let mob_entity = mob.get_mob_entity();
        let entity = &mob_entity.living_entity.entity;
        let mob_pos = entity.pos.load();
        let target_pos = target.get_entity().pos.load();
        let movement = entity.velocity.load();

        let dx = target_pos.x - mob_pos.x;
        let dz = target_pos.z - mob_pos.z;
        let dist_xz_sq = dx * dx + dz * dz;

        let delta = if dist_xz_sq > 1.0E-7 {
            let dist_xz = dist_xz_sq.sqrt();
            Vector3::new(
                (dx / dist_xz) * HORIZONTAL_SPEED + movement.x * 0.2,
                f64::from(self.yd),
                (dz / dist_xz) * HORIZONTAL_SPEED + movement.z * 0.2,
            )
        } else {
            Vector3::new(dx, f64::from(self.yd), dz)
        };

        entity.set_velocity(delta);
    }

    fn stop(&mut self, _mob: &dyn Mob) {
        self.target = None;
    }

    fn controls(&self) -> Controls {
        self.goal_control
    }
}
