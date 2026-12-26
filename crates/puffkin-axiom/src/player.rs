//! What players change about themselves.

use std::sync::atomic::Ordering;

use puffkin_protocol::{
    java::client::play::{CGameEvent, GameEvent},
    ser::{NetworkReadExt, ReadingError},
};
use puffkin_util::{GameMode, math::vector3::Vector3};

use crate::{context::Context, permission::Permission};

/// The longest name of a world or registry entry.
pub const MAX_NAME_LENGTH: usize = 32_767;

pub fn set_gamemode(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let (gamemode, permission) = match reader.get_u8()? {
        1 => (GameMode::Creative, Permission::PlayerGamemodeCreative),
        2 => (GameMode::Adventure, Permission::PlayerGamemodeAdventure),
        3 => (GameMode::Spectator, Permission::PlayerGamemodeSpectator),
        _ => (GameMode::Survival, Permission::PlayerGamemodeSurvival),
    };
    let player = context.player;
    if context.is_active() && context.may(permission) {
        player.set_gamemode(gamemode);
    }
    // The client already switched, so it has to switch back if it wasn't allowed to.
    let actual = player.gamemode.load();
    if actual != gamemode {
        player.try_send_client_packet(&CGameEvent::new(
            GameEvent::ChangeGameMode,
            f32::from(actual as u8),
        ));
        player.send_abilities_update();
    }
    Ok(())
}

pub fn set_fly_speed(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let speed = reader.get_f32_be()?;
    if context.may(Permission::PlayerSpeed) && speed.is_finite() {
        context.player.set_fly_speed(speed.clamp(-1.0, 1.0));
    } else {
        context.player.send_abilities_update();
    }
    Ok(())
}

/// While this is on, the player doesn't press pressure plates, trample farmland and the like.
pub fn set_no_physical_trigger(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let ignores = reader.get_bool()?;
    let allowed = context.may(Permission::PlayerSetNoPhysicalTrigger);
    context
        .player
        .ignores_block_triggers
        .store(ignores && allowed, Ordering::Relaxed);
    Ok(())
}

pub fn teleport(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?;
    let position = Vector3::new(
        reader.get_f64_be()?,
        reader.get_f64_be()?,
        reader.get_f64_be()?,
    );
    let yaw = reader.get_f32_be()?;
    let pitch = reader.get_f32_be()?;
    let finite = [position.x, position.y, position.z]
        .iter()
        .all(|coordinate| coordinate.is_finite())
        && yaw.is_finite()
        && pitch.is_finite();
    if !finite || !context.may(Permission::PlayerTeleport) {
        return Ok(());
    }
    let player = context.player;
    if player.world().world_key() == &*name {
        player.request_teleport(position, yaw, pitch);
        return Ok(());
    }
    if !context.axiom.config.allow_teleport_between_worlds {
        return Ok(());
    }
    let worlds = context.server.worlds.load();
    if let Some(world) = worlds.iter().find(|world| world.world_key() == &*name) {
        let world = world.clone();
        let player = player.clone();
        context.server.spawn_task(async move {
            player
                .teleport_world(world, position, Some(yaw), Some(pitch))
                .await;
        });
    }
    Ok(())
}
