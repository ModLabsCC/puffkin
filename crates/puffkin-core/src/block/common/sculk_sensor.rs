//! Sculk sensor rules that the block entity shares with the blocks.

use crate::block::common::note;
use crate::world::World;
use crate::{
    block::entities::sculk_sensor::Sensor, entity::EntityBase, world::game_event::GameEventContext,
};
use puffkin_data::block_properties::{
    CalibratedSculkSensorLikeProperties, HorizontalFacing, SculkSensorLikeProperties,
    SculkSensorPhase,
};
use puffkin_data::game_event::GameEvent;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection, BlockId, BlockStateId};
use puffkin_protocol::{
    bedrock::client::{CLevelEvent, LevelEvent},
    codec::var_int::VarInt,
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::BlockFlags;
use std::sync::{Arc, atomic::Ordering};

#[must_use]
pub const fn horizontal_facing_to_dir(facing: HorizontalFacing) -> BlockDirection {
    match facing {
        HorizontalFacing::North => BlockDirection::North,
        HorizontalFacing::South => BlockDirection::South,
        HorizontalFacing::West => BlockDirection::West,
        HorizontalFacing::East => BlockDirection::East,
    }
}

/// Vanilla `SculkSensorBlock.updateNeighbours`: notifies both the sensor's own cell
/// and the cell below it, which receives strong direct power downwards.
pub fn update_neighbors(world: &Arc<World>, pos: &BlockPos, block: &Block) {
    world.update_neighbors_at(pos, block, None);
    world.update_neighbors_at(&pos.down(), block, None);
}

/// Both sensor variants carry the same phase property under different types.
#[must_use]
pub fn sculk_sensor_phase(block: &Block, state_id: BlockStateId) -> SculkSensorPhase {
    if block.base_id() == BlockId::CALIBRATED_SCULK_SENSOR {
        CalibratedSculkSensorLikeProperties::from_state_id(state_id).sculk_sensor_phase
    } else {
        SculkSensorLikeProperties::from_state_id(state_id).sculk_sensor_phase
    }
}

pub fn get_calibrated_sculk_sensor_input_strength(
    world: &World,
    pos: &BlockPos,
    facing: HorizontalFacing,
) -> u8 {
    let input_dir = horizontal_facing_to_dir(facing).opposite();
    let neighbor_pos = pos.offset(input_dir.to_offset());
    let (neighbor_block, neighbor_state) = world.get_block_and_state(&neighbor_pos);
    super::redstone::get_redstone_power(
        neighbor_block,
        neighbor_state,
        world,
        &neighbor_pos,
        input_dir,
    )
}

pub const ACTIVE_TICKS: u8 = 30;

pub const CALIBRATED_ACTIVE_TICKS: u8 = 10;

pub const RESONANCE_NOTES: [u16; 16] = [0, 0, 2, 4, 6, 7, 9, 10, 12, 14, 15, 18, 19, 21, 22, 24];

pub const RESONANCE_EVENTS: [GameEvent; 15] = [
    GameEvent::Resonate1,
    GameEvent::Resonate2,
    GameEvent::Resonate3,
    GameEvent::Resonate4,
    GameEvent::Resonate5,
    GameEvent::Resonate6,
    GameEvent::Resonate7,
    GameEvent::Resonate8,
    GameEvent::Resonate9,
    GameEvent::Resonate10,
    GameEvent::Resonate11,
    GameEvent::Resonate12,
    GameEvent::Resonate13,
    GameEvent::Resonate14,
    GameEvent::Resonate15,
];

#[must_use]
pub fn with_phase(state: BlockStateId, phase: SculkSensorPhase, power: u8) -> BlockStateId {
    let block = state.to_block();
    if block.base_id() == BlockId::CALIBRATED_SCULK_SENSOR {
        let mut props = CalibratedSculkSensorLikeProperties::from_state_id(state);
        props.sculk_sensor_phase = phase;
        props.power = power;
        props.to_state_id(block)
    } else {
        let mut props = SculkSensorLikeProperties::from_state_id(state);
        props.sculk_sensor_phase = phase;
        props.power = power;
        props.to_state_id(block)
    }
}

pub fn click(world: &World, pos: &BlockPos, active: bool) {
    let (sound, bedrock) = if active {
        (Sound::BlockSculkSensorClicking, "power.on.sculk_sensor")
    } else {
        (
            Sound::BlockSculkSensorClickingStop,
            "power.off.sculk_sensor",
        )
    };
    world.play_bedrock_level_sound(bedrock, &pos.to_centered_f64(), -1);
    let pitch = world.random().next_f32() * 0.2 + 0.8;
    world.play_sound_fine(
        sound,
        SoundCategory::Blocks,
        &pos.to_centered_f64(),
        1.0,
        pitch,
    );
}

pub fn can_receive(world: &World, pos: &BlockPos, state: BlockStateId, frequency: u8) -> bool {
    let block = state.to_block();
    if block.base_id() == BlockId::CALIBRATED_SCULK_SENSOR {
        let props = CalibratedSculkSensorLikeProperties::from_state_id(state);
        let input = get_calibrated_sculk_sensor_input_strength(world, pos, props.facing);
        if input != 0 && input != frequency {
            return false;
        }
    }
    frequency != 0 && sculk_sensor_phase(block, state) == SculkSensorPhase::Inactive
}

pub fn activate<const CALIBRATED: bool>(
    world: &Arc<World>,
    sensor: &Sensor<CALIBRATED>,
    power: u8,
    frequency: u8,
    source: Option<&Arc<dyn EntityBase>>,
) {
    let pos = &sensor.position;
    let (block, state) = world.get_block_and_state_id(pos);
    let expected = if CALIBRATED {
        BlockId::CALIBRATED_SCULK_SENSOR
    } else {
        BlockId::SCULK_SENSOR
    };
    if block.base_id() != expected || sculk_sensor_phase(block, state) != SculkSensorPhase::Inactive
    {
        return;
    }
    let active = with_phase(state, SculkSensorPhase::Active, power);
    let installed = || {
        world.get_live_block_entity(pos).is_some_and(|be| {
            be.as_any()
                .downcast_ref::<Sensor<CALIBRATED>>()
                .is_some_and(|current| std::ptr::eq(current, sensor))
        })
    };
    let active_phase = || {
        let current = world.get_block_state_id(pos);
        current.to_block() == block
            && sculk_sensor_phase(block, current) == SculkSensorPhase::Active
    };
    let still_active = || active_phase() && installed();
    if world
        .set_block_state_if(pos, active, BlockFlags::NOTIFY_ALL, |old| {
            if old != state || !installed() {
                return false;
            }
            sensor
                .last_vibration_frequency
                .store(i32::from(frequency), Ordering::Relaxed);
            true
        })
        .is_none()
        || !active_phase()
    {
        return;
    }
    // The timer belongs to the committed phase even if a callback reloaded its entity.
    let duration = if CALIBRATED {
        CALIBRATED_ACTIVE_TICKS
    } else {
        ACTIVE_TICKS
    };
    world.schedule_block_tick(block, *pos, duration, TickPriority::Normal);
    // Redstone follows the committed phase even if physics reloaded the sensor NBT.
    update_neighbors(world, pos, block);
    if !still_active() {
        return;
    }
    for direction in BlockDirection::all() {
        let neighbor = pos.offset(direction.to_offset());
        let (resonator, affected) = world.get_block_and_state(&neighbor);
        if resonator.has_tag(&tag::Block::MINECRAFT_VIBRATION_RESONATORS) {
            let index = usize::from(frequency);
            world.emit_game_event_with_context(
                RESONANCE_EVENTS[index - 1].name(),
                neighbor.to_centered_f64(),
                &GameEventContext::from_source(source, Some(affected)),
            );
            if !still_active() {
                return;
            }
            let pitch = note::get_note_pitch(RESONANCE_NOTES[index]);
            world.broadcast_to_chunk_bedrock(
                neighbor.chunk_position(),
                &CLevelEvent {
                    event_id: VarInt(LevelEvent::SoundAmethystResonate as i32),
                    position: neighbor.to_f64().to_f32_lossy(),
                    data: VarInt((pitch * 1000.0) as i32),
                },
            );
            world.play_sound_fine(
                Sound::BlockAmethystBlockResonate,
                SoundCategory::Blocks,
                &neighbor.to_centered_f64(),
                1.0,
                pitch,
            );
        }
    }
    world.emit_game_event_with_context(
        GameEvent::SculkSensorTendrilsClicking.name(),
        pos.to_centered_f64(),
        &GameEventContext::from_source(source, None),
    );
    if still_active() && !world.get_block_state(pos).is_waterlogged() {
        click(world, pos, true);
    }
}
