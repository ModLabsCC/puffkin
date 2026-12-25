//! Where a swimming mob strolls to.

use crate::entity::ai::brain::BrainState;
use crate::entity::ai::pathfinder::node::PathComputationType;
use crate::entity::ai::util::default_random_pos;
use crate::entity::mob::Mob;
use puffkin_util::math::vector3::Vector3;

pub const MAX_SWIMMABLE_POS_ATTEMPTS: i32 = 10;

#[must_use]
pub fn get_random_swimmable_pos(
    mob: &dyn Mob,
    max_horizontal_distance: i32,
    max_vertical_distance: i32,
) -> Option<Vector3<f64>> {
    get_random_swimmable_pos_with_brain(mob, max_horizontal_distance, max_vertical_distance, None)
}

#[must_use]
pub fn get_random_swimmable_pos_with_brain(
    mob: &dyn Mob,
    max_horizontal_distance: i32,
    max_vertical_distance: i32,
    brain: Option<&BrainState>,
) -> Option<Vector3<f64>> {
    let world = mob.get_entity().world.load();
    let mut target = default_random_pos::get_pos_with_brain(
        mob,
        max_horizontal_distance,
        max_vertical_distance,
        brain,
    );
    let mut count = 0;
    while let Some(pos) = target {
        let (block, state) = world.get_block_and_state(&pos.to_block_pos());
        if world
            .block_registry
            .is_pathfindable(block, state, PathComputationType::Water)
            || count >= MAX_SWIMMABLE_POS_ATTEMPTS
        {
            break;
        }
        count += 1;
        target = default_random_pos::get_pos_with_brain(
            mob,
            max_horizontal_distance,
            max_vertical_distance,
            brain,
        );
    }
    target
}
