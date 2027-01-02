use puffkin_core::block::OnEntityStepArgs;
use puffkin_core::block::common::sculk_sensor;
use puffkin_data::entity::EntityType;
use std::sync::{Arc, atomic::Ordering};

use puffkin_core::block::entities::calibrated_sculk_sensor::CalibratedSculkSensorBlockEntity;
use puffkin_core::block::entities::sculk_sensor::SculkSensorBlockEntity;
use puffkin_core::block::{
    BlockBehaviour, BlockMetadata, EmitsRedstonePowerArgs, GetComparatorOutputArgs,
    GetRedstonePowerArgs, OnPlaceArgs, OnScheduledTickArgs, OnStateReplacedArgs,
    PathComputationType, PlacedArgs,
};
use puffkin_data::block_properties::{
    CalibratedSculkSensorLikeProperties, SculkSensorLikeProperties, SculkSensorPhase,
};
use puffkin_data::{BlockDirection, BlockId, BlockState, BlockStateId};
use puffkin_world::tick::TickPriority;
use puffkin_world::world::BlockFlags;

pub struct SculkSensorBlock;

impl BlockMetadata for SculkSensorBlock {
    fn ids() -> Box<[BlockId]> {
        [BlockId::SCULK_SENSOR, BlockId::CALIBRATED_SCULK_SENSOR].into()
    }
}

const COOLDOWN_TICKS: u8 = 10;
impl BlockBehaviour for SculkSensorBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        if args.block.base_id() == BlockId::CALIBRATED_SCULK_SENSOR {
            let mut props = CalibratedSculkSensorLikeProperties::default(args.block);
            props.facing = args.player.living_entity.entity.get_horizontal_facing();
            props.waterlogged = args.replacing.water_source();
            props.to_state_id(args.block)
        } else {
            let mut props = SculkSensorLikeProperties::default(args.block);
            props.waterlogged = args.replacing.water_source();
            props.to_state_id(args.block)
        }
    }

    fn on_entity_step(&self, args: OnEntityStepArgs<'_>) {
        if args.entity.get_entity().entity_type == &EntityType::WARDEN
            || sculk_sensor::sculk_sensor_phase(args.block, args.state.id)
                != SculkSensorPhase::Inactive
            || !args.entity.disturbs_blocks()
        {
            return;
        }
        if let Some(be) = args.world.get_block_entity(args.position) {
            if let Some(sensor) = be.as_any().downcast_ref::<SculkSensorBlockEntity>() {
                sensor.step(args.world, args.entity);
            } else if let Some(sensor) = be
                .as_any()
                .downcast_ref::<CalibratedSculkSensorBlockEntity>()
            {
                sensor.step(args.world, args.entity);
            }
        }
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        if args.old_state_id.to_block() != args.block
            && !args
                .world
                .is_block_tick_scheduled(args.position, args.block)
        {
            let phase = sculk_sensor::sculk_sensor_phase(args.block, args.state_id);
            let reset = sculk_sensor::with_phase(args.state_id, phase, 0);
            if reset != args.state_id {
                args.world.set_block_state_if(
                    args.position,
                    reset,
                    BlockFlags::NOTIFY_LISTENERS | BlockFlags::FORCE_STATE,
                    |old| old == args.state_id,
                );
            }
        }
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        if args.block.base_id() == BlockId::CALIBRATED_SCULK_SENSOR {
            let props = CalibratedSculkSensorLikeProperties::from_state_id(args.state.id);
            if args.direction == sculk_sensor::horizontal_facing_to_dir(props.facing) {
                0
            } else {
                props.power
            }
        } else {
            SculkSensorLikeProperties::from_state_id(args.state.id).power
        }
    }

    fn get_strong_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        // Vanilla SculkSensorBlock.getDirectSignal: Direction.UP ? getSignal(...) : 0
        if args.direction == BlockDirection::Up {
            self.get_weak_redstone_power(args)
        } else {
            0
        }
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        // Vanilla reads the frequency only while the sensor is active.
        if sculk_sensor::sculk_sensor_phase(args.block, args.state.id) != SculkSensorPhase::Active {
            return Some(0);
        }

        let be = args.world.get_block_entity(args.position)?;
        let frequency = if let Some(sensor) = be.as_any().downcast_ref::<SculkSensorBlockEntity>() {
            &sensor.last_vibration_frequency
        } else {
            &be.as_any()
                .downcast_ref::<CalibratedSculkSensorBlockEntity>()?
                .last_vibration_frequency
        };
        Some(frequency.load(Ordering::Relaxed).clamp(0, 15) as u8)
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let world = args.world;
        let pos = args.position;
        let state = world.get_block_state_id(pos);
        if state.to_block() != args.block {
            return;
        }
        let next = match sculk_sensor::sculk_sensor_phase(args.block, state) {
            SculkSensorPhase::Active => SculkSensorPhase::Cooldown,
            SculkSensorPhase::Cooldown => SculkSensorPhase::Inactive,
            SculkSensorPhase::Inactive => return,
        };
        let updated = sculk_sensor::with_phase(state, next, 0);
        let original = world.get_live_block_entity(pos);
        if world
            .set_block_state_if(pos, updated, BlockFlags::NOTIFY_ALL, |old| old == state)
            .is_none()
        {
            return;
        }
        let current = world.get_block_state_id(pos);
        if current.to_block() != args.block
            || sculk_sensor::sculk_sensor_phase(args.block, current) != next
        {
            return;
        }
        if next == SculkSensorPhase::Cooldown {
            world.schedule_block_tick(args.block, *pos, COOLDOWN_TICKS, TickPriority::Normal);
            sculk_sensor::update_neighbors(world, pos, args.block);
            return;
        }
        if original.is_some_and(|entity| {
            !world
                .get_live_block_entity(pos)
                .is_some_and(|live| Arc::ptr_eq(&entity, &live))
        }) {
            return;
        }
        if !world.get_block_state(pos).is_waterlogged() {
            sculk_sensor::click(world, pos, false);
        }
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        if sculk_sensor::sculk_sensor_phase(args.block, args.old_state_id)
            == SculkSensorPhase::Active
        {
            sculk_sensor::update_neighbors(args.world, args.position, args.block);
        }
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_core::world::World;
    use puffkin_data::Block;
    use puffkin_data::block_properties::HorizontalFacing;
    use puffkin_util::math::position::BlockPos;

    #[test]
    fn sculk_sensor_strong_power_only_directed_downwards() {
        let block = &Block::SCULK_SENSOR;
        let mut props = SculkSensorLikeProperties::default(block);
        props.sculk_sensor_phase = SculkSensorPhase::Active;
        props.power = 12;
        let state = BlockState::from_id(props.to_state_id(block));
        let pos = BlockPos::new(0, 64, 0);

        // SAFETY: World is never dereferenced by get_strong_redstone_power or get_weak_redstone_power.
        let dummy_world: &World = unsafe { std::ptr::NonNull::dangling().as_ref() };

        let sensor = SculkSensorBlock;
        for dir in BlockDirection::all() {
            let strong = sensor.get_strong_redstone_power(GetRedstonePowerArgs {
                world: dummy_world,
                block,
                state,
                position: &pos,
                direction: dir,
            });
            if dir == BlockDirection::Up {
                assert_eq!(
                    strong, 12,
                    "Sculk sensor must emit strong power downwards (querying with Up)"
                );
            } else {
                assert_eq!(
                    strong, 0,
                    "Sculk sensor must not emit strong power in other directions"
                );
            }
        }
    }

    #[test]
    fn calibrated_sculk_sensor_directional_signal_excludes_input_face() {
        let block = &Block::CALIBRATED_SCULK_SENSOR;
        let mut props = CalibratedSculkSensorLikeProperties::default(block);
        props.sculk_sensor_phase = SculkSensorPhase::Active;
        props.power = 15;
        props.facing = HorizontalFacing::North;
        let state = BlockState::from_id(props.to_state_id(block));
        let pos = BlockPos::new(0, 64, 0);

        // SAFETY: World is never dereferenced by get_strong_redstone_power or get_weak_redstone_power.
        let dummy_world: &World = unsafe { std::ptr::NonNull::dangling().as_ref() };

        let sensor = SculkSensorBlock;
        // North is the calibration input face, so querying towards North must yield 0
        let north_power = sensor.get_weak_redstone_power(GetRedstonePowerArgs {
            world: dummy_world,
            block,
            state,
            position: &pos,
            direction: BlockDirection::North,
        });
        assert_eq!(
            north_power, 0,
            "Calibrated sculk sensor must not emit power back towards its input face"
        );

        // Other faces should receive the power
        let south_power = sensor.get_weak_redstone_power(GetRedstonePowerArgs {
            world: dummy_world,
            block,
            state,
            position: &pos,
            direction: BlockDirection::South,
        });
        assert_eq!(south_power, 15);
    }
}
