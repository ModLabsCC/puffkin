//! Runs recorded vanilla scenarios on Puffkin and writes what happened after every tick.
//!
//! The scenarios and the traces have the format of Soulshale's parity suite, see
//! `tools/parity/README.md`.
use std::{
    collections::HashMap,
    env,
    error::Error,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use puffkin_command::{snbt::SnbtParser, string_reader::StringReader};
use puffkin_config::{AdvancedConfiguration, BasicConfiguration};
use puffkin_core::{
    command::CommandSender,
    data::VanillaData,
    entity::{
        EntityBase,
        mob::spawn::{EntitySpawnReason, finalize_spawn},
        player::Player,
        r#type::from_type,
    },
    item::items::bone_meal::BoneMealItem,
    net::{
        ClientPlatform, GameProfile, PacketRateLimiter, PlayerConfig,
        java::{JavaClient, pending::PendingConnection},
    },
    server::Server,
    world::World,
};
use puffkin_data::{
    Block, BlockStateId, damage::DamageType, dimension::Dimension, effect::StatusEffect,
    entity::EntityType, item::Item, item_stack::ItemStack, packet::serverbound::play as packets,
    potion::Effect,
};
use puffkin_nbt::NbtCompound;
use puffkin_protocol::{
    ConnectionState, RawPacket, VarInt,
    java::server::play::{SPlayerAction, SUseItem, SUseItemOn},
};
use puffkin_util::{
    GameMode, Hand,
    math::{position::BlockPos, vector2::Vector2, vector3::Vector3},
    world_seed::Seed,
};
use puffkin_world::{
    world::BlockFlags,
    world_info::{LevelData, WorldGenSettings, WorldInfoWriter, anvil::AnvilLevelInfo},
};
use serde_json::{Map, Value, json};
use tokio::io::AsyncReadExt;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The state of a position in a chunk that is not loaded.
const UNLOADED: &str = "<unloaded>";
const OVERWORLD: &str = "minecraft:overworld";
/// Game rules every scenario starts with.
const DEFAULT_RULES: [(&str, &str); 4] = [
    ("random_tick_speed", "0"),
    ("spawn_mobs", "false"),
    ("advance_time", "false"),
    ("advance_weather", "false"),
];
/// How long the chunks of a scenario may take to load.
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn require<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    text(value, key).ok_or_else(|| format!("missing {key}: {value}").into())
}

fn block_pos(value: Option<&Value>) -> Result<BlockPos> {
    let v: [i32; 3] = serde_json::from_value(value.ok_or("missing position")?.clone())?;
    Ok(BlockPos::new(v[0], v[1], v[2]))
}

fn vector(value: Option<&Value>) -> Result<Vector3<f64>> {
    let v: [f64; 3] = serde_json::from_value(value.ok_or("missing vector")?.clone())?;
    Ok(Vector3::new(v[0], v[1], v[2]))
}

fn block_state(name: &str) -> Result<BlockStateId> {
    let (id, properties) = name
        .strip_suffix(']')
        .and_then(|name| name.split_once('['))
        .unwrap_or((name, ""));
    let block = Block::from_name(id).ok_or_else(|| format!("unknown block {id}"))?;
    let properties = properties
        .split(',')
        .filter(|property| !property.is_empty())
        .map(|property| {
            let (key, value) = property.split_once('=').ok_or("bad property")?;
            block
                .parse_property(key, value)
                .map_err(|_| format!("bad property {property} of {id}").into())
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(block.apply_properties(block.default_state.id, &properties))
}

fn state_name(id: BlockStateId) -> String {
    let block = Block::from_state_id(id);
    let mut properties: Vec<_> = block
        .property_slots
        .iter()
        .zip(block.property_values(id))
        .map(|(slot, value)| (slot.key.to_str(), value.value_str()))
        .collect();
    let mut name = format!("minecraft:{}", block.name);
    if !properties.is_empty() {
        properties.sort_unstable();
        let properties: Vec<_> = properties.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let _ = write!(name, "[{}]", properties.join(","));
    }
    name
}

fn stack(spec: &Value) -> Result<ItemStack> {
    let id = require(spec, "item")?;
    if id == "minecraft:air" {
        return Ok(ItemStack::new(0, &Item::AIR));
    }
    let count = spec.get("count").and_then(Value::as_i64).unwrap_or(1);
    let mut nbt = NbtCompound::new();
    nbt.put_string("id", id.to_owned());
    nbt.put_int("count", i32::try_from(count)?);
    if let Some(components) = text(spec, "components") {
        let tag = SnbtParser::parse_for_commands(&mut StringReader::new(components))
            .map_err(|error| format!("bad components {components}: {error:?}"))?;
        nbt.put("components", tag);
    }
    ItemStack::read_item_stack(&nbt).ok_or_else(|| format!("cannot read {spec}").into())
}

/// Vanilla `Inventory` slots, the order the trace lists them in.
const INVENTORY_SLOTS: std::ops::RangeInclusive<usize> = 0..=40;

struct Run {
    server: Arc<Server>,
    level: Arc<World>,
    spec: Value,
    min: BlockPos,
    max: BlockPos,
    /// Scenario entities by name.
    entities: HashMap<String, Arc<dyn EntityBase>>,
    names: HashMap<uuid::Uuid, String>,
    /// Players driven by packets, in join order.
    clients: Vec<Arc<Player>>,
    players: HashMap<String, Arc<Player>>,
    palette: Vec<String>,
    palette_index: HashMap<BlockStateId, usize>,
    last: Vec<usize>,
}

impl Run {
    fn world_of(&self, op: &Value) -> Result<Arc<World>> {
        let Some(name) = text(op, "dimension") else {
            return Ok(self.server.get_world_from_dimension(&Dimension::OVERWORLD));
        };
        world(&self.server, name)
    }

    fn command(&self, line: &str) -> std::result::Result<i32, String> {
        let source = CommandSender::Console
            .into_source(&self.server)
            .with_world(self.server.get_world_from_dimension(&Dimension::OVERWORLD))
            .with_position(Vector3::new(0.0, 0.0, 0.0))
            .with_silent();
        self.server
            .command_dispatcher
            .load()
            .execute_input(line, &source)
            .map_err(|error| error.message.get_text())
    }

    fn apply_block(&self, op: &Value, action: bool) -> Result<()> {
        let world = self.world_of(op)?;
        let state = block_state(require(op, "block")?)?;
        let silent = BlockFlags::NOTIFY_LISTENERS | BlockFlags::UPDATE_KNOWN_SHAPE;
        match require(op, "op")? {
            "set" => {
                world.set_block_state(&block_pos(op.get("pos"))?, state, silent);
            }
            "place" => {
                world.set_block_state(&block_pos(op.get("pos"))?, state, BlockFlags::NOTIFY_ALL);
            }
            "fill" => {
                let (a, b) = (block_pos(op.get("from"))?.0, block_pos(op.get("to"))?.0);
                let flags = if action {
                    BlockFlags::NOTIFY_ALL
                } else {
                    silent
                };
                // The order of `BlockPos.betweenClosed`.
                for z in a.z.min(b.z)..=a.z.max(b.z) {
                    for y in a.y.min(b.y)..=a.y.max(b.y) {
                        for x in a.x.min(b.x)..=a.x.max(b.x) {
                            world.set_block_state(&BlockPos::new(x, y, z), state, flags);
                        }
                    }
                }
            }
            other => return Err(format!("unsupported op {other}").into()),
        }
        Ok(())
    }

    async fn join(&mut self, spec: &Value) -> Result<()> {
        let name = require(spec, "name")?.to_owned();
        let world = match text(spec, "dimension") {
            Some(dimension) => world(&self.server, dimension)?,
            None => self.server.get_world_from_dimension(&Dimension::OVERWORLD),
        };
        let profile = GameProfile {
            id: uuid::Uuid::new_v4(),
            name: name.clone(),
            properties: arc_swap::ArcSwap::default(),
            profile_actions: None,
        };
        let (near, far) = tokio::io::duplex(1 << 20);
        let (read, write) = tokio::io::split(near);
        let pending = PendingConnection::from_transport(
            Box::new(read),
            Box::new(write),
            ([127, 0, 0, 1], 1).into(),
            self.players.len() as u64 + 1,
            PacketRateLimiter::new(false, 0.0, 0.0),
            Arc::downgrade(&self.server),
        );
        pending.connection_state.store(ConnectionState::Play);
        // Nobody looks at what the client gets, but it has to be taken off the pipe.
        tokio::spawn(async move {
            let mut far = far;
            let mut buffer = vec![0; 1 << 16];
            while far.read(&mut buffer).await.is_ok_and(|read| read > 0) {}
        });
        let config = PlayerConfig {
            view_distance: std::num::NonZeroU8::new(2).ok_or("view distance")?,
            ..PlayerConfig::default()
        };
        let mut client = JavaClient::from_pending(pending, profile.clone(), config.clone());
        client.start_outgoing_packet_task();
        let (player, joined) = self
            .server
            .add_player(
                Arc::new(ClientPlatform::Java(client)),
                profile,
                Some(config),
            )
            .ok_or("the join was refused")?;
        joined
            .spawn_java_player(&self.server.basic_config, &player, &self.server)
            .await;
        if flag(spec, "op") {
            self.command(&format!("op {name}"))?;
        }
        player.set_gamemode(match text(spec, "game_mode").unwrap_or("survival") {
            "creative" => GameMode::Creative,
            "adventure" => GameMode::Adventure,
            "spectator" => GameMode::Spectator,
            _ => GameMode::Survival,
        });
        let position = vector(spec.get("pos"))?;
        let rotation = rotation(spec)?;
        if !Arc::ptr_eq(&player.world(), &world) {
            let player: Arc<dyn EntityBase> = player.clone();
            player.teleport(position, Some(rotation.x), Some(rotation.y), world);
        }
        self.client_begin_for(&player)?;
        let entity = player.get_entity();
        entity.set_pos(position);
        entity.set_rotation(rotation.x, rotation.y);
        entity.head_yaw.store(rotation.x);
        entity.body_yaw.store(rotation.x);
        entity.last_pos.store(position);
        for entry in list(spec, "inventory") {
            let slot = entry.get(0).and_then(Value::as_u64).ok_or("bad slot")?;
            let item = json!({"item": entry[1], "count": entry[2]});
            set_slot(&player, usize::try_from(slot)?, stack(&item)?);
        }
        if let Some(food) = spec.get("food").and_then(Value::as_u64) {
            player.hunger_manager.level.store(u8::try_from(food)?);
        }
        if let Some(health) = spec.get("health").and_then(Value::as_f64) {
            player.set_health(health as f32);
        }
        if flag(spec, "client") {
            // Nobody reports the other players as loaded, so nothing hurts them for 60 ticks.
            player.set_client_loaded(true);
            self.clients.push(player.clone());
        }
        self.names.insert(player.gameprofile.id, name.clone());
        self.entities.insert(name.clone(), player.clone());
        self.players.insert(name, player);
        Ok(())
    }

    fn summon(&mut self, spec: &Value, index: usize) -> Result<()> {
        let name = require(spec, "name")?.to_owned();
        let kind = require(spec, "type")?;
        let kind = kind.strip_prefix("minecraft:").unwrap_or(kind);
        let kind = EntityType::from_name(kind).ok_or_else(|| format!("unknown entity {kind}"))?;
        let seed = spec.get("seed").and_then(Value::as_i64).unwrap_or(0);
        let uuid = uuid::Uuid::from_u64_pair(
            0x5641_4E49_0000_0000 | (index as u64 + 1),
            seed.cast_unsigned(),
        );
        let world = self.server.get_world_from_dimension(&Dimension::OVERWORLD);
        let mob = from_type(kind, vector(spec.get("pos"))?, &world, uuid);
        let rotation = rotation(spec)?;
        let entity = mob.get_entity();
        entity.set_rotation(rotation.x, rotation.y);
        entity.head_yaw.store(rotation.x);
        entity.body_yaw.store(rotation.x);
        if spec.get("motion").is_some() {
            entity.velocity.store(vector(spec.get("motion"))?);
        }
        if spec.get("finalize").and_then(Value::as_bool) != Some(false) {
            finalize_spawn(&mob, &world, EntitySpawnReason::Command, None);
        }
        if spec.get("baby").and_then(Value::as_bool) == Some(true)
            && let Some(mob) = mob.get_mob()
        {
            mob.spawn_as_baby();
        }
        world.spawn_entity(mob.clone());
        self.names.insert(uuid, name.clone());
        self.entities.insert(name, mob);
        Ok(())
    }

    fn entity(&self, op: &Value, key: &str) -> Result<&Arc<dyn EntityBase>> {
        let name = require(op, key)?;
        self.entities
            .get(name)
            .ok_or_else(|| format!("no entity {name}").into())
    }

    fn player(&self, op: &Value) -> Result<&Arc<Player>> {
        let name = require(op, "entity")?;
        self.players
            .get(name)
            .ok_or_else(|| format!("no player {name}").into())
    }

    fn handle(&self, player: &Arc<Player>, id: i32, payload: Vec<u8>) -> Result<()> {
        let ClientPlatform::Java(client) = player.client.as_ref() else {
            return Err("not a Java player".into());
        };
        let packet = RawPacket {
            id,
            payload: payload.into(),
        };
        client
            .handle_play_packet(player, &self.server, &packet)
            .map_err(|error| format!("packet {id}: {error}").into())
    }

    /// A client accepts the teleport the server waits for.
    fn client_begin_for(&self, player: &Arc<Player>) -> Result<()> {
        let awaiting = player
            .awaiting_teleport
            .lock()
            .map_err(|_| "poisoned teleport")?
            .as_ref()
            .map(|(id, position)| (id.0, *position));
        if let Some((id, position)) = awaiting {
            let entity = player.get_entity();
            let mut payload = Vec::new();
            VarInt(id).encode(&mut payload)?;
            for value in [position.x, position.y, position.z] {
                payload.extend(value.to_be_bytes());
            }
            payload.extend(entity.yaw.load().to_be_bytes());
            payload.extend(entity.pitch.load().to_be_bytes());
            self.handle(player, 0, payload)?;
        }
        Ok(())
    }

    fn packet(&self, op: &Value) -> Result<()> {
        let player = self.player(op)?;
        let name = format!("minecraft:{}", require(op, "packet")?);
        let id = packets::NAMES
            .iter()
            .position(|known| *known == name)
            .ok_or_else(|| format!("unknown packet {name}"))?;
        let mut payload = hex::decode(text(op, "data").unwrap_or_default())?;
        if let Some(target) = text(op, "target") {
            let entity = self.entities.get(target);
            let id = entity.map_or(-1, |entity| entity.get_entity().entity_id);
            let mut body = Vec::new();
            match name.as_str() {
                "minecraft:teleport_to_entity" => {
                    let uuid = entity.map(|entity| entity.get_entity().entity_uuid);
                    body.extend(uuid.unwrap_or_default().as_bytes());
                }
                "minecraft:spectator_action" => VarInt(id + 1).encode(&mut body)?,
                _ => {
                    let end = payload
                        .iter()
                        .position(|byte| byte & 0x80 == 0)
                        .ok_or("a packet with a target starts with a VarInt")?;
                    VarInt(id).encode(&mut body)?;
                    body.extend(&payload[end + 1..]);
                }
            }
            payload = body;
        }
        self.handle(player, i32::try_from(id)?, payload)
    }

    fn give(player: &Player, op: &Value) -> Result<()> {
        if op.get("item").is_some() {
            let hand = hand(op);
            player.inventory.set_stack_in_hand(hand, stack(op)?);
        }
        for entry in list(op, "inventory") {
            let slot = entry.get("slot").and_then(Value::as_u64).ok_or("no slot")?;
            set_slot(player, usize::try_from(slot)?, stack(entry)?);
        }
        if let Some(fall) = op.get("fall_distance").and_then(Value::as_f64) {
            player.get_entity().fall_distance.store(fall);
        }
        if let Some(food) = op.get("food").and_then(Value::as_u64) {
            player.hunger_manager.level.store(u8::try_from(food)?);
        }
        Ok(())
    }

    fn use_block(&self, op: &Value, attack: bool) -> Result<()> {
        let player = self.player(op)?;
        Self::give(player, op)?;
        let ClientPlatform::Java(client) = player.client.as_ref() else {
            return Err("not a Java player".into());
        };
        let position = block_pos(op.get("pos"))?;
        let face = ["down", "up", "north", "south", "west", "east"]
            .iter()
            .position(|face| *face == text(op, "face").unwrap_or("up"))
            .ok_or("unknown face")?;
        if attack {
            client.handle_player_action(
                player,
                &SPlayerAction {
                    status: VarInt(0),
                    position,
                    face: u8::try_from(face)?,
                    sequence: VarInt(0),
                },
                &self.server,
            );
            return Ok(());
        }
        let hit = match op.get("hit") {
            Some(_) => vector(op.get("hit"))?,
            None => match face {
                0 => Vector3::new(0.5, 0.0, 0.5),
                1 => Vector3::new(0.5, 1.0, 0.5),
                2 => Vector3::new(0.5, 0.5, 0.0),
                3 => Vector3::new(0.5, 0.5, 1.0),
                4 => Vector3::new(0.0, 0.5, 0.5),
                _ => Vector3::new(1.0, 0.5, 0.5),
            },
        };
        let entity = player.get_entity();
        let sneaking = entity.is_sneaking();
        entity.set_sneaking(flag(op, "sneak"));
        let result = client.handle_use_item_on(
            player,
            &SUseItemOn {
                hand: VarInt(i32::from(hand(op) == Hand::Left)),
                position,
                face: VarInt(i32::try_from(face)?),
                cursor_pos: Vector3::new(hit.x as f32, hit.y as f32, hit.z as f32),
                inside_block: false,
                is_against_world_border: false,
                sequence: VarInt(0),
            },
            &self.server,
        );
        entity.set_sneaking(sneaking);
        result.map_err(|error| format!("use: {error:?}").into())
    }

    fn use_item(&self, op: &Value, kind: &str) -> Result<()> {
        let player = self.player(op)?;
        Self::give(player, op)?;
        let ClientPlatform::Java(client) = player.client.as_ref() else {
            return Err("not a Java player".into());
        };
        let action = |status| SPlayerAction {
            status: VarInt(status),
            position: BlockPos::new(0, 0, 0),
            face: 0,
            sequence: VarInt(0),
        };
        match kind {
            "release_item" => client.handle_player_action(player, &action(5), &self.server),
            "stab" => client.handle_player_action(player, &action(7), &self.server),
            "attack_entity" => player.attack(self.entity(op, "target")?),
            "interact" => {
                let target = self.entity(op, "target")?.get_entity().entity_id;
                let mut payload = Vec::new();
                VarInt(target).encode(&mut payload)?;
                // The main hand at the entity's origin, not sneaking.
                payload.extend([0, 0, 0]);
                self.handle(player, packets::INTERACT.0, payload)?;
            }
            _ => {
                let entity = player.get_entity();
                client.handle_use_item(
                    player,
                    &SUseItem {
                        hand: VarInt(0),
                        sequence: VarInt(0),
                        yaw: entity.yaw.load(),
                        pitch: entity.pitch.load(),
                    },
                    &self.server,
                );
            }
        }
        Ok(())
    }

    fn act(&self, op: &Value) -> Result<()> {
        match require(op, "op")? {
            "command" => {
                // A failing command is part of the scenario.
                let _ = self.command(require(op, "command")?);
                Ok(())
            }
            "packet" => self.packet(op),
            kind @ ("use" | "attack" | "use_item" | "release_item" | "attack_entity" | "stab"
            | "interact") => {
                // The recorder clicked without a packet, so not being loaded did not stop it.
                let loaded = &self.player(op)?.client_loaded;
                let was_loaded = loaded.swap(true, Ordering::Relaxed);
                let result = match kind {
                    "use" => self.use_block(op, false),
                    "attack" => self.use_block(op, true),
                    kind => self.use_item(op, kind),
                };
                loaded.store(was_loaded, Ordering::Relaxed);
                result
            }
            "hurt" => {
                let target = self.entity(op, "entity")?;
                let amount = op.get("amount").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let by = op.get("by").map(|_| self.entity(op, "by")).transpose()?;
                let kind = match by {
                    None => DamageType::GENERIC,
                    Some(by) if by.get_player().is_some() => DamageType::PLAYER_ATTACK,
                    Some(_) => DamageType::MOB_ATTACK,
                };
                let by = by.map(AsRef::as_ref);
                target.damage_with_context(target.as_ref(), amount, kind, None, by, by);
                Ok(())
            }
            "effect" => {
                let target = self.entity(op, "entity")?;
                let effect = require(op, "effect")?;
                let kind = StatusEffect::from_minecraft_name(effect)
                    .ok_or_else(|| format!("unknown effect {effect}"))?;
                let duration = op.get("duration").and_then(Value::as_i64).unwrap_or(0);
                let amplifier = op.get("amplifier").and_then(Value::as_i64).unwrap_or(0);
                target
                    .get_living_entity()
                    .ok_or("not a living entity")?
                    .add_effect(Effect::new(
                        kind,
                        i32::try_from(duration)?,
                        u8::try_from(amplifier)?,
                    ));
                Ok(())
            }
            "bonemeal" => {
                let mut stack = ItemStack::new(1, &Item::BONE_MEAL);
                BoneMealItem::grow_crop(&mut stack, &self.level, &block_pos(op.get("pos"))?);
                Ok(())
            }
            "set" | "place" | "fill" => self.apply_block(op, true),
            other => Err(format!("unsupported op {other}").into()),
        }
    }

    fn index(&mut self, state: Option<BlockStateId>) -> usize {
        let Some(state) = state else {
            return self
                .palette
                .iter()
                .position(|name| name == UNLOADED)
                .unwrap_or_else(|| {
                    self.palette.push(UNLOADED.to_owned());
                    self.palette.len() - 1
                });
        };
        *self.palette_index.entry(state).or_insert_with(|| {
            self.palette.push(state_name(state));
            self.palette.len() - 1
        })
    }

    fn blocks(&mut self) -> Vec<usize> {
        let (min, max) = (self.min.0, self.max.0);
        let mut blocks = Vec::new();
        for y in min.y..=max.y {
            for z in min.z..=max.z {
                for x in min.x..=max.x {
                    let at = BlockPos::new(x, y, z);
                    let loaded = self
                        .level
                        .level
                        .is_chunk_loaded(&Vector2::new(x >> 4, z >> 4));
                    let state = loaded.then(|| self.level.get_block_state(&at).id);
                    blocks.push(self.index(state));
                }
            }
        }
        blocks
    }

    fn inside(&self, at: &BlockPos) -> bool {
        let (p, min, max) = (at.0, self.min.0, self.max.0);
        (min.x..=max.x).contains(&p.x)
            && (min.y..=max.y).contains(&p.y)
            && (min.z..=max.z).contains(&p.z)
    }

    fn ticks(&self, fluids: bool) -> Vec<Value> {
        let ticks = std::cell::RefCell::new(Vec::new());
        for x in self.min.0.x >> 4..=self.max.0.x >> 4 {
            for z in self.min.0.z >> 4..=self.max.0.z >> 4 {
                self.level
                    .level
                    .read_chunk_sync(&Vector2::new(x, z), |chunk| {
                        let mut ticks = ticks.borrow_mut();
                        let mut add = |at: BlockPos, name: &str, delay: i32, priority: i32| {
                            if self.inside(&at) {
                                ticks.push(json!([
                                    at.0.x,
                                    at.0.y,
                                    at.0.z,
                                    format!("minecraft:{name}"),
                                    delay,
                                    priority
                                ]));
                            }
                        };
                        if fluids {
                            for tick in chunk.fluid_ticks.to_vec() {
                                add(
                                    tick.position,
                                    tick.value.name,
                                    tick.delay,
                                    tick.priority as i32,
                                );
                            }
                        } else {
                            for tick in chunk.block_ticks.to_vec() {
                                add(
                                    tick.position,
                                    tick.value.name,
                                    tick.delay,
                                    tick.priority as i32,
                                );
                            }
                        }
                    });
            }
        }
        ticks.into_inner()
    }

    fn detail(&self, entity: &dyn EntityBase) -> Map<String, Value> {
        let base = entity.get_entity();
        let bits = |value: f32| json!(value.to_bits().cast_signed());
        let mut out = Map::new();
        if let Some(name) = self.names.get(&base.entity_uuid) {
            out.insert("name".into(), json!(name));
        }
        if let Some(item) = entity.get_item_entity() {
            let stack = item
                .get_item_stack()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            out.insert(
                "item".into(),
                json!(format!("minecraft:{}", stack.item.registry_key)),
            );
            out.insert("count".into(), json!(stack.item_count));
        }
        if let Some(player) = entity.get_player() {
            let food = json!([
                player.hunger_manager.level.load(),
                bits(player.hunger_manager.saturation.load())
            ]);
            if self
                .clients
                .iter()
                .any(|client| client.gameprofile.id == player.gameprofile.id)
            {
                let inventory: Vec<_> = INVENTORY_SLOTS
                    .filter_map(|slot| {
                        let stack = get_slot(player, slot);
                        (!stack.is_empty()).then(|| {
                            json!([
                                slot,
                                format!("minecraft:{}", stack.item.registry_key),
                                stack.item_count
                            ])
                        })
                    })
                    .collect();
                out.insert("inv".into(), json!(inventory));
                out.insert("food".into(), food.clone());
            }
            if flag(&self.spec, "player_state") {
                let hand = |hand| {
                    let stack = player.inventory.get_stack_in_hand(hand);
                    if stack.is_empty() {
                        json!(["minecraft:air", 0])
                    } else {
                        json!([
                            format!("minecraft:{}", stack.item.registry_key),
                            stack.item_count
                        ])
                    }
                };
                out.insert("food".into(), food);
                out.insert("hands".into(), json!([hand(Hand::Right), hand(Hand::Left)]));
            }
        }
        if let Some(living) = entity.get_living_entity() {
            let mut rot = vec![
                bits(base.yaw.load()),
                bits(base.pitch.load()),
                bits(base.head_yaw.load()),
            ];
            if !self
                .clients
                .iter()
                .any(|client| client.gameprofile.id == base.entity_uuid)
            {
                rot.push(bits(base.body_yaw.load()));
            }
            out.insert("rot".into(), json!(rot));
            out.insert("hp".into(), bits(living.health.load()));
            let death = living.death_time.load(Ordering::Relaxed);
            if death > 0 {
                out.insert("death".into(), json!(death));
            }
        } else if base.entity_type.resource_name.ends_with("minecart") {
            out.insert(
                "rot".into(),
                json!([bits(base.yaw.load()), bits(base.pitch.load())]),
            );
        }
        if let Some(mob) = entity.get_mob()
            && let Some(target) = mob.get_mob_entity().get_target()
        {
            let target = target.get_entity();
            let name = self.names.get(&target.entity_uuid).cloned();
            out.insert(
                "target".into(),
                json!(
                    name.unwrap_or_else(|| format!(
                        "minecraft:{}",
                        target.entity_type.resource_name
                    ))
                ),
            );
        }
        out
    }

    fn observe_entities(&self, out: &mut Vec<Value>, world: &World, min: BlockPos, max: BlockPos) {
        let mut add = |entity: &dyn EntityBase| {
            let base = entity.get_entity();
            if base.is_removed() {
                return;
            }
            // `AABB.encapsulatingFullBlocks`, compared by the entity's box like `getEntities`.
            let bounds = base.bounding_box.load();
            let (min, max) = (min.0.to_f64(), max.0.to_f64());
            if bounds.max.x <= min.x
                || bounds.max.y <= min.y
                || bounds.max.z <= min.z
                || bounds.min.x >= max.x + 1.0
                || bounds.min.y >= max.y + 1.0
                || bounds.min.z >= max.z + 1.0
            {
                return;
            }
            let pos = base.pos.load();
            // The recordings leave out the speed of players.
            let motion = if entity.get_player().is_some() {
                Vector3::default()
            } else {
                base.velocity.load()
            };
            let bits = |value: f64| value.to_bits().cast_signed();
            let mut row = vec![
                json!(format!("minecraft:{}", base.entity_type.resource_name)),
                json!(bits(pos.x)),
                json!(bits(pos.y)),
                json!(bits(pos.z)),
                json!(bits(motion.x)),
                json!(bits(motion.y)),
                json!(bits(motion.z)),
            ];
            let mut detail = self.detail(entity);
            if world.dimension.minecraft_name != OVERWORLD {
                detail.insert("dim".into(), json!(world.dimension.minecraft_name));
            }
            if !detail.is_empty() {
                row.push(Value::Object(detail));
            }
            out.push(Value::Array(row));
        };
        for player in world.players.load().iter() {
            add(player.as_ref());
        }
        for entity in world.entities.load().iter() {
            add(entity.as_ref());
        }
    }

    fn frame(&mut self, tick: u64) -> Result<Value> {
        let blocks = self.blocks();
        let mut frame = Map::new();
        frame.insert("tick".into(), json!(tick));
        if self.last.is_empty() {
            let mut runs: Vec<usize> = Vec::new();
            for &block in &blocks {
                match runs.as_mut_slice() {
                    [.., count, last] if *last == block => *count += 1,
                    _ => runs.extend([1, block]),
                }
            }
            frame.insert("blocks".into(), json!(runs));
        } else {
            let (sx, sz) = (
                (self.max.0.x - self.min.0.x + 1) as usize,
                (self.max.0.z - self.min.0.z + 1) as usize,
            );
            let changes: Vec<_> = blocks
                .iter()
                .zip(&self.last)
                .enumerate()
                .filter(|(_, (now, before))| now != before)
                .map(|(i, (now, _))| {
                    json!([
                        self.min.0.x + (i % sx) as i32,
                        self.min.0.y + (i / (sx * sz)) as i32,
                        self.min.0.z + (i / sx % sz) as i32,
                        now
                    ])
                })
                .collect();
            frame.insert("changes".into(), json!(changes));
        }
        self.last = blocks;
        frame.insert("block_ticks".into(), json!(self.ticks(false)));
        frame.insert("fluid_ticks".into(), json!(self.ticks(true)));
        let mut entities = Vec::new();
        self.observe_entities(&mut entities, &self.level, self.min, self.max);
        for view in list(&self.spec, "views") {
            let region = view.get("region").ok_or("no region")?;
            let world = world(&self.server, require(view, "dimension")?)?;
            self.observe_entities(
                &mut entities,
                &world,
                block_pos(region.get(0))?,
                block_pos(region.get(1))?,
            );
        }
        frame.insert("entities".into(), json!(entities));
        Ok(Value::Object(frame))
    }
}

fn hand(op: &Value) -> Hand {
    if text(op, "hand") == Some("off") {
        Hand::Left
    } else {
        Hand::Right
    }
}

fn set_slot(player: &Player, slot: usize, stack: ItemStack) {
    use puffkin_inventory::Inventory;
    player.inventory.set_stack(slot, stack);
}

fn get_slot(player: &Player, slot: usize) -> ItemStack {
    use puffkin_inventory::Inventory;
    player.inventory.get_stack(slot)
}

fn rotation(spec: &Value) -> Result<Vector2<f32>> {
    Ok(match spec.get("rot") {
        Some(rot) => {
            let [yaw, pitch]: [f32; 2] = serde_json::from_value(rot.clone())?;
            Vector2::new(yaw, pitch)
        }
        None => Vector2::new(0.0, 0.0),
    })
}

fn world(server: &Arc<Server>, name: &str) -> Result<Arc<World>> {
    let dimension =
        Dimension::from_name(name).ok_or_else(|| format!("unknown dimension {name}"))?;
    server
        .get_loaded_world(dimension)
        .ok_or_else(|| format!("{name} is not loaded").into())
}

fn flat(layers: &Value, biome: &str) -> Value {
    let layers: Vec<_> = layers
        .as_array()
        .into_iter()
        .flatten()
        .map(|layer| json!({"block": layer[0], "height": layer[1]}))
        .collect();
    json!({
        "type": "minecraft:flat",
        "settings": {
            "biome": biome, "features": false, "lakes": false,
            "layers": layers, "structure_overrides": []
        }
    })
}

fn world_settings(spec: &Value) -> Result<WorldGenSettings> {
    let world = spec.get("world").cloned().unwrap_or_else(|| json!({}));
    if world.get("snapshot").is_some() || world.get("level").is_some() {
        return Err("unsupported world".into());
    }
    let layers = world.get("layers").cloned().unwrap_or_else(|| {
        json!([
            ["minecraft:bedrock", 1],
            ["minecraft:dirt", 2],
            ["minecraft:grass_block", 1]
        ])
    });
    let biome = text(&world, "biome").unwrap_or("minecraft:plains");
    let nether = json!([["minecraft:bedrock", 1], ["minecraft:netherrack", 3]]);
    let end = json!([["minecraft:bedrock", 1], ["minecraft:end_stone", 3]]);
    Ok(serde_json::from_value(json!({
        "seed": world.get("seed").and_then(Value::as_i64).unwrap_or(0),
        "dimensions": {
            OVERWORLD: {"type": OVERWORLD, "generator": flat(&layers, biome)},
            "minecraft:the_nether": {
                "type": "minecraft:the_nether",
                "generator": flat(&nether, "minecraft:nether_wastes")
            },
            "minecraft:the_end": {
                "type": "minecraft:the_end",
                "generator": flat(&end, "minecraft:the_end")
            }
        }
    }))?)
}

async fn force(server: &Arc<Server>, world: &Arc<World>, chunks: &[Vector2<i32>]) -> Result<()> {
    {
        let mut forced = world.forced_chunks.lock().map_err(|_| "poisoned lock")?;
        let mut loading = world
            .level
            .chunk_loading
            .lock()
            .map_err(|_| "poisoned lock")?;
        for chunk in chunks {
            forced.insert(*chunk);
            loading.add_force_ticket(*chunk);
        }
        loading.send_change();
    };
    world.update_active_chunks();
    for chunk in chunks {
        world
            .level
            .try_get_or_fetch_chunk(*chunk, |_| ())
            .await
            .ok_or("could not load a chunk")?;
    }
    let deadline = std::time::Instant::now() + LOAD_TIMEOUT;
    loop {
        server.tick();
        let ready = {
            let active = world.active_chunks.read().map_err(|_| "poisoned lock")?;
            chunks.iter().all(|chunk| active.contains(chunk))
        };
        if ready {
            return Ok(());
        }
        if std::time::Instant::now() > deadline {
            return Err("the chunks do not tick".into());
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn chunks_around(min: BlockPos, max: BlockPos) -> Vec<Vector2<i32>> {
    let (min, max) = (min.0, max.0);
    ((min.x >> 4) - 1..=(max.x >> 4) + 1)
        .flat_map(|x| ((min.z >> 4) - 1..=(max.z >> 4) + 1).map(move |z| Vector2::new(x, z)))
        .collect()
}

fn set_weather(world: &World, weather: &str) -> Result<()> {
    let (rain, thunder) = (weather != "clear", weather == "thunder");
    let mut weather = world.weather.lock().map_err(|_| "poisoned lock")?;
    weather.set_weather_parameters(world, 0, if rain { 1_000_000 } else { 0 }, rain, thunder);
    weather.rain_level = f32::from(u8::from(rain));
    weather.thunder_level = f32::from(u8::from(thunder));
    drop(weather);
    Ok(())
}

async fn run(server: &Arc<Server>, spec: Value) -> Result<Value> {
    let region = spec.get("region").ok_or("missing region")?;
    let (min, max) = (block_pos(region.get(0))?, block_pos(region.get(1))?);
    let level = world(server, text(&spec, "dimension").unwrap_or(OVERWORLD))?;
    let mut run = Run {
        server: server.clone(),
        level: level.clone(),
        min,
        max,
        entities: HashMap::new(),
        names: HashMap::new(),
        clients: Vec::new(),
        players: HashMap::new(),
        palette: Vec::new(),
        palette_index: HashMap::new(),
        last: Vec::new(),
        spec: spec.clone(),
    };
    let rules = spec.get("rules").and_then(Value::as_object);
    for (rule, value) in DEFAULT_RULES {
        run.command(&format!("gamerule {rule} {value}"))?;
    }
    for (rule, value) in rules.into_iter().flatten() {
        let value = value.as_str().map_or_else(|| value.to_string(), Into::into);
        run.command(&format!("gamerule {rule} {value}"))?;
    }
    force(server, &level, &chunks_around(min, max)).await?;
    for view in list(&spec, "views") {
        let region = view.get("region").ok_or("no region")?;
        let around = chunks_around(block_pos(region.get(0))?, block_pos(region.get(1))?);
        let viewed = world(server, require(view, "dimension")?)?;
        force(server, &viewed, &around).await?;
    }
    for world in server.worlds.load().iter() {
        world
            .level_time
            .lock()
            .map_err(|_| "poisoned lock")?
            .world_age = 0;
    }
    for op in list(&spec, "setup") {
        run.apply_block(op, false)?;
    }
    set_weather(&level, text(&spec, "weather").unwrap_or("clear"))?;
    if let Some(time) = spec.get("time").and_then(Value::as_i64) {
        run.command(&format!("time set {time}"))?;
    }
    let difficulty = text(&spec, "difficulty").unwrap_or("normal");
    // Setting the difficulty it already has fails.
    let _ = run.command(&format!("difficulty {difficulty}"));

    let specs = list(&spec, "entities");
    let is_player = |spec: &Value| text(spec, "type") == Some("minecraft:player");
    for entity in specs {
        if is_player(entity) && entity.get("join").is_none() {
            run.join(entity).await?;
        }
    }
    for (index, entity) in specs.iter().enumerate() {
        if !is_player(entity) {
            run.summon(entity, index)?;
        }
    }

    let mut frames = vec![run.frame(0)?];
    let mut notes = Vec::new();
    let ticks = spec
        .get("ticks")
        .and_then(Value::as_u64)
        .ok_or("no ticks")?;
    for tick in 1..=ticks {
        for entity in specs {
            if entity.get("join").and_then(Value::as_u64) == Some(tick) {
                run.join(entity).await?;
            }
        }
        for client in &run.clients {
            run.client_begin_for(client)?;
        }
        for action in list(&spec, "actions") {
            if action.get("tick").and_then(Value::as_u64) == Some(tick)
                && let Err(error) = run.act(action)
            {
                notes.push(json!([tick, error.to_string()]));
            }
        }
        if spec.get("client_tick_end").and_then(Value::as_bool) != Some(false) {
            for client in &run.clients {
                run.handle(client, packets::CLIENT_TICK_END.0, Vec::new())?;
            }
        }
        server.tick();
        frames.push(run.frame(tick)?);
    }
    Ok(json!({
        "format": 1,
        "region": region,
        "notes": notes,
        "palette": run.palette,
        "frames": frames
    }))
}

async fn replay(path: &Path) -> Result<Value> {
    let spec: Value = serde_json::from_slice(&fs::read(path)?)?;
    for key in ["datapack", "features", "end", "hardcore"] {
        if spec.get(key).is_some() {
            return Err(format!("unsupported: {key}").into());
        }
    }
    let settings = world_settings(&spec)?;
    let root = tempfile::tempdir()?;
    let folder = root.path().join("world");
    fs::create_dir_all(&folder)?;
    let seed = Seed(settings.seed.cast_unsigned());
    let mut info = LevelData::default(seed);
    info.world_gen_settings = settings;
    AnvilLevelInfo.write_world_info(&info, &folder)?;
    let dimensions = flag(&spec, "dimensions");
    let basic = BasicConfiguration {
        default_level_name: folder.to_string_lossy().into_owned(),
        seed,
        allow_nether: dimensions,
        allow_end: dimensions,
        spawn_protection: 0,
        ..Default::default()
    };
    let mut advanced = AdvancedConfiguration::default();
    advanced.networking.java.enabled = false;
    advanced.networking.bedrock.enabled = false;
    advanced.networking.management.enabled = false;
    advanced.plugins.enabled = false;
    let server = Server::new(basic, advanced, VanillaData::load(), Vec::new()).await?;
    let result = run(&server, spec).await;
    server.shutdown().await;
    result
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let scenarios = PathBuf::from(args.next().ok_or("missing scenario folder")?);
    let output = PathBuf::from(args.next().ok_or("missing output folder")?);
    fs::create_dir_all(&output)?;
    for name in args {
        let result = replay(&scenarios.join(format!("{name}.json"))).await;
        let trace = result.unwrap_or_else(|error| json!({"error": error.to_string()}));
        fs::write(
            output.join(format!("{name}.json")),
            serde_json::to_vec(&trace)?,
        )?;
    }
    Ok(())
}
