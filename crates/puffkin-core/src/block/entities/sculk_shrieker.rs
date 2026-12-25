use super::BlockEntity;
use crate::block::common::sculk_shrieker;
use crate::block::entities::BlockEntityChanges;
use crate::world::{
    World,
    game_event::{GameEventContext, GameEventListener},
    vibration::{
        VibrationData, VibrationInfo, is_occluded, is_valid_vibration, tick_block_listener,
    },
};
use puffkin_data::{
    BlockStateId, block_properties::SculkShriekerLikeProperties, game_event::GameEvent, tag,
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use std::sync::{Arc, Mutex};

const LISTENER_RADIUS: i32 = 8;

pub struct SculkShriekerBlockEntity {
    pub position: BlockPos,
    pub warning_level: Mutex<i32>,
    vibration: Mutex<VibrationData>,
    changes: BlockEntityChanges,
}

impl BlockEntity for SculkShriekerBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &puffkin_nbt::compound::NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let warning_level = nbt.get_int("warning_level").unwrap_or(0);
        Self {
            position,
            warning_level: Mutex::new(warning_level),
            changes: BlockEntityChanges::new(),
            vibration: Mutex::new(
                nbt.get_compound("listener")
                    .map(VibrationData::read_nbt)
                    .unwrap_or_default(),
            ),
        }
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        if let Ok(warning_level) = self.warning_level.lock() {
            nbt.put_int("warning_level", *warning_level);
        }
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
        nbt.put_int("warning_level", *self.warning_level.try_lock().ok()?);
        Some(nbt)
    }

    fn pre_remove_side_effects(&self, world: &Arc<World>, state: BlockStateId) {
        let props = SculkShriekerLikeProperties::from_state_id(state);
        if props.shrieking && props.can_summon {
            let warning_level = *self
                .warning_level
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sculk_shrieker::respond(world, &self.position, warning_level);
        }
    }

    fn game_event_listener(&self) -> Option<&dyn GameEventListener> {
        Some(self)
    }

    fn changes(&self) -> Option<&BlockEntityChanges> {
        Some(&self.changes)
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
                let source = event.source_entity(world);
                let owner = source
                    .as_ref()
                    .filter(|entity| entity.get_projectile_owner().is_some())
                    .and_then(|entity| entity.get_owner_entity())
                    .or_else(|| {
                        event
                            .projectile_owner
                            .and_then(|id| world.get_entity_by_uuid(id))
                    });
                if let Some(responsible) = owner.or(source)
                    && let Some(player) = sculk_shrieker::player_from_source(&responsible)
                    && world
                        .get_live_block_entity(&self.position)
                        .is_some_and(|be| {
                            be.as_any()
                                .downcast_ref::<Self>()
                                .is_some_and(|current| std::ptr::eq(current, self))
                        })
                {
                    sculk_shrieker::try_shriek(world, &self.position, &player);
                }
            },
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl SculkShriekerBlockEntity {
    pub const ID: &'static str = "minecraft:sculk_shrieker";
    #[must_use]
    pub const fn new(position: BlockPos) -> Self {
        Self {
            position,
            warning_level: Mutex::new(0),
            changes: BlockEntityChanges::new(),
            vibration: Mutex::new(VibrationData {
                current: None,
                candidate: None,
                delay: 0,
                reload_particle: false,
            }),
        }
    }
}

impl GameEventListener for SculkShriekerBlockEntity {
    fn listener_position(&self) -> Vector3<f64> {
        self.position.to_centered_f64()
    }

    fn listener_radius(&self) -> i32 {
        LISTENER_RADIUS
    }

    fn handle_game_event(
        &self,
        world: &World,
        event: GameEvent,
        context: &GameEventContext<'_>,
        source_position: Vector3<f64>,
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
        let Some(source) = context.source_entity else {
            return false;
        };
        if !is_valid_vibration(
            event,
            context,
            &tag::GameEvent::MINECRAFT_SHRIEKER_CAN_LISTEN,
            false,
        ) || SculkShriekerLikeProperties::from_state_id(world.get_block_state_id(&self.position))
            .shrieking
            || context
                .captured_source
                .as_ref()
                .map_or_else(
                    || sculk_shrieker::try_get_player(world, source),
                    sculk_shrieker::player_from_source,
                )
                .is_none()
            || is_occluded(world, source_position, self.listener_position())
        {
            return false;
        }
        let info =
            VibrationInfo::from_context(event, source_position, self.listener_position(), context);
        let time = world.get_world_age();
        let mut data = self
            .vibration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if data.current.is_some() {
            return false;
        }
        data.offer(info, time);
        self.changes.mark_unsaved();
        true
    }
}
