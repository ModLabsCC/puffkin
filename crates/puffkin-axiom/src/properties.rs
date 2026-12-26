//! Time, weather and what the client's world properties window shows.

use std::sync::{Arc, PoisonError};

use puffkin_core::{server::Server, world::World};
use puffkin_data::game_rules::{GameRule, GameRuleValue};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError, WritingError},
};

use crate::{
    Axiom,
    context::Context,
    permission::Permission,
    player::MAX_NAME_LENGTH,
    wire::{read_length, write_bytes},
};

const DAY: i64 = 24_000;

const TIME: &str = "axiom:time";
const PAUSE_WEATHER: &str = "axiom:pause_weather";
const WEATHER_TYPE: &str = "axiom:weather_type";

/// `WorldPropertyDataType`.
const TYPE_BOOLEAN: i32 = 0;
const TYPE_INTEGER: i32 = 1;

/// `WorldPropertyWidgetType`.
const WIDGET_CHECKBOX: i32 = 0;
const WIDGET_TIME: i32 = 3;
const WIDGET_BUTTONS: i32 = 5;

/// Vanilla `ServerLevel.RAIN_DELAY`, `RAIN_DURATION` and `THUNDER_DURATION`.
const RAIN_DELAY: (i32, i32) = (12_000, 180_000);
const RAIN_DURATION: (i32, i32) = (12_000, 24_000);
const THUNDER_DURATION: (i32, i32) = (3_600, 15_600);

fn is_weather_paused(world: &World) -> bool {
    !world.level_info.load().game_rules.advance_weather
}

pub fn set_time(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?;
    let time = reader.get_option(NetworkReadExt::get_i32_be)?;
    let freeze = reader.get_option(NetworkReadExt::get_bool)?;
    let world = context.player.world();
    if !context.may(Permission::WorldTime) || !context.may_modify(&world, &name) {
        // The client already shows the time it asked for.
        context.player.send_time(&world);
        return Ok(());
    }
    if let Some(time) = time {
        // Bukkit's `World.setTime`: forward to that time of the day.
        let now = world.get_time_of_day();
        world.set_time_of_day(now + (i64::from(time) - now).rem_euclid(DAY));
    }
    if let Some(freeze) = freeze {
        world.set_game_rule(&GameRule::AdvanceTime, GameRuleValue::Bool(!freeze));
    }
    Ok(())
}

pub fn set_property(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let property = reader.get_str_bounded(MAX_NAME_LENGTH)?;
    let data_type = reader.get_var_int()?.0;
    let length = read_length(reader, reader.len())?;
    let mut value = reader.read_slice_borrowed(length)?;
    let update = reader.get_var_int()?;

    let world = context.player.world();
    if context.may(Permission::WorldProperty) && context.may_modify(&world, world.world_key()) {
        match (property.as_ref(), data_type) {
            (PAUSE_WEATHER, TYPE_BOOLEAN) => {
                let paused = value.get_bool()?;
                world.set_game_rule(&GameRule::AdvanceWeather, GameRuleValue::Bool(!paused));
            }
            (WEATHER_TYPE, TYPE_INTEGER) => set_weather(&world, value.get_var_int()?.0),
            _ => {}
        }
    }
    context.send("axiom:ack_world_properties", |data| {
        data.write_var_int(&update)
    });
    Ok(())
}

/// Clear, rain or thunder, for as long as `/weather` would choose.
fn set_weather(world: &World, button: i32) {
    let random = world.random();
    let sample = |(min, max)| random.next_inbetween_i32(min, max);
    let mut weather = world.weather.lock().unwrap_or_else(PoisonError::into_inner);
    match button {
        0 => weather.set_weather_parameters(world, sample(RAIN_DELAY), 0, false, false),
        1 => weather.set_weather_parameters(world, 0, sample(RAIN_DURATION), true, false),
        2 => weather.set_weather_parameters(world, 0, sample(THUNDER_DURATION), true, true),
        _ => {}
    }
}

/// `ServerWorldPropertiesRegistry.registerFor`: the categories with their properties.
pub fn send_all(context: Context, world: &World) {
    let paused = is_weather_paused(world);
    context.send("axiom:register_world_properties", |data| {
        data.write_var_int(&VarInt(2))?;

        write_name(data, "time")?;
        data.write_var_int(&VarInt(1))?;
        data.write_string(TIME)?;
        write_name(data, "time")?;
        data.write_var_int(&VarInt(WIDGET_TIME))?;
        write_bytes(data, &[0])?;

        write_name(data, "weather")?;
        data.write_var_int(&VarInt(2))?;
        data.write_string(PAUSE_WEATHER)?;
        write_name(data, "pause_weather")?;
        data.write_var_int(&VarInt(WIDGET_CHECKBOX))?;
        write_bytes(data, &[u8::from(paused)])?;

        data.write_string(WEATHER_TYPE)?;
        write_name(data, "clear_weather")?;
        data.write_var_int(&VarInt(WIDGET_BUTTONS))?;
        data.write_var_int(&VarInt(2))?;
        data.write_string(&translation("rain_weather"))?;
        data.write_string(&translation("thunder_weather"))?;
        write_bytes(data, &[0])
    });
}

fn translation(key: &str) -> String {
    format!("axiom.editorui.window.world_properties.{key}")
}

/// A name the client translates.
fn write_name(data: &mut Vec<u8>, key: &str) -> Result<(), WritingError> {
    data.write_string(&translation(key))?;
    data.write_bool(true)
}

/// Tells the clients when someone else pauses the weather, for example with a command.
pub fn sync(axiom: &Axiom, server: &Arc<Server>, world: &World) {
    let paused = is_weather_paused(world);
    let known = axiom.with_world(world, |state| state.weather_paused.replace(paused));
    if known.is_none_or(|known| known == paused) {
        return;
    }
    axiom.for_each_user(server, world, |context| {
        context.send("axiom:set_world_property", |data| {
            data.write_string(PAUSE_WEATHER)?;
            data.write_var_int(&VarInt(TYPE_BOOLEAN))?;
            write_bytes(data, &[u8::from(paused)])
        });
    });
}
