use std::sync::atomic::Ordering::Relaxed;

use puffkin_data::Block;
use puffkin_data::tag::{self, Taggable};

use puffkin_core::entity::ai::goal::{Controls, Goal, GoalReach, IdleReach};
use puffkin_core::entity::mob::Mob;

#[derive(Default)]
pub struct ClimbOnTopOfPowderSnowGoal;

impl Goal for ClimbOnTopOfPowderSnowGoal {
    fn tick_reach(&self, _mob: &dyn Mob, _running: bool) -> Option<GoalReach> {
        Some(GoalReach::default())
    }

    fn idle_reach(&self) -> Option<IdleReach> {
        Some(IdleReach::always(GoalReach::default()))
    }

    fn can_start(&mut self, mob: &dyn Mob) -> bool {
        let entity = mob.get_entity();
        let in_powder_snow =
            entity.was_in_powder_snow.load(Relaxed) || entity.is_in_powder_snow.load(Relaxed);
        if !in_powder_snow
            || !entity
                .entity_type
                .has_tag(&tag::EntityType::MINECRAFT_POWDER_SNOW_WALKABLE_MOBS)
        {
            return false;
        }
        let above = entity.block_pos.load().up();
        let (block, state) = entity.world.load().get_block_and_state(&above);
        block.works_like(&Block::POWDER_SNOW)
            || state.get_block_collision_shapes_at(&above).next().is_none()
    }

    fn tick(&mut self, mob: &dyn Mob) {
        mob.get_mob_entity()
            .jump_control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .jump();
    }

    fn should_run_every_tick(&self) -> bool {
        true
    }

    fn controls(&self) -> Controls {
        Controls::JUMP
    }
}
