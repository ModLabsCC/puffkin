use puffkin_data::environment_attribute::Activity;

use super::HappyGhastEntity;
use crate::ai::brain::{
    behavior::{
        animal_panic::AnimalPanic, baby_follow_adult,
        count_down_cooldown_ticks::CountDownCooldownTicks, follow_temptation::FollowTemptation,
        look_at_target_sink::LookAtTargetSink, move_to_target_sink::MoveToTargetSink,
        random_stroll, set_walk_target_from_look_target, swim::Swim,
    },
    sensing::sensor_type,
};
use puffkin_core::entity::ai::brain::behavior::{gate::run_one, timed::Timed};
use puffkin_core::entity::ai::brain::{
    Brain, BrainProvider,
    activity::ActivityData,
    memory::{MemoryModuleId, MemoryStatus, PackedMemories, types},
};
use puffkin_core::entity::mob::Mob;

pub const SPEED_MULTIPLIER_WHEN_IDLING: f32 = 1.0;
pub const SPEED_MULTIPLIER_WHEN_TEMPTED: f32 = 1.25;
pub const SPEED_MULTIPLIER_WHEN_FOLLOWING_ADULT: f32 = 1.1;
pub const BABY_GHAST_CLOSE_ENOUGH_DIST: f64 = 3.0;
pub const ADULT_FOLLOW_RANGE: (i32, i32) = (3, 16);

const MEMORIES: [MemoryModuleId; 13] = [
    types::IS_PANICKING.id(),
    types::HURT_BY.id(),
    types::HURT_BY_ENTITY.id(),
    types::WALK_TARGET.id(),
    types::LOOK_TARGET.id(),
    types::NEAREST_VISIBLE_LIVING_ENTITIES.id(),
    types::NEAREST_PLAYERS.id(),
    types::NEAREST_VISIBLE_PLAYER.id(),
    types::NEAREST_VISIBLE_ADULT.id(),
    types::TEMPTATION_COOLDOWN_TICKS.id(),
    types::TEMPTING_PLAYER.id(),
    types::IS_TEMPTED.id(),
    types::BREED_TARGET.id(),
];

pub(super) fn make_brain(happy_ghast: &HappyGhastEntity, packed: &PackedMemories) -> Brain {
    BrainProvider {
        memory_types: &MEMORIES,
        sensor_types: &[
            sensor_type::NEAREST_LIVING_ENTITIES,
            sensor_type::HURT_BY,
            sensor_type::FOOD_TEMPTATIONS,
            sensor_type::NEAREST_ADULT_ANY_TYPE,
            sensor_type::NEAREST_PLAYERS,
        ],
        activities,
    }
    .make_brain(happy_ghast, packed)
}

fn activities(_mob: &dyn Mob) -> Vec<ActivityData> {
    vec![
        init_core_activity(),
        init_idle_activity(),
        init_panic_activity(),
    ]
}

fn init_core_activity() -> ActivityData {
    ActivityData::with_priority_start(
        Activity::Core,
        0,
        vec![
            Box::new(Timed::new(Swim::new(0.8))),
            Box::new(Timed::new(AnimalPanic::with_fly_height(
                HappyGhastEntity::SPEED_MULTIPLIER_WHEN_PANICKING,
                0,
            ))),
            Box::new(Timed::new(LookAtTargetSink::new(45, 90))),
            Box::new(Timed::new(MoveToTargetSink::default())),
            Box::new(CountDownCooldownTicks::new(
                types::TEMPTATION_COOLDOWN_TICKS,
            )),
        ],
    )
}

fn init_idle_activity() -> ActivityData {
    ActivityData::with_pairs(
        Activity::Idle,
        vec![
            (
                1,
                Box::new(Timed::new(FollowTemptation::new_with_eyes(
                    |_| SPEED_MULTIPLIER_WHEN_TEMPTED,
                    |_| BABY_GHAST_CLOSE_ENOUGH_DIST,
                    true,
                ))),
            ),
            (
                2,
                Box::new(baby_follow_adult::create_with(
                    ADULT_FOLLOW_RANGE.0,
                    ADULT_FOLLOW_RANGE.1,
                    |_| SPEED_MULTIPLIER_WHEN_FOLLOWING_ADULT,
                    baby_follow_adult::TargetMemory::Player,
                    true,
                )),
            ),
            (
                3,
                Box::new(baby_follow_adult::create_with(
                    ADULT_FOLLOW_RANGE.0,
                    ADULT_FOLLOW_RANGE.1,
                    |_| SPEED_MULTIPLIER_WHEN_FOLLOWING_ADULT,
                    baby_follow_adult::TargetMemory::Adult,
                    true,
                )),
            ),
            (
                4,
                Box::new(run_one(vec![
                    (
                        Box::new(random_stroll::fly(SPEED_MULTIPLIER_WHEN_IDLING)),
                        1,
                    ),
                    (
                        Box::new(set_walk_target_from_look_target::create(1.0, 3)),
                        1,
                    ),
                ])),
            ),
        ],
    )
}

fn init_panic_activity() -> ActivityData {
    ActivityData::new(
        Activity::Panic,
        vec![],
        vec![(types::IS_PANICKING.id(), MemoryStatus::ValuePresent)],
        vec![],
    )
}

pub fn update_activity(body: &HappyGhastEntity) {
    body.mob_entity.with_brain(body, |brain| {
        brain.set_active_activity_to_first_valid(&[Activity::Panic, Activity::Idle]);
    });
}
