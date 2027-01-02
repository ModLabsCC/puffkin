//! Bed rules that sleeping entities share with the block.

use crate::entity::Entity;
use crate::entity::dismount_helper;
use crate::world::World;
use puffkin_data::HorizontalFacingExt;
use puffkin_data::block_properties::BedPart;
use puffkin_data::entity::EntityType;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::tag::{Block as BlockTag, Taggable};
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::math::{cos, sin};
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub type BedProperties = puffkin_data::block_properties::WhiteBedLikeProperties;

pub fn stand_up(entity: &Entity, world: &World, bed_pos: &BlockPos, state_id: BlockStateId) {
    const STAND_UP_HEIGHT: f64 = 0.1;
    let facing = BedProperties::from_state_id(state_id)
        .facing
        .to_block_direction();
    let stand_up = find_stand_up_position(
        entity.entity_type,
        world,
        bed_pos,
        facing,
        entity.yaw.load(),
    )
    .unwrap_or_else(|| bed_pos.up().to_f64().add_raw(0.0, STAND_UP_HEIGHT, 0.0));
    let yaw = dismount_helper::look_at_yaw(stand_up, bed_pos);
    entity.set_pos(stand_up);
    entity.set_rotation(yaw, 0.0);
}

pub fn find_stand_up_position(
    entity_type: &'static EntityType,
    world: &World,
    pos: &BlockPos,
    forward: BlockDirection,
    yaw: f32,
) -> Option<Vector3<f64>> {
    let right = forward.rotate_clockwise();
    let side = if is_facing_angle(right, yaw) {
        right.opposite()
    } else {
        right
    };

    if is_bunk_bed(world, pos) {
        find_bunk_bed_stand_up_position(entity_type, world, pos, forward, side)
    } else {
        let offsets = bed_stand_up_offsets(forward, side);
        find_stand_up_position_at_offset(entity_type, world, pos, &offsets, true)
            .or_else(|| find_stand_up_position_at_offset(entity_type, world, pos, &offsets, false))
    }
}

/// Vanilla `AbstractBedBlock.getSleepHeight`: the top of the bed's shape, if it has one.
pub fn get_sleep_height(state: &BlockState) -> Option<f64> {
    state
        .get_block_collision_shapes()
        .map(|shape| shape.max.y)
        .reduce(f64::max)
}

pub fn set_occupied(
    occupied: bool,
    world: &Arc<World>,
    block: &Block,
    block_pos: &BlockPos,
    state_id: BlockStateId,
) {
    let mut bed_props = BedProperties::from_state_id(state_id);
    bed_props.occupied = occupied;
    world.set_block_state(
        block_pos,
        bed_props.to_state_id(block),
        BlockFlags::NOTIFY_LISTENERS,
    );

    let other_half_pos = if bed_props.part == BedPart::Head {
        block_pos.offset(bed_props.facing.opposite().to_offset())
    } else {
        block_pos.offset(bed_props.facing.to_offset())
    };
    bed_props.part = if bed_props.part == BedPart::Head {
        BedPart::Foot
    } else {
        BedPart::Head
    };
    if world.get_block(&other_half_pos) == block {
        world.set_block_state(
            &other_half_pos,
            bed_props.to_state_id(block),
            BlockFlags::NOTIFY_LISTENERS,
        );
    }
}

pub fn find_bunk_bed_stand_up_position(
    entity_type: &'static EntityType,
    world: &World,
    pos: &BlockPos,
    forward: BlockDirection,
    side: BlockDirection,
) -> Option<Vector3<f64>> {
    let offsets = bed_surround_stand_up_offsets(forward, side);
    if let Some(position) =
        find_stand_up_position_at_offset(entity_type, world, pos, &offsets, true)
    {
        return Some(position);
    }

    let below = pos.down();
    if let Some(position) =
        find_stand_up_position_at_offset(entity_type, world, &below, &offsets, true)
    {
        return Some(position);
    }

    let above_offsets = bed_above_stand_up_offsets(forward);
    if let Some(position) =
        find_stand_up_position_at_offset(entity_type, world, pos, &above_offsets, true)
    {
        return Some(position);
    }

    if let Some(position) =
        find_stand_up_position_at_offset(entity_type, world, pos, &offsets, false)
    {
        return Some(position);
    }

    find_stand_up_position_at_offset(entity_type, world, &below, &offsets, false).or_else(|| {
        find_stand_up_position_at_offset(entity_type, world, pos, &above_offsets, false)
    })
}

pub fn find_stand_up_position_at_offset(
    entity_type: &'static EntityType,
    world: &World,
    pos: &BlockPos,
    offsets: &[(i32, i32)],
    check_dangerous: bool,
) -> Option<Vector3<f64>> {
    offsets.iter().find_map(|(dx, dz)| {
        let check_pos = BlockPos(Vector3::new(pos.0.x + dx, pos.0.y, pos.0.z + dz));
        dismount_helper::find_safe_dismount_location(
            entity_type,
            world,
            &check_pos,
            check_dangerous,
        )
    })
}

pub fn is_bunk_bed(world: &World, pos: &BlockPos) -> bool {
    world
        .get_block(&pos.down())
        .has_tag(&BlockTag::MINECRAFT_BEDS)
}

#[must_use]
pub fn is_facing_angle(direction: BlockDirection, yaw: f32) -> bool {
    let radians = yaw.to_radians();
    let dx = -sin(radians);
    let dz = cos(radians);
    let offset = direction.to_offset();
    offset.x as f32 * dx + offset.z as f32 * dz > 0.0
}

#[must_use]
pub fn bed_stand_up_offsets(forward: BlockDirection, side: BlockDirection) -> Vec<(i32, i32)> {
    let mut offsets = bed_surround_stand_up_offsets(forward, side);
    offsets.extend(bed_above_stand_up_offsets(forward));
    offsets
}

#[must_use]
pub fn bed_surround_stand_up_offsets(
    forward: BlockDirection,
    side: BlockDirection,
) -> Vec<(i32, i32)> {
    let (fx, fz) = step(forward);
    let (sx, sz) = step(side);
    vec![
        (sx, sz),
        (sx - fx, sz - fz),
        (sx - fx * 2, sz - fz * 2),
        (-fx * 2, -fz * 2),
        (-sx - fx * 2, -sz - fz * 2),
        (-sx - fx, -sz - fz),
        (-sx, -sz),
        (-sx + fx, -sz + fz),
        (fx, fz),
        (sx + fx, sz + fz),
    ]
}

#[must_use]
pub fn bed_above_stand_up_offsets(forward: BlockDirection) -> Vec<(i32, i32)> {
    let (fx, fz) = step(forward);
    vec![(0, 0), (-fx, -fz)]
}

#[must_use]
pub fn step(direction: BlockDirection) -> (i32, i32) {
    let offset = direction.to_offset();
    (offset.x, offset.z)
}

pub fn destroy_after_use(world: &Arc<World>, bed_pos: BlockPos) {
    if !world.get_block(&bed_pos).works_like(&Block::STRAW_BED) {
        return;
    }
    world.play_block_sound(
        Sound::BlockStrawBedBreakLeave,
        SoundCategory::Blocks,
        bed_pos,
    );
    world.set_block_state(&bed_pos, BlockStateId::AIR, BlockFlags::NOTIFY_ALL);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cosine of 90 degrees is zero in vanilla's table, an exact one is just below it.
    #[test]
    fn a_quarter_turn_faces_only_west() {
        assert!(is_facing_angle(BlockDirection::West, 90.0));
        assert!(!is_facing_angle(BlockDirection::South, 90.0));
        assert!(!is_facing_angle(BlockDirection::North, 90.0));
    }
}
