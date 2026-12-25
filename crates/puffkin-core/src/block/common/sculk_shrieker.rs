//! Sculk shrieker rules that the block entity shares with the block.

use crate::block::entities::sculk_shrieker::SculkShriekerBlockEntity;
use crate::entity::EntityBase;
use crate::entity::mob::spawn::EntitySpawnReason;
use crate::entity::mob::warden::WardenEntity;
use crate::entity::mob::warden_spawn_tracker::{MAX_WARNING_LEVEL, WardenSpawnTracker};
use crate::entity::player::Player;
use crate::entity::spawn_util::{SpawnStrategy, try_spawn_mob};
use crate::world::World;
use crate::world::game_event::GameEventContext;
use puffkin_data::{
    BlockId,
    block_properties::SculkShriekerLikeProperties,
    entity::EntityType,
    game_event::GameEvent,
    sound::{Sound, SoundCategory},
    world::WorldEvent,
};
use puffkin_util::Difficulty;
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::TickPriority;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub const WARNING_SOUND_RADIUS: i32 = 10;

pub const WARDEN_SPAWN_ATTEMPTS: i32 = 20;

pub const WARDEN_SPAWN_RANGE_XZ: i32 = 5;

pub const WARDEN_SPAWN_RANGE_Y: i32 = 6;

pub const DARKNESS_RADIUS: f64 = 40.0;

pub const SHRIEKING_TICKS: u8 = 90;

pub fn player_from_source(source: &Arc<dyn EntityBase>) -> Option<Arc<Player>> {
    if let Ok(player) = Arc::downcast::<Player>(source.clone()) {
        return Some(player);
    }
    if let Some(controller) = source.get_controlling_passenger()
        && let Ok(player) = Arc::downcast::<Player>(controller)
    {
        return Some(player);
    }
    if (source.get_projectile_owner().is_some()
        || source.get_entity().entity_type == &EntityType::ITEM)
        && let Some(owner) = source.get_owner_entity()
        && let Ok(player) = Arc::downcast::<Player>(owner)
    {
        return Some(player);
    }
    Arc::downcast::<Player>(crate::world::vibration::last_damaging_entity(source)?).ok()
}

pub fn try_get_player(world: &World, entity: &dyn EntityBase) -> Option<Arc<Player>> {
    if let Some(source) = GameEventContext::new(Some(entity), None).captured_source {
        return player_from_source(&source);
    }
    if let Some(player) = world.get_player_by_id(entity.get_entity().entity_id) {
        return Some(player);
    }
    if let Some(controller) = entity.get_controlling_passenger()
        && let Some(player) = world.get_player_by_id(controller.get_entity().entity_id)
    {
        return Some(player);
    }
    if entity.get_projectile_owner().is_some()
        || entity.get_entity().entity_type == &EntityType::ITEM
    {
        let owner = entity.get_owner_entity()?;
        return world.get_player_by_id(owner.get_entity().entity_id);
    }
    None
}

pub fn with_shrieker<R>(
    world: &World,
    pos: &BlockPos,
    f: impl FnOnce(&SculkShriekerBlockEntity) -> R,
) -> Option<R> {
    let entity = world.get_block_entity(pos)?;
    entity
        .as_any()
        .downcast_ref::<SculkShriekerBlockEntity>()
        .map(f)
}

pub fn can_respond(world: &World, can_summon: bool) -> bool {
    let level_info = world.level_info.load();
    can_summon
        && level_info.difficulty != Difficulty::Peaceful
        && level_info.game_rules.spawn_wardens
}

pub fn try_shriek(world: &Arc<World>, pos: &BlockPos, player: &Arc<Player>) {
    let block = world.get_block(pos);
    if block.id != BlockId::SCULK_SHRIEKER {
        return;
    }
    let state = world.get_block_state(pos);
    let mut props = SculkShriekerLikeProperties::from_state_id(state.id);
    if props.shrieking {
        return;
    }

    let can_respond = can_respond(world, props.can_summon);
    let warning_level = with_shrieker(world, pos, |shrieker| {
        let warning_level = if can_respond {
            WardenSpawnTracker::try_warn(world, pos, player)
        } else {
            Some(0)
        };
        *shrieker
            .warning_level
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = warning_level.unwrap_or(0);
        warning_level
    })
    .flatten();
    if warning_level.is_none() {
        return;
    }

    props.shrieking = true;
    world.set_block_state(pos, props.to_state_id(block), BlockFlags::NOTIFY_LISTENERS);
    world.schedule_block_tick(block, *pos, SHRIEKING_TICKS, TickPriority::Normal);
    world.sync_world_event(WorldEvent::ParticlesSculkShriek, *pos, 0);
    world.emit_game_event_with_context(
        GameEvent::Shriek.name(),
        pos.to_centered_f64(),
        &GameEventContext::new(Some(player.as_ref()), None),
    );
}

pub fn respond(world: &Arc<World>, pos: &BlockPos, warning_level: i32) {
    if !can_respond(world, true) || warning_level <= 0 {
        return;
    }

    if !try_summon_warden(world, pos, warning_level) {
        play_warden_reply_sound(world, pos, warning_level);
    }
    WardenEntity::apply_darkness_around(world, pos.to_centered_f64(), None, DARKNESS_RADIUS);
}

pub fn try_summon_warden(world: &Arc<World>, pos: &BlockPos, warning_level: i32) -> bool {
    if warning_level < MAX_WARNING_LEVEL {
        return false;
    }
    try_spawn_mob(
        &EntityType::WARDEN,
        WardenEntity::new,
        EntitySpawnReason::Triggered,
        world,
        pos,
        WARDEN_SPAWN_ATTEMPTS,
        WARDEN_SPAWN_RANGE_XZ,
        WARDEN_SPAWN_RANGE_Y,
        SpawnStrategy::OnTopOfCollider,
        false,
    )
    .is_some()
}

pub fn play_warden_reply_sound(world: &World, pos: &BlockPos, warning_level: i32) {
    let sound = match warning_level {
        1 => Sound::EntityWardenNearbyClose,
        2 => Sound::EntityWardenNearbyCloser,
        3 => Sound::EntityWardenNearbyClosest,
        4 => Sound::EntityWardenListeningAngry,
        _ => return,
    };
    let radius = WARNING_SOUND_RADIUS;
    let random = world.random();
    let sound_pos = pos.add(
        random.next_inbetween_i32(-radius, radius),
        random.next_inbetween_i32(-radius, radius),
        random.next_inbetween_i32(-radius, radius),
    );
    world.play_sound_fine(sound, SoundCategory::Hostile, &sound_pos.to_f64(), 5.0, 1.0);
}
