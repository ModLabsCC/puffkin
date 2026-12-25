//! Bubble column rules for entities inside.

use crate::entity::{Entity, EntityBase};
use crate::world::World;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::BubbleColumnLikeProperties;
use puffkin_data::fluid::Fluid;
use puffkin_data::particle::Particle;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

pub const UPWARD_ACCELERATION: f64 = 0.06;

pub const UPWARD_MAX_SPEED: f64 = 0.7;

pub const SURFACE_UPWARD_ACCELERATION: f64 = 0.1;

pub const SURFACE_UPWARD_MAX_SPEED: f64 = 1.8;

pub const DOWNWARD_ACCELERATION: f64 = -0.03;

pub const DOWNWARD_MIN_SPEED: f64 = -0.3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BubbleColumnKind {
    Upward,
    Downward,
}

#[must_use]
pub fn kind_from_state(state: BlockStateId) -> BubbleColumnKind {
    let props = BubbleColumnLikeProperties::from_state_id(state);
    if props.r#drag {
        BubbleColumnKind::Downward
    } else {
        BubbleColumnKind::Upward
    }
}

#[must_use]
pub fn bubble_column_vertical_velocity(
    current_y: f64,
    kind: BubbleColumnKind,
    at_surface: bool,
) -> f64 {
    match (kind, at_surface) {
        (BubbleColumnKind::Upward, true) => {
            (current_y + SURFACE_UPWARD_ACCELERATION).min(SURFACE_UPWARD_MAX_SPEED)
        }
        (BubbleColumnKind::Upward, false) => {
            (current_y + UPWARD_ACCELERATION).min(UPWARD_MAX_SPEED)
        }
        (BubbleColumnKind::Downward, _) => {
            (current_y + DOWNWARD_ACCELERATION).max(DOWNWARD_MIN_SPEED)
        }
    }
}

#[must_use]
pub fn bubble_column_velocity(
    current: Vector3<f64>,
    kind: BubbleColumnKind,
    at_surface: bool,
) -> Vector3<f64> {
    Vector3::new(
        current.x,
        bubble_column_vertical_velocity(current.y, kind, at_surface),
        current.z,
    )
}

/// Pushes an entity in a bubble column. One at the top of the column gets the stronger push.
pub fn entity_inside(world: &World, pos: &BlockPos, state: BlockStateId, entity: &dyn EntityBase) {
    let drag_down = kind_from_state(state) == BubbleColumnKind::Downward;
    let above = world.get_block_state(&pos.up());
    let nothing_above = above.get_block_collision_shapes().next().is_none()
        && Fluid::fluid_state_of(above.id).0.id == Fluid::EMPTY.id;
    if nothing_above {
        entity.on_above_bubble_column(drag_down, pos);
    } else {
        entity.on_inside_bubble_column(drag_down);
    }
}

/// The regular entity push, capped at a maximum speed.
pub fn push_entity(entity: &Entity, drag_down: bool, at_surface: bool) {
    let kind = if drag_down {
        BubbleColumnKind::Downward
    } else {
        BubbleColumnKind::Upward
    };
    entity.velocity.store(bubble_column_velocity(
        entity.velocity.load(),
        kind,
        at_surface,
    ));
}

/// The push projectiles get: the same acceleration without the speed caps.
pub fn push_projectile(entity: &Entity, drag_down: bool, at_surface: bool) {
    let push = if drag_down {
        DOWNWARD_ACCELERATION
    } else if at_surface {
        SURFACE_UPWARD_ACCELERATION
    } else {
        UPWARD_ACCELERATION
    };
    let mut velocity = entity.velocity.load();
    velocity.y += push;
    entity.velocity.store(velocity);
}

/// Splash and bubble particles at the top of a bubble column.
pub fn send_bubble_column_particles(world: &World, pos: &BlockPos) {
    let random = world.random();
    for _ in 0..2 {
        for (particle, offset_y, speed) in
            [(Particle::Splash, 0.0, 1.0), (Particle::Bubble, 0.01, 0.2)]
        {
            let at = Vector3::new(
                f64::from(pos.0.x) + random.next_f64(),
                f64::from(pos.0.y + 1),
                f64::from(pos.0.z) + random.next_f64(),
            );
            world.spawn_particle(at, Vector3::new(0.0, offset_y, 0.0), speed, 1, particle);
        }
    }
}
