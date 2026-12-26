use puffkin_core::block::common::doors;
use puffkin_data::BlockDirection;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::Axis;
use puffkin_data::block_properties::DoorHinge;
use puffkin_data::block_properties::DoubleBlockHalf;
use puffkin_data::block_properties::HorizontalFacing;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockState, tag};
use puffkin_macros::puffkin_block_from_tag;
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockAccessor;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

use crate::weathering_copper::change_over_time;
use puffkin_core::block::BlockBehaviour;
use puffkin_core::block::BlockPlaceContext;
use puffkin_core::block::BrokenArgs;
use puffkin_core::block::CanPlaceAtArgs;
use puffkin_core::block::ExplodeArgs;
use puffkin_core::block::GetStateForNeighborUpdateArgs;
use puffkin_core::block::NormalUseArgs;
use puffkin_core::block::OnNeighborUpdateArgs;
use puffkin_core::block::OnPlaceArgs;
use puffkin_core::block::OnStateReplacedArgs;
use puffkin_core::block::PathComputationType;
use puffkin_core::block::PlayerPlacedArgs;
use puffkin_core::block::RandomTickArgs;
use puffkin_core::block::common::redstone::block_receives_redstone_power;
use puffkin_core::block::is_face_sturdy;
use puffkin_core::block::play_block_toggle_sound_expect;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;

use puffkin_core::world::World;
use puffkin_util::GameMode;

fn toggle_door(player: &Player, world: &Arc<World>, block_pos: &BlockPos) {
    let (block, block_state) = world.get_block_and_state_id(block_pos);
    let mut door_props = doors::DoorProperties::from_state_id(block_state);
    door_props.open = !door_props.open;

    let other_half = match door_props.half {
        DoubleBlockHalf::Upper => BlockDirection::Down,
        DoubleBlockHalf::Lower => BlockDirection::Up,
    };
    let other_pos = block_pos.offset(other_half.to_offset());

    let (other_block, other_state_id) = world.get_block_and_state_id(&other_pos);
    let mut other_door_props = doors::DoorProperties::from_state_id(other_state_id);
    other_door_props.open = door_props.open;

    world.set_block_state(
        block_pos,
        door_props.to_state_id(block),
        BlockFlags::NOTIFY_LISTENERS,
    );
    world.set_block_state(
        &other_pos,
        other_door_props.to_state_id(other_block),
        BlockFlags::NOTIFY_LISTENERS,
    );

    if let Some(sound) = doors::get_sound(block, door_props.open) {
        play_block_toggle_sound_expect(world, player, sound, block_pos);
    }

    let game_event = if door_props.open {
        puffkin_data::game_event::GameEvent::BlockOpen
    } else {
        puffkin_data::game_event::GameEvent::BlockClose
    };
    world.emit_game_event(game_event.name(), block_pos.to_centered_f64());
}

fn can_open_door(block: &Block) -> bool {
    block
        .block_set_type
        .is_some_and(|set_type| set_type.can_open_by_hand)
}

#[expect(clippy::pedantic)]
#[inline]
fn get_hinge(
    world: &World,
    pos: &BlockPos,
    place_context: &BlockPlaceContext,
    facing: HorizontalFacing,
) -> DoorHinge {
    let top_pos = pos.up();
    let left_dir = facing.rotate_counter_clockwise();
    let left_pos = pos.offset(left_dir.to_offset());
    let (_left_block, left_state) = world.get_block_and_state(&left_pos);
    let top_left = top_pos.offset(left_dir.to_offset());
    let top_state = world.get_block_state(&top_left);
    let right_dir = facing.rotate_clockwise();
    let right_pos = pos.offset(right_dir.to_offset());
    let (_right_block, right_state) = world.get_block_and_state(&right_pos);
    let top_right = top_pos.offset(right_dir.to_offset());
    let top_right_state = world.get_block_state(&top_right);

    let has_left_door = world
        .get_block(&left_pos)
        .has_tag(&tag::Block::MINECRAFT_DOORS)
        && doors::DoorProperties::from_state_id(left_state.id).half == DoubleBlockHalf::Lower;

    let has_right_door = world
        .get_block(&right_pos)
        .has_tag(&tag::Block::MINECRAFT_DOORS)
        && doors::DoorProperties::from_state_id(right_state.id).half == DoubleBlockHalf::Lower;

    let score = -(left_state.is_full_cube() as i32) - (top_state.is_full_cube() as i32)
        + right_state.is_full_cube() as i32
        + top_right_state.is_full_cube() as i32;

    if (!has_left_door || has_right_door) && score <= 0 {
        if (!has_right_door || has_left_door) && score >= 0 {
            let offset = facing.to_offset();
            let hit = place_context.cursor_pos;
            if (offset.x >= 0 || hit.z > 0.5)
                && (offset.x <= 0 || hit.z < 0.5)
                && (offset.z >= 0 || hit.x < 0.5)
                && (offset.z <= 0 || hit.x > 0.5)
            {
                DoorHinge::Left
            } else {
                DoorHinge::Right
            }
        } else {
            DoorHinge::Left
        }
    } else {
        DoorHinge::Right
    }
}

#[puffkin_block_from_tag("minecraft:doors")]
pub struct DoorBlock;

impl BlockBehaviour for DoorBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut door_props = doors::DoorProperties::default(args.block);
        let facing = args.player.living_entity.entity.get_horizontal_facing();
        let powered = block_receives_redstone_power(args.world, args.position)
            || block_receives_redstone_power(args.world, &args.position.up());
        door_props.facing = facing;
        door_props.half = DoubleBlockHalf::Lower;
        door_props.hinge = get_hinge(args.world, args.position, args.place_context, facing);
        door_props.open = powered;
        door_props.powered = powered;
        door_props.to_state_id(args.block)
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        has_support(args.block_accessor, args.position)
            && args
                .block_accessor
                .get_block_state(&args.position.up())
                .replaceable()
    }

    fn player_placed(&self, args: PlayerPlacedArgs<'_>) {
        let mut door_props = doors::DoorProperties::from_state_id(args.state_id);
        door_props.half = DoubleBlockHalf::Upper;
        args.world.set_block_state(
            &args.position.up(),
            door_props.to_state_id(args.block),
            BlockFlags::NOTIFY_ALL,
        );
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        {
            if !can_open_door(args.block) {
                return BlockActionResult::Pass;
            }

            toggle_door(args.player, args.world, args.position);

            BlockActionResult::Success
        }
    }

    fn explode(&self, args: ExplodeArgs<'_>) {
        if !args.explosion.can_trigger_blocks(args.world) || !can_open_door(args.block) {
            return;
        }
        let (block, state) = args.world.get_block_and_state_id(args.position);
        if block == args.block {
            let door = doors::DoorProperties::from_state_id(state);
            if door.half == DoubleBlockHalf::Lower && !door.powered {
                doors::set_open_in_state(args.world, args.position, block, state, !door.open);
            }
        }
    }

    fn broken(&self, args: BrokenArgs<'_>) {
        let door_props = doors::DoorProperties::from_state_id(args.state.id);
        let other_half_pos = match door_props.half {
            DoubleBlockHalf::Upper => args.position.down(),
            DoubleBlockHalf::Lower => args.position.up(),
        };

        let (other_block, other_state) = args.world.get_block_and_state(&other_half_pos);
        if other_block.id != args.block.id {
            args.world.update_neighbors(&other_half_pos, None);
            return; // Neighbor is already gone or is a different block
        }

        let other_props = doors::DoorProperties::from_state_id(other_state.id);
        if other_props.half == door_props.half {
            return;
        }

        let is_creative = args.player.gamemode.load() == GameMode::Creative;
        let flags = if door_props.half == DoubleBlockHalf::Upper && !is_creative {
            BlockFlags::NOTIFY_ALL
        } else {
            BlockFlags::SKIP_DROPS | BlockFlags::NOTIFY_ALL
        };

        args.world
            .break_block(&other_half_pos, Some(args.player), flags);
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        let block_state = args.world.get_block_state(args.position);
        let mut door_props = doors::DoorProperties::from_state_id(block_state.id);
        let other_half = match door_props.half {
            DoubleBlockHalf::Upper => BlockDirection::Down,
            DoubleBlockHalf::Lower => BlockDirection::Up,
        };
        let other_pos = args.position.offset(other_half.to_offset());
        let (other_block, other_state_id) = args.world.get_block_and_state_id(&other_pos);

        if other_block.id != args.block.id {
            return;
        }

        let powered = block_receives_redstone_power(args.world, args.position)
            || block_receives_redstone_power(args.world, &other_pos);

        if door_props.powered != powered {
            let Some(powered) = crate::redstone::fire_block_redstone_event(
                args.world,
                *args.position,
                block_state.id,
                door_props.powered,
                powered,
            ) else {
                return;
            };
            if door_props.powered == powered {
                return;
            }
            if args.world.get_block_state_id(args.position) != block_state.id
                || args.world.get_block_state_id(&other_pos) != other_state_id
            {
                return;
            }
            let mut other_door_props = doors::DoorProperties::from_state_id(other_state_id);

            door_props.powered = powered;
            other_door_props.powered = powered;

            if door_props.open != powered {
                door_props.open = powered;
                other_door_props.open = powered;

                if let Some(sound) = doors::get_sound(args.block, powered) {
                    args.world.play_block_toggle_sound(sound, *args.position);
                }
                let game_event = if powered {
                    puffkin_data::game_event::GameEvent::BlockOpen
                } else {
                    puffkin_data::game_event::GameEvent::BlockClose
                };
                args.world
                    .emit_game_event(game_event.name(), args.position.to_centered_f64());
            }

            args.world.set_block_state(
                args.position,
                door_props.to_state_id(args.block),
                BlockFlags::NOTIFY_ALL,
            );
            args.world.set_block_state(
                &other_pos,
                other_door_props.to_state_id(other_block),
                BlockFlags::NOTIFY_ALL,
            );
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let lv = doors::DoorProperties::from_state_id(args.state_id).half;
        if args.direction.to_axis() != Axis::Y
            || (lv == DoubleBlockHalf::Lower) != (args.direction == BlockDirection::Up)
        {
            if lv == DoubleBlockHalf::Lower
                && args.direction == BlockDirection::Down
                && !has_support(args.level, args.position)
            {
                return BlockStateId::AIR;
            }
        } else {
            // Any door counts: a copper door that weathers turns its other half into the next stage.
            let neighbor_block = Block::from_state_id(args.neighbor_state_id);
            if !neighbor_block.has_tag(&tag::Block::MINECRAFT_DOORS) {
                return BlockStateId::AIR;
            }
            let mut new_state = doors::DoorProperties::from_state_id(args.neighbor_state_id);
            if new_state.half == lv {
                return BlockStateId::AIR;
            }
            new_state.half = lv;
            return new_state.to_state_id(neighbor_block);
        }
        args.state_id
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        let new_block = args.world.get_block(args.position);
        if args.moved || new_block.has_tag(&tag::Block::MINECRAFT_DOORS) {
            return;
        }

        let door_props = doors::DoorProperties::from_state_id(args.old_state_id);
        let other_half_pos = match door_props.half {
            DoubleBlockHalf::Upper => args.position.down(),
            DoubleBlockHalf::Lower => args.position.up(),
        };

        let (other_block, other_state) = args.world.get_block_and_state(&other_half_pos);
        if other_block.id == args.block.id {
            let other_props = doors::DoorProperties::from_state_id(other_state.id);
            if other_props.half != door_props.half {
                args.world.break_block(
                    &other_half_pos,
                    None,
                    BlockFlags::SKIP_DROPS | BlockFlags::NOTIFY_ALL,
                );
            }
        }
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let door_props = doors::DoorProperties::from_state_id(args.state_id);
        if door_props.half == DoubleBlockHalf::Lower {
            change_over_time(args.world, args.position, args.block);
        }
    }

    fn is_pathfindable(&self, state: &BlockState, computation_type: PathComputationType) -> bool {
        match computation_type {
            PathComputationType::Land | PathComputationType::Air => {
                doors::DoorProperties::from_state_id(state.id).open
            }
            PathComputationType::Water => false,
        }
    }
}

fn has_support(world: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
    let below = block_pos.down();
    is_face_sturdy(
        world,
        &below,
        world.get_block_state(&below),
        BlockDirection::Up,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::sound::Sound;

    #[test]
    fn can_open_by_hand_comes_from_the_block_set_type() {
        assert!(!can_open_door(&Block::IRON_DOOR));
        assert!(can_open_door(&Block::OAK_DOOR));
        assert!(can_open_door(&Block::CHERRY_DOOR));
        assert!(can_open_door(&Block::BAMBOO_DOOR));
        assert!(can_open_door(&Block::COPPER_DOOR));
    }

    #[test]
    fn door_sound_comes_from_the_block_set_type() {
        assert_eq!(
            doors::get_sound(&Block::OAK_DOOR, true),
            Some(Sound::BlockWoodenDoorOpen)
        );
        assert_eq!(
            doors::get_sound(&Block::CHERRY_DOOR, false),
            Some(Sound::BlockCherryWoodDoorClose)
        );
        assert_eq!(
            doors::get_sound(&Block::BAMBOO_DOOR, true),
            Some(Sound::BlockBambooWoodDoorOpen)
        );
        assert_eq!(
            doors::get_sound(&Block::IRON_DOOR, false),
            Some(Sound::BlockIronDoorClose)
        );
        assert_eq!(
            doors::get_sound(&Block::COPPER_DOOR, true),
            Some(Sound::BlockCopperDoorOpen)
        );
    }
}
