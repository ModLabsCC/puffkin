use super::BlockEntity;
use crate::block::common::sculk_sensor;
use crate::block::entities::BlockEntityChanges;
use crate::{
    entity::EntityBase,
    world::{
        World,
        game_event::{GameEventContext, GameEventListener, redstone_strength_for_distance},
        vibration::{
            VibrationData, VibrationInfo, is_occluded, is_valid_vibration, tick_block_listener,
        },
    },
};
use puffkin_data::{BlockId, game_event::GameEvent, tag};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicI32, Ordering},
};

pub type SculkSensorBlockEntity = Sensor<false>;

pub struct Sensor<const CALIBRATED: bool> {
    pub position: BlockPos,
    pub last_vibration_frequency: AtomicI32,
    pub vibration: Mutex<VibrationData>,
    changes: BlockEntityChanges,
}

impl<const CALIBRATED: bool> Sensor<CALIBRATED> {
    pub const ID: &'static str = if CALIBRATED {
        "minecraft:calibrated_sculk_sensor"
    } else {
        "minecraft:sculk_sensor"
    };
    const LISTENER_RANGE: i32 = if CALIBRATED { 16 } else { 8 };

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self {
            position,
            last_vibration_frequency: AtomicI32::new(0),
            vibration: Mutex::default(),
            changes: BlockEntityChanges::new(),
        }
    }

    fn accepts(&self, world: &World, event: GameEvent, origin: BlockPos) -> bool {
        if origin == self.position
            && matches!(event, GameEvent::BlockPlace | GameEvent::BlockDestroy)
        {
            return false;
        }
        let state = world.get_block_state_id(&self.position);
        let expected = if CALIBRATED {
            BlockId::CALIBRATED_SCULK_SENSOR
        } else {
            BlockId::SCULK_SENSOR
        };
        state.to_block().id == expected
            && sculk_sensor::can_receive(world, &self.position, state, event.vibration_frequency())
    }

    pub fn step(&self, world: &World, entity: &dyn EntityBase) {
        if self.accepts(world, GameEvent::Step, self.position) {
            let context = GameEventContext::new(Some(entity), None);
            self.schedule(
                world,
                GameEvent::Step,
                &context,
                entity.get_entity().pos.load(),
                true,
            );
        }
    }

    fn schedule(
        &self,
        world: &World,
        event: GameEvent,
        context: &GameEventContext<'_>,
        pos: Vector3<f64>,
        forced: bool,
    ) -> bool {
        let info = VibrationInfo::from_context(event, pos, self.listener_position(), context);
        let time = world.get_world_age();
        let mut data = self
            .vibration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !forced && data.current.is_some() {
            return false;
        }
        data.offer(info, time);
        self.changes.mark_unsaved();
        true
    }
}

impl<const CALIBRATED: bool> GameEventListener for Sensor<CALIBRATED> {
    fn listener_position(&self) -> Vector3<f64> {
        self.position.to_centered_f64()
    }
    fn listener_radius(&self) -> i32 {
        Self::LISTENER_RANGE
    }

    fn handle_game_event(
        &self,
        world: &World,
        event: GameEvent,
        context: &GameEventContext<'_>,
        pos: Vector3<f64>,
    ) -> bool {
        if self
            .vibration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .current
            .is_some()
        {
            return false;
        }
        is_valid_vibration(event, context, &tag::GameEvent::MINECRAFT_VIBRATIONS, true)
            && self.accepts(world, event, BlockPos::floored_v(pos))
            && !is_occluded(world, pos, self.listener_position())
            && self.schedule(world, event, context, pos, false)
    }
}

impl<const CALIBRATED: bool> BlockEntity for Sensor<CALIBRATED> {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }
    fn get_position(&self) -> BlockPos {
        self.position
    }
    fn game_event_listener(&self) -> Option<&dyn GameEventListener> {
        Some(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn changes(&self) -> Option<&BlockEntityChanges> {
        Some(&self.changes)
    }
    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self {
        let mut vibration = nbt
            .get_compound("listener")
            .map(VibrationData::read_nbt)
            .unwrap_or_default();
        // Other listeners can persist registered events that have no sensor frequency.
        let supported =
            |event: &VibrationInfo| (1..=15).contains(&event.event.vibration_frequency());
        vibration.current = vibration.current.filter(supported);
        vibration.candidate = vibration.candidate.filter(|(event, _)| supported(event));
        Self {
            last_vibration_frequency: AtomicI32::new(
                nbt.get_int("last_vibration_frequency").unwrap_or(0),
            ),
            vibration: Mutex::new(vibration),
            ..Self::new(position)
        }
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_int(
            "last_vibration_frequency",
            self.last_vibration_frequency.load(Ordering::Relaxed),
        );
        nbt.put_compound(
            "listener",
            self.vibration
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .write_nbt(),
        );
    }
    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        nbt.put_int(
            "last_vibration_frequency",
            self.last_vibration_frequency.load(Ordering::Relaxed),
        );
        Some(nbt)
    }
    fn is_ticking(&self) -> bool {
        true
    }

    fn tick(&self, world: &Arc<World>) {
        tick_block_listener(
            world,
            self.position,
            &self.vibration,
            &self.changes,
            |event| {
                // A saved listener can be moved far from its original source.
                let distance = (self.position.to_f64() - BlockPos::floored_v(event.pos).to_f64())
                    .length() as f32;
                let power = redstone_strength_for_distance(distance, Self::LISTENER_RANGE);
                let source = event.source_entity(world);
                sculk_sensor::activate(
                    world,
                    self,
                    power,
                    event.event.vibration_frequency(),
                    source.as_ref(),
                );
            },
        );
    }
}
