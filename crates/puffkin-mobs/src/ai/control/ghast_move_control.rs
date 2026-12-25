use std::sync::atomic::Ordering;

use puffkin_core::entity::ai::control::move_control::Operation;
use puffkin_core::entity::ai::control::{Control, MoveControlTrait};
use puffkin_core::entity::mob::Mob;
use puffkin_data::Block;
use puffkin_data::tag::Taggable;
use puffkin_util::math::block_traversal::for_each_block_intersected_between;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

pub struct GhastMoveControl {
    pub wanted: Vector3<f64>,
    pub speed_modifier: f64,
    pub operation: Operation,
    pub float_duration: i32,
    pub careful: bool,
    pub is_still: Option<fn(&dyn Mob) -> bool>,
}

impl GhastMoveControl {
    #[must_use]
    pub fn new(careful: bool, is_still: Option<fn(&dyn Mob) -> bool>) -> Self {
        Self {
            wanted: Vector3::default(),
            speed_modifier: 1.0,
            operation: Operation::Wait,
            float_duration: 0,
            careful,
            is_still,
        }
    }

    fn can_reach(&self, mob: &dyn Mob, travel: Vector3<f64>) -> bool {
        let aabb = mob.get_entity().bounding_box.load();
        let aabb_at_destination = aabb.shift(travel);
        if self.careful {
            let inflated = aabb_at_destination.expand_all(1.0);
            let start = BlockPos::floored_v(inflated.min);
            let end = BlockPos::floored_v(inflated.max);
            for pos in BlockPos::iterate(start, end) {
                if !Self::block_traversal_possible(mob, None, None, pos, false, false, true) {
                    return false;
                }
            }
        }
        let is_in_water = mob.get_entity().is_in_water();
        let is_in_lava = mob.get_entity().touching_lava.load(Ordering::Relaxed);
        let start = mob.get_entity().pos.load();
        let end = start + travel;

        for_each_block_intersected_between(start, end, &aabb_at_destination, |block_pos, _| {
            if aabb.intersects(&BoundingBox::from_block(&block_pos)) {
                true
            } else {
                Self::block_traversal_possible(
                    mob,
                    Some(start),
                    Some(end),
                    block_pos,
                    is_in_water,
                    is_in_lava,
                    self.careful,
                )
            }
        })
    }

    fn block_traversal_possible(
        mob: &dyn Mob,
        start: Option<Vector3<f64>>,
        end: Option<Vector3<f64>>,
        pos: BlockPos,
        can_path_through_water: bool,
        can_path_through_lava: bool,
        careful: bool,
    ) -> bool {
        let world = mob.get_entity().world.load();
        let state = world.get_block_state(&pos);
        if state.is_air() {
            return true;
        }

        let path_no_collisions = if let (Some(start), Some(end)) = (start, end) {
            let travel = end - start;
            let mob_bb = mob.get_entity().bounding_box.load();
            let mut collided = false;
            for shape in state.get_block_collision_shapes_at(&pos) {
                if mob_bb.collided_along_vector(travel, &shape.at_pos(pos)) {
                    collided = true;
                    break;
                }
            }
            !collided
        } else {
            state.collision_shapes.is_empty()
        };

        if !careful {
            return path_no_collisions;
        }

        let block = Block::from_state_id(state.id);
        if block.has_tag(&puffkin_data::tag::Block::MINECRAFT_HAPPY_GHAST_AVOIDS) {
            return false;
        }

        let (_, fluid_state) = world.get_fluid_and_fluid_state(&pos);
        if !fluid_state.is_empty {
            let fluid_collided = if let (Some(start), Some(end)) = (start, end) {
                let travel = end - start;
                let mob_bb = mob.get_entity().bounding_box.load();
                let fluid_box = BoundingBox::from_block(&pos);
                mob_bb.collided_along_vector(travel, &fluid_box)
            } else {
                true
            };

            if fluid_collided {
                if world.fluid_state_has_tag(&pos, &puffkin_data::tag::Fluid::MINECRAFT_WATER) {
                    if !can_path_through_water {
                        return false;
                    }
                } else if world.fluid_state_has_tag(&pos, &puffkin_data::tag::Fluid::MINECRAFT_LAVA)
                    && !can_path_through_lava
                {
                    return false;
                }
            }
        }

        path_no_collisions
    }
}

impl Control for GhastMoveControl {}

impl MoveControlTrait for GhastMoveControl {
    fn tick(&mut self, mob: &dyn Mob) {
        if self.is_still.is_some_and(|check| check(mob)) {
            self.operation = Operation::Wait;
            mob.get_mob_entity().stop_in_place();
            mob.get_mob_entity().steered().navigator().stop();
            return;
        }

        if self.operation == Operation::MoveTo {
            let timeout = self.float_duration <= 0;
            self.float_duration -= 1;
            if timeout {
                self.float_duration += mob.get_random().next_bounded_i32(5) + 2;
                let pos = mob.get_entity().pos.load();
                let travel = self.wanted - pos;
                if self.can_reach(mob, travel) {
                    let entity = mob.get_entity();
                    let current_vel = entity.velocity.load();
                    let flying_speed =
                        mob.get_mob_entity().living_entity.get_attribute_value(
                            &puffkin_data::attributes::Attributes::FLYING_SPEED,
                        ) * 5.0
                            / 3.0;
                    entity
                        .velocity
                        .store(current_vel + travel.normalize() * flying_speed);
                } else {
                    self.operation = Operation::Wait;
                }
            }
        }
    }

    fn set_wanted_position(&mut self, x: f64, y: f64, z: f64, speed_modifier: f64) {
        self.wanted = Vector3::new(x, y, z);
        self.speed_modifier = speed_modifier;
        self.operation = Operation::MoveTo;
    }

    fn has_wanted(&self) -> bool {
        self.operation == Operation::MoveTo
    }

    fn get_wanted_position(&self) -> Vector3<f64> {
        self.wanted
    }

    fn set_wait(&mut self) {
        self.operation = Operation::Wait;
    }
}
