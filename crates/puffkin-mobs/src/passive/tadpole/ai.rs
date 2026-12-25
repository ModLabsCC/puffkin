use puffkin_data::entity::EntityType;
use puffkin_data::environment_attribute::Activity;

use super::TadpoleEntity;
use crate::ai::brain::{
    behavior::{
        animal_panic::AnimalPanic,
        count_down_cooldown_ticks::CountDownCooldownTicks,
        follow_temptation::{DEFAULT_CLOSE_ENOUGH_DIST, FollowTemptation},
        look_at_target_sink::LookAtTargetSink,
        move_to_target_sink::MoveToTargetSink,
        random_stroll, set_entity_look_target_sometimes, set_walk_target_from_look_target,
    },
    sensing::sensor_type,
};
use puffkin_core::entity::ai::brain::behavior::{
    gate::{GateBehavior, OrderPolicy, RunningPolicy},
    one_shot::trigger_if,
    timed::Timed,
};
use puffkin_core::entity::ai::brain::{
    Brain, BrainProvider,
    activity::ActivityData,
    memory::{MemoryStatus, PackedMemories, types},
};
use puffkin_core::entity::mob::Mob;

const SPEED_MULTIPLIER_WHEN_PANICKING: f32 = 2.0;
const SPEED_MULTIPLIER_WHEN_IDLING_IN_WATER: f32 = 0.5;
const SPEED_MULTIPLIER_WHEN_TEMPTED: f32 = 1.25;

pub(super) fn make_brain(tadpole: &TadpoleEntity, packed: &PackedMemories) -> Brain {
    BrainProvider {
        memory_types: &[],
        sensor_types: &[
            sensor_type::NEAREST_LIVING_ENTITIES,
            sensor_type::NEAREST_PLAYERS,
            sensor_type::HURT_BY,
            sensor_type::FROG_TEMPTATIONS,
        ],
        activities,
    }
    .make_brain(tadpole, packed)
}

fn activities(_mob: &dyn Mob) -> Vec<ActivityData> {
    vec![
        ActivityData::with_priority_start(
            Activity::Core,
            0,
            vec![
                Box::new(Timed::new(AnimalPanic::new(
                    SPEED_MULTIPLIER_WHEN_PANICKING,
                ))),
                Box::new(Timed::new(LookAtTargetSink::new(45, 90))),
                Box::new(Timed::new(MoveToTargetSink::default())),
                Box::new(CountDownCooldownTicks::new(
                    types::TEMPTATION_COOLDOWN_TICKS,
                )),
            ],
        ),
        ActivityData::with_priority_start(
            Activity::Idle,
            0,
            vec![
                Box::new(set_entity_look_target_sometimes::create_matching(
                    Some(&EntityType::PLAYER),
                    6.0,
                    30,
                    60,
                )),
                Box::new(Timed::new(FollowTemptation::new(
                    |_| SPEED_MULTIPLIER_WHEN_TEMPTED,
                    |_| DEFAULT_CLOSE_ENOUGH_DIST,
                ))),
                Box::new(GateBehavior::new(
                    "GateBehavior",
                    vec![(types::WALK_TARGET.id(), MemoryStatus::ValueAbsent)],
                    Vec::new(),
                    OrderPolicy::Ordered,
                    RunningPolicy::TryAll,
                    vec![
                        (
                            Box::new(random_stroll::swim(SPEED_MULTIPLIER_WHEN_IDLING_IN_WATER)),
                            2,
                        ),
                        (
                            Box::new(set_walk_target_from_look_target::create(
                                SPEED_MULTIPLIER_WHEN_IDLING_IN_WATER,
                                3,
                            )),
                            3,
                        ),
                        (
                            Box::new(trigger_if("TriggerIf", Vec::new(), |tick| {
                                tick.mob.get_entity().is_in_water()
                            })),
                            5,
                        ),
                    ],
                )),
            ],
        ),
    ]
}
