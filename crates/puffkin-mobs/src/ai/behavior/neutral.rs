use puffkin_data::entity::EntityType;

use crate::ai::goal::reset_universal_anger::ResetUniversalAngerGoal;
use puffkin_core::entity::ai::behavior::hunting::{self, Hunt};
use puffkin_core::entity::ai::goal::active_target::TargetCondition;
use puffkin_core::entity::ai::goal::goal_selector::GoalSelector;
use puffkin_core::entity::ai::target_match::TargetMatch;
use puffkin_core::entity::mob::MobEntity;

/// Target pair every neutral mob shares: go for a player only while holding a grudge,
/// and swap that grudge for a universal one when the gamerule says so.
///
/// The revenge goal stays at the call site -> its priority and alert filter differ per mob.
pub fn apply_targets(
    targets: &GoalSelector,
    mob: &MobEntity,
    angry_priority: u8,
    reset_priority: u8,
    alert_others: bool,
) {
    hunting::apply(
        targets,
        mob,
        &[
            Hunt::new(angry_priority, TargetMatch::Type(&EntityType::PLAYER), true)
                .when(TargetCondition::AngryAt),
        ],
    );
    targets.add_goal(reset_priority, ResetUniversalAngerGoal::new(alert_others));
}
