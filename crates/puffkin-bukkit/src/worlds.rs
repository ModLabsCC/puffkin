//! The worlds: their settings, borders, rays through them, and what happens at a place.

use std::{
    num::NonZeroI32,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering},
};

use puffkin_core::{
    entity::player::Player,
    world::{
        World,
        border::Worldborder,
        explosion::{Explosion, ExplosionInteraction},
        game_event::GameEventContext,
    },
};
use puffkin_data::{
    entity::MobCategory,
    game_rules::{GameRule, GameRuleValue},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{
    Difficulty,
    math::{boundingbox::BoundingBox, position::BlockPos, vector2::Vector2, vector3::Vector3},
};
use puffkin_world::{
    clip::{ClipBlock, ClipContext, ClipFluid},
    level::SyncChunk,
};
use soulshale_abi::{
    self as abi, Aabb, Key, Location, Str, Uuid, Value, Vec3, WorldHandle,
    players::{ParticleSpec, SoundSpec},
    worlds::{
        BorderInfo, Broadcast, ExplosionSpec, RayHit, RaySpec, WeatherInfo, WorldInfo, box_hit,
        collide_flag, data_scope, explode_flag, lightning_flag, query_limits, ray_hit,
        raytrace_flag, spawn_flag, weather, world_flag, world_prop,
    },
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{
    convert,
    effects::{self, Particles},
    server::{GameServer, environment},
    values,
    world::WorldView,
};

/// Where Paper keeps plugins' data in what it saves.
const PLUGIN_DATA: &str = "BukkitValues";

const DIFFICULTIES: [Difficulty; 4] = [
    Difficulty::Peaceful,
    Difficulty::Easy,
    Difficulty::Normal,
    Difficulty::Hard,
];

fn game_rule(name: &str) -> Result<&'static GameRule> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    GameRule::all()
        .iter()
        .find(|rule| rule.to_string() == name)
        .ok_or_else(|| Error::not_found("no such game rule"))
}

/// The interface numbers the categories like the game, without the one that doesn't spawn.
fn spawn_category(category: u32) -> Result<&'static MobCategory> {
    MobCategory::SPAWNING_CATEGORIES
        .get(category as usize)
        .copied()
        .filter(|category| **category != MobCategory::MISC)
        .ok_or_else(|| Error::invalid("no such spawn category"))
}

/// The players an effect at `pos` is sent to, `range` away when the plugin names no range.
fn listeners(world: &World, pos: Vec3, to: &Broadcast, range: f64) -> Vec<Arc<Player>> {
    let pos = convert::vector(pos);
    let range = if to.range > 0.0 { to.range } else { range };
    let except = convert::uuid(to.except);
    let hears = |player: &&Arc<Player>| {
        player.gameprofile.id != except
            && player.position().squared_distance_to_vec(&pos) < range * range
    };
    world.players.load().iter().filter(hears).cloned().collect()
}

fn queried(area: Aabb) -> Result<BoundingBox> {
    let area = BoundingBox::new(convert::vector(area.min), convert::vector(area.max));
    let size = area.max - area.min;
    let longest = f64::from(query_limits::MAX_EXTENT);
    if [size.x, size.y, size.z].iter().all(|side| *side <= longest) {
        Ok(area)
    } else {
        Err(Error::invalid("the box is too large"))
    }
}

impl WorldView {
    fn border(&self) -> MutexGuard<'_, Worldborder> {
        self.world
            .worldborder
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn loaded_chunk(&self, x: i32, z: i32) -> Result<SyncChunk> {
        self.world
            .level
            .loaded_chunks
            .get(&Vector2::new(x, z))
            .map(|chunk| chunk.clone())
            .ok_or_else(|| Error::not_found("the chunk is not loaded"))
    }
}

impl api::WorldsGlobal for GameServer {
    fn list(&self, _: &Caller<'_>, out: &mut dyn FnMut(&WorldHandle)) -> Result<()> {
        for world in self.server.worlds.load().iter() {
            out(&self.handle(world));
        }
        Ok(())
    }

    fn info(
        &self,
        _: &Caller<'_>,
        world: WorldHandle,
        out: &mut dyn FnMut(&WorldInfo),
    ) -> Result<()> {
        let info = self.world(world)?;
        let extra = self.is_extra(&info);
        let dimension = self.dimension(&info);
        let folder = if extra {
            info.get_world_name().to_owned()
        } else {
            self.server.basic_config.default_level_name.clone()
        };
        let chunks = convert::dimension_folder(&info.level);
        out(&WorldInfo {
            size: convert::size_of::<WorldInfo>(),
            world,
            environment: environment(&info.dimension),
            flags: world_flag::LOADED
                | if extra { world_flag::EXTRA } else { 0 }
                | if info.is_flat() { world_flag::FLAT } else { 0 },
            seed: info.level.seed.0.cast_signed(),
            dimension: Str::new(&dimension),
            folder: Str::new(&folder),
            min_y: info.dimension.min_y,
            height: info.dimension.height.unsigned_abs(),
            dimension_type: Str::new(info.dimension.minecraft_name),
            dimension_dir: Str::new(&chunks),
            uid: convert::abi_uuid(info.uuid),
        });
        Ok(())
    }

    fn find(&self, _: &Caller<'_>, name: &str) -> Result<WorldHandle> {
        self.server
            .worlds
            .load()
            .iter()
            .find(|world| self.dimension(world) == name || world.get_world_name() == name)
            .map(|world| self.handle(world))
            .ok_or_else(|| Error::not_found("no such world"))
    }

    fn time(&self, _: &Caller<'_>, world: WorldHandle) -> Result<i64> {
        Ok(self.world(world)?.get_time_of_day())
    }

    fn set_time(&self, _: &Caller<'_>, world: WorldHandle, time: i64) -> Result<()> {
        let world = self.world(world)?;
        world.set_time_of_day(time);
        world.force_game_time_synchronization(&self.server);
        Ok(())
    }

    fn weather(&self, _: &Caller<'_>, world: WorldHandle) -> Result<WeatherInfo> {
        let world = self.world(world)?;
        let now = world.weather.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(WeatherInfo {
            size: convert::size_of::<WeatherInfo>(),
            weather: match (now.raining, now.thundering) {
                (true, true) => weather::THUNDER,
                (true, false) => weather::RAIN,
                _ => weather::CLEAR,
            },
            rain_time: now.rain_time,
            thunder_time: now.thunder_time,
            clear_time: now.clear_weather_time,
            raining: now.raining.into(),
            thundering: now.thundering.into(),
        })
    }

    fn set_weather(
        &self,
        _: &Caller<'_>,
        world: WorldHandle,
        weather: u32,
        duration_ticks: i32,
    ) -> Result<()> {
        let world = self.world(world)?;
        let (rain, thunder) = match weather {
            weather::CLEAR => (false, false),
            weather::RAIN => (true, false),
            weather::THUNDER => (true, true),
            _ => return Err(Error::invalid("no such weather")),
        };
        let mut now = world.weather.lock().unwrap_or_else(PoisonError::into_inner);
        let (clear, wet) = if rain {
            (0, duration_ticks)
        } else {
            (duration_ticks, 0)
        };
        now.set_weather_parameters(&world, clear, wet, rain, thunder);
        Ok(())
    }

    fn view_distance(&self, _: &Caller<'_>, world: WorldHandle) -> Result<i32> {
        self.world(world)?;
        let java = &self.server.advanced_config.networking.java;
        Ok(NonZeroI32::from(java.view_distance).get())
    }

    fn simulation_distance(&self, _: &Caller<'_>, world: WorldHandle) -> Result<i32> {
        self.world(world)?;
        let java = &self.server.advanced_config.networking.java;
        Ok(NonZeroI32::from(java.simulation_distance).get())
    }

    fn game_rule(&self, _: &Caller<'_>, world: WorldHandle, rule: &str) -> Result<String> {
        Ok(self
            .world(world)?
            .get_game_rule(game_rule(rule)?)
            .to_string())
    }

    fn set_game_rule(
        &self,
        _: &Caller<'_>,
        world: WorldHandle,
        rule: &str,
        value: &str,
    ) -> Result<()> {
        let world = self.world(world)?;
        let rule = game_rule(rule)?;
        let wrong = || Error::invalid("not a value of this game rule");
        let value = match world.get_game_rule(rule) {
            GameRuleValue::Int(_) => GameRuleValue::Int(value.parse().map_err(|_| wrong())?),
            GameRuleValue::Bool(_) => GameRuleValue::Bool(value.parse().map_err(|_| wrong())?),
        };
        if world.set_game_rule(rule, value) {
            Ok(())
        } else {
            Err(wrong())
        }
    }

    fn particles(
        &self,
        _: &Caller<'_>,
        world: WorldHandle,
        particles: &ParticleSpec,
        to: &Broadcast,
    ) -> Result<()> {
        let sent = Particles::new(particles)?;
        let range = effects::particle_range(particles);
        let world = self.world(world)?;
        for player in listeners(&world, particles.pos, to, range) {
            sent.send(&player);
        }
        Ok(())
    }

    fn play_sound(
        &self,
        _: &Caller<'_>,
        world: WorldHandle,
        sound: &SoundSpec,
        to: &Broadcast,
    ) -> Result<()> {
        let packet = effects::sound(sound)?;
        let range = effects::sound_range(sound);
        let world = self.world(world)?;
        for player in listeners(&world, sound.pos, to, range) {
            player.try_send_client_packet(&packet);
        }
        Ok(())
    }
}

impl api::WorldsRead for WorldView {
    fn spawn(&self, world: WorldHandle) -> Result<Location> {
        let (pos, yaw, pitch) = self.world.get_spawn_location();
        Ok(Location {
            world,
            pos: convert::abi_vec(pos.to_f64()),
            yaw,
            pitch,
        })
    }

    fn game_time(&self, _: WorldHandle) -> Result<i64> {
        Ok(self.world.get_world_age())
    }

    fn sky_darken(&self, _: WorldHandle) -> Result<i32> {
        Ok(self.world.get_sky_darken())
    }

    fn border(&self, _: WorldHandle) -> Result<BorderInfo> {
        let border = self.border();
        Ok(BorderInfo {
            size: convert::size_of::<BorderInfo>(),
            center_x: border.center_x,
            center_z: border.center_z,
            diameter: border.size,
            target: border.lerp_target(),
            lerp_ticks: border.lerp_time(),
            damage_per_block: border.damage_per_block,
            safe_zone: border.buffer,
            warning_blocks: border.warning_blocks,
            warning_time: border.warning_time,
        })
    }

    fn raytrace(&self, _: WorldHandle, ray: &RaySpec) -> Result<RayHit> {
        let (from, to) = (convert::vector(ray.from), convert::vector(ray.to));
        let has = |flag| ray.flags & flag != 0;
        let mut hit = RayHit {
            size: convert::size_of::<RayHit>(),
            kind: ray_hit::MISS,
            pos: ray.to,
            block: abi::BlockPos { x: 0, y: 0, z: 0 },
            face: 0,
            entity: Uuid::NIL,
        };
        let mut reach = from.squared_distance_to_vec(&to);
        if has(raytrace_flag::BLOCKS) {
            let shape = if has(raytrace_flag::OUTLINE) {
                ClipBlock::Outline
            } else {
                ClipBlock::Collider
            };
            let fluid = match (
                has(raytrace_flag::FLUIDS),
                has(raytrace_flag::SOURCE_FLUIDS),
            ) {
                (false, _) => ClipFluid::None,
                (true, false) => ClipFluid::Any,
                (true, true) => ClipFluid::SourceOnly,
            };
            let block = self.world.clip(&ClipContext::new(from, to, shape, fluid));
            if !block.is_miss {
                reach = from.squared_distance_to_vec(&block.location);
                hit.kind = ray_hit::BLOCK;
                hit.pos = convert::abi_vec(block.location);
                hit.block = convert::abi_block_pos(block.block_pos);
                hit.face = block.direction as u32;
            }
        } else if has(raytrace_flag::FLUIDS) {
            return Err(Error::unsupported());
        }
        if has(raytrace_flag::ENTITIES) {
            let ignored = convert::uuid(ray.ignore);
            let found = self
                .world
                .ray_trace_entities(from, to)
                .into_iter()
                .find(|(entity, ..)| {
                    entity.get_entity().entity_uuid != ignored
                        && entity.can_hit()
                        && !entity.is_spectator()
                });
            if let Some((entity, pos, distance)) = found
                && distance * distance <= reach
            {
                hit.kind = ray_hit::ENTITY;
                hit.pos = convert::abi_vec(pos);
                hit.entity = convert::abi_uuid(entity.get_entity().entity_uuid);
            }
        }
        Ok(hit)
    }

    fn collision_boxes(
        &self,
        _: WorldHandle,
        area: Aabb,
        flags: u32,
        out: &mut dyn FnMut(&Aabb),
    ) -> Result<()> {
        let area = queried(area)?;
        if flags & collide_flag::BORDER != 0 && !self.border().collision_shape_contains(&area) {
            return Err(Error::unsupported());
        }
        // Shapes can reach out of their block, such as a fence's
        let min = area.min_block_pos().offset(Vector3::new(-1, -1, -1));
        let max = area.max_block_pos().offset(Vector3::new(1, 1, 1));
        for pos in BlockPos::iterate(min, max) {
            let chunk = Vector2::new(pos.0.x >> 4, pos.0.z >> 4);
            if !self.world.level.is_chunk_loaded(&chunk) {
                continue;
            }
            let state = self.world.get_block_state(&pos);
            for shape in state.get_block_collision_shapes_at(&pos) {
                let shape = shape.at_pos(pos);
                if shape.intersects(&area) {
                    out(&Aabb {
                        min: convert::abi_vec(shape.min),
                        max: convert::abi_vec(shape.max),
                    });
                }
            }
        }
        Ok(())
    }

    fn box_check(&self, _: WorldHandle, area: Aabb, flags: u32) -> Result<u32> {
        let area = queried(area)?;
        let mut hit = 0;
        let outside =
            flags & collide_flag::BORDER != 0 && !self.border().collision_shape_contains(&area);
        if outside || !self.world.no_block_collision(area) {
            hit |= box_hit::COLLISION;
        }
        if self.world.contains_any_liquid(area) {
            hit |= box_hit::LIQUID;
        }
        Ok(hit)
    }

    fn spawn_limit(&self, _: WorldHandle, category: u32) -> Result<i32> {
        Ok(spawn_category(category)?.max)
    }

    fn ticks_per_spawn(&self, _: WorldHandle, category: u32) -> Result<i32> {
        /// How often animals spawn; everything else does every tick.
        const PERSISTENT_INTERVAL: i32 = 400;
        Ok(if spawn_category(category)?.is_persistent {
            PERSISTENT_INTERVAL
        } else {
            1
        })
    }

    fn spawn_flags(&self, _: WorldHandle) -> Result<u32> {
        Ok(spawn_flag::MONSTERS | spawn_flag::ANIMALS)
    }

    fn prop(&self, _: WorldHandle, prop: u32) -> Result<Value> {
        let weather = || {
            self.world
                .weather
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        Ok(match prop {
            world_prop::HARDCORE => values::boolean(self.game.server.basic_config.hardcore),
            world_prop::DIFFICULTY => values::int(self.world.level_info.load().difficulty as u8),
            world_prop::RAINING => values::boolean(weather().raining),
            world_prop::THUNDERING => values::boolean(weather().thundering),
            world_prop::VOID_DAMAGE => values::boolean(true),
            world_prop::MAX_TNT_PER_TICK => values::int(0),
            _ => return Err(Error::unsupported()),
        })
    }

    fn plugin_data(&self, _: WorldHandle, scope: u32, x: i32, z: i32) -> Result<Vec<u8>> {
        let read = |data: &Mutex<NbtCompound>| {
            let data = data.lock().unwrap_or_else(PoisonError::into_inner);
            data.get_compound(PLUGIN_DATA)
                .map(|data| convert::nbt_bytes(data.clone()))
                .unwrap_or_default()
        };
        match scope {
            data_scope::WORLD => Ok(read(&self.world.custom_data)),
            data_scope::CHUNK => Ok(read(&self.loaded_chunk(x, z)?.custom_data)),
            _ => Err(Error::invalid("no such data scope")),
        }
    }
}

impl api::WorldsWrite for WorldView {
    fn set_spawn(&mut self, _: WorldHandle, to: &Location) -> Result<()> {
        let pos = BlockPos::floored_v(convert::vector(to.pos));
        self.world
            .set_spawn(&self.game.server, pos, to.yaw, to.pitch);
        Ok(())
    }

    fn set_border(&mut self, _: WorldHandle, border: &BorderInfo) -> Result<()> {
        let mut now = self.border();
        let differs = |a: f64, b: f64| a.to_bits() != b.to_bits();
        if differs(now.center_x, border.center_x) || differs(now.center_z, border.center_z) {
            now.set_center(&self.world, border.center_x, border.center_z);
        }
        let (target, ticks) = if border.lerp_ticks > 0 && differs(border.diameter, border.target) {
            (border.target, border.lerp_ticks)
        } else {
            (border.diameter, 0)
        };
        let is_resized = differs(now.size, border.diameter);
        // Setting what is there already would start a moving border anew
        if is_resized || differs(now.lerp_target(), target) || now.lerp_time() != ticks {
            if is_resized || ticks == 0 {
                now.set_diameter(&self.world, border.diameter, None);
            }
            if ticks > 0 {
                now.set_diameter(&self.world, target, Some(ticks));
            }
        }
        if now.warning_blocks != border.warning_blocks {
            now.set_warning_distance(&self.world, border.warning_blocks);
        }
        if now.warning_time != border.warning_time {
            now.set_warning_delay(&self.world, border.warning_time);
        }
        now.set_damage_per_block(border.damage_per_block);
        now.set_damage_buffer(border.safe_zone);
        Ok(())
    }

    fn explode(&mut self, _: WorldHandle, spec: &ExplosionSpec) -> Result<()> {
        let source = self.optional_entity(spec.source)?;
        let interaction = if spec.flags & explode_flag::BREAK_BLOCKS == 0 {
            ExplosionInteraction::None
        } else if source.is_some() {
            ExplosionInteraction::Mob
        } else {
            ExplosionInteraction::Block
        };
        let mut explosion = Explosion::new(
            spec.radius,
            convert::vector(spec.center),
            self.world.get_block_interaction(interaction),
        );
        if let Some(source) = &source {
            explosion = explosion.with_source(source.as_ref());
        }
        self.world.run_explosion(&explosion);
        Ok(())
    }

    fn strike_lightning(&mut self, _: WorldHandle, pos: Vec3, flags: u32) -> Result<Uuid> {
        let visual = flags & lightning_flag::VISUAL_ONLY != 0;
        let bolt = self.world.strike_lightning(convert::vector(pos), visual);
        // As on Paper, a cancelled strike gives an entity that isn't there
        Ok(convert::abi_uuid(bolt.unwrap_or_default()))
    }

    fn game_event(&mut self, _: WorldHandle, event: Key, pos: Vec3, source: Uuid) -> Result<()> {
        let source = self.optional_entity(source)?;
        let context = GameEventContext::new(source.as_deref(), None);
        self.world.emit_game_event_with_context(
            convert::short_name(event)?,
            convert::vector(pos),
            &context,
        );
        Ok(())
    }

    fn set_prop(&mut self, _: WorldHandle, prop: u32, value: &Value) -> Result<()> {
        match prop {
            world_prop::DIFFICULTY => {
                let level = values::as_i32(value)?;
                let difficulty = DIFFICULTIES
                    .into_iter()
                    .find(|difficulty| *difficulty as i32 == level)
                    .ok_or_else(|| Error::invalid("no such difficulty"))?;
                // All worlds share it
                self.game.server.set_difficulty(difficulty, true);
            }
            world_prop::RAINING | world_prop::THUNDERING => {
                let on = values::as_bool(value)?;
                let mut now = self
                    .world
                    .weather
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let (rain, thunder) = if prop == world_prop::RAINING {
                    (on, now.thundering)
                } else {
                    (now.raining, on)
                };
                now.set_weather_parameters(&self.world, 0, 0, rain, thunder);
            }
            _ => return Err(Error::unsupported()),
        }
        Ok(())
    }

    fn set_plugin_data(
        &mut self,
        _: WorldHandle,
        scope: u32,
        x: i32,
        z: i32,
        nbt: &[u8],
    ) -> Result<()> {
        let new = convert::nbt(nbt)?;
        let write = |data: &Mutex<NbtCompound>| {
            let mut data = data.lock().unwrap_or_else(PoisonError::into_inner);
            if new.is_empty() {
                data.child_tags.remove(PLUGIN_DATA);
            } else {
                data.put_compound(PLUGIN_DATA, new);
            }
        };
        match scope {
            data_scope::WORLD => write(&self.world.custom_data),
            data_scope::CHUNK => {
                let chunk = self.loaded_chunk(x, z)?;
                write(&chunk.custom_data);
                chunk.dirty.store(true, Ordering::Relaxed);
            }
            _ => return Err(Error::invalid("no such data scope")),
        }
        Ok(())
    }
}
