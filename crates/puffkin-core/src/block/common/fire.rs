//! Fire rules that entities, lava and explosions share with the blocks.

use crate::entity::EntityBase;
use crate::world::World;
use crate::world::portal::nether::NetherPortal;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::HorizontalAxis;
use puffkin_data::dimension::Dimension;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;
use std::sync::Arc;
use std::sync::atomic::Ordering;

type FireProperties = puffkin_data::block_properties::FireLikeProperties;

/// Vanilla `ServerLevel.canSpreadFireAround`.
pub fn can_spread_fire_around(world: &World, pos: &BlockPos) -> bool {
    let spread_radius = world
        .level_info
        .load()
        .game_rules
        .fire_spread_radius_around_player;
    spread_radius == -1
        || world
            .get_nearest_player(pos.0.to_f64(), spread_radius as f64, |player| {
                !player.is_spectator()
            })
            .is_some()
}

#[must_use]
pub fn is_flammable(id: BlockStateId) -> bool {
    let block = id.to_block();

    if block.is_waterlogged(id) {
        return false;
    }

    block
        .flammable
        .as_ref()
        .is_some_and(|f| f.spread_chance > 0)
}

pub fn are_blocks_around_flammable(block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    for direction in BlockDirection::all() {
        let neighbor_pos = pos.offset(direction.to_offset());
        let state_id = block_accessor.get_block_state_id(&neighbor_pos);
        if is_flammable(state_id) {
            return true;
        }
    }
    false
}

fn get_state_for_position(world: &dyn BlockAccessor, pos: &BlockPos) -> BlockStateId {
    let down_pos = pos.down();
    let down_state = world.get_block_state(&down_pos);
    if is_flammable(down_state.id) || down_state.is_side_solid(BlockDirection::Up) {
        return Block::FIRE.default_state.id;
    }
    let mut fire_props = FireProperties::from_state_id(Block::FIRE.default_state.id);
    for direction in BlockDirection::all() {
        let neighbor_pos = pos.offset(direction.to_offset());
        let neighbor_state_id = world.get_block_state_id(&neighbor_pos);
        if is_flammable(neighbor_state_id) {
            match direction {
                BlockDirection::North => fire_props.north = true,
                BlockDirection::South => fire_props.south = true,
                BlockDirection::East => fire_props.east = true,
                BlockDirection::West => fire_props.west = true,
                BlockDirection::Up => fire_props.up = true,
                BlockDirection::Down => {}
            }
        }
    }
    fire_props.to_state_id(&Block::FIRE)
}

fn is_soul_base(block: &Block) -> bool {
    block.has_tag(&tag::Block::MINECRAFT_SOUL_FIRE_BASE_BLOCKS)
}

/// Vanilla `BaseFireBlock.getState`: the fire that burns at this position.
#[must_use]
pub fn get_state(world: &dyn BlockAccessor, pos: &BlockPos) -> BlockStateId {
    if is_soul_base(world.get_block(&pos.down())) {
        Block::SOUL_FIRE.default_state.id
    } else {
        get_state_for_position(world, pos)
    }
}

/// Vanilla `FireBlock.canSurvive`.
pub fn can_fire_survive(block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    block_accessor
        .get_block_state(&pos.down())
        .is_side_solid(BlockDirection::Up)
        || are_blocks_around_flammable(block_accessor, pos)
}

/// Vanilla `SoulFireBlock.canSurvive`.
pub fn can_soul_fire_survive(block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    let (block, state) = block_accessor.get_block_and_state(&pos.down());
    is_soul_base(block) && state.is_side_solid(BlockDirection::Up)
}

/// Whether the fire that burns at this position can survive there.
pub fn can_survive_at(world: &World, pos: &BlockPos) -> bool {
    if is_soul_base(world.get_block(&pos.down())) {
        can_soul_fire_survive(world, pos)
    } else {
        can_fire_survive(world, pos)
    }
}

/// Vanilla `BaseFireBlock.fireIgnite`.
pub fn fire_ignite(entity: &dyn EntityBase) {
    let base = entity.get_entity();
    if base.is_fire_immune() {
        return;
    }
    let ticks = base.fire_ticks.load(Ordering::Relaxed);
    if ticks < 0 {
        base.fire_ticks.store(ticks + 1, Ordering::Relaxed);
    } else if entity.get_player().is_some() {
        let added = base
            .world
            .load()
            .random()
            .next_inbetween_i32_exclusive(1, 3);
        base.fire_ticks.store(ticks + added, Ordering::Relaxed);
    }
    if base.fire_ticks.load(Ordering::Relaxed) >= 0 {
        entity.set_on_fire_for(8.0);
    }
}

/// Vanilla `BaseFireBlock.canBePlacedAt`.
pub fn can_place_at(
    world: &Arc<World>,
    block_pos: &BlockPos,
    forward_direction: BlockDirection,
) -> bool {
    world.get_block_state(block_pos).is_air()
        && (can_survive_at(world, block_pos)
            || should_light_portal_at(world, block_pos, forward_direction))
}

pub fn should_light_portal_at(
    world: &Arc<World>,
    block_pos: &BlockPos,
    direction: BlockDirection,
) -> bool {
    let dimension = &world.dimension;
    if dimension != &Dimension::OVERWORLD && dimension != &Dimension::THE_NETHER {
        return false;
    }
    let mut found = false;

    for dir in BlockDirection::all() {
        if world
            .get_block(&block_pos.offset(dir.to_offset()))
            .works_like(&Block::OBSIDIAN)
        {
            found = true;
            break;
        }
    }

    if !found {
        return false;
    }

    let dir = if direction.is_horizontal() {
        direction
            .rotate_counter_clockwise()
            .to_horizontal_axis()
            .unwrap_or(HorizontalAxis::X)
    } else {
        [HorizontalAxis::X, HorizontalAxis::Z][world.random().next_index(2)]
    };
    NetherPortal::get_new_portal(world, block_pos, dir).is_some()
}
