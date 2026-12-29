//! Entities that players spawn, change and delete.

use std::sync::{Arc, PoisonError};

use puffkin_core::{
    entity::{
        EntityBase,
        placement::{hanging_yaw, set_placement, turn_hanging},
        r#type::{load_entity_from_nbt, self_and_passengers},
    },
    plugin::player::player_teleport::TeleportCause,
    world::World,
};
use puffkin_data::entity::EntityType;
use puffkin_datafix::DataFixType;
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError, WritingError},
};
use puffkin_util::{
    math::{position::BlockPos, vector3::Vector3},
    version::JavaMinecraftVersion,
};
use rustc_hash::FxHashSet;
use tracing::warn;
use uuid::Uuid;

use crate::{
    context::Context,
    entity_data::{merge_from, sanitize},
    permission::Permission,
    protocol::ClientVersion,
    rules::{Rules, entity_type},
    wire::{MAX_PAYLOAD_SIZE, read_list},
};

pub const ENTITY_DATA: &str = "axiom:response_entity_data";

/// Vanilla `Relative`: which values of a movement are added to the current ones.
const RELATIVE_X: i8 = 1;
const RELATIVE_Y: i8 = 1 << 1;
const RELATIVE_Z: i8 = 1 << 2;
const RELATIVE_YAW: i8 = 1 << 3;
const RELATIVE_PITCH: i8 = 1 << 4;

/// An entity the player may change. Nobody changes players or what they ride.
fn find(context: Context, world: &World, uuid: Uuid) -> Option<Arc<dyn EntityBase>> {
    let entity = world.get_entity_by_uuid(uuid)?;
    let allowed = context
        .axiom
        .rules
        .allows_entity(entity.get_entity().entity_type)
        && self_and_passengers(&entity)
            .iter()
            .all(|entity| entity.get_player().is_none());
    allowed.then_some(entity)
}

fn read_vector(reader: &mut &[u8]) -> Result<Vector3<f64>, ReadingError> {
    Ok(Vector3::new(
        reader.get_f64_be()?,
        reader.get_f64_be()?,
        reader.get_f64_be()?,
    ))
}

fn read_nbt(
    reader: &mut &[u8],
    version: JavaMinecraftVersion,
) -> Result<NbtCompound, ReadingError> {
    Ok(reader.get_compound_nbt(&version)?.unwrap_or_default())
}

pub fn delete(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let uuids = read_list(reader, context.list_limit(), |reader| reader.get_uuid())?;
    let world = context.player.world();
    if !context.may(Permission::EntityDelete) || !context.may_modify(&world, world.world_key()) {
        return Ok(());
    }
    for uuid in uuids {
        if let Some(entity) = find(context, &world, uuid) {
            world.remove_entity(entity.as_ref());
        }
    }
    Ok(())
}

/// `RequestEntityDataPacketListener`.
pub fn request_data(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let id = reader.get_i64_be()?;
    let mut uuids = read_list(reader, context.list_limit(), |reader| reader.get_uuid())?;
    let Some(client) = context.blocks().map(|blocks| blocks.client()) else {
        return Ok(());
    };
    let world = context.player.world();
    if !context.may(Permission::EntityRequestData) || !context.may_modify(&world, world.world_key())
    {
        // The client waits for an answer.
        uuids.clear();
    }

    let mut response = DataResponse::new(id);
    let mut seen = FxHashSet::default();
    for uuid in uuids {
        if !seen.insert(uuid) {
            continue;
        }
        let Some(entity) = find(context, &world, uuid) else {
            continue;
        };
        // Vanilla `Entity.save`. Passengers are part of the data of their vehicle.
        if !entity.get_entity().entity_type.saveable || entity.get_entity().has_vehicle() {
            continue;
        }
        let mut nbt = NbtCompound::new();
        entity.write_nbt(&mut nbt);
        client.downgrade(DataFixType::Entity, &mut nbt);
        let mut entry = Vec::new();
        let written = entry
            .write_uuid(&uuid)
            .and_then(|()| entry.write_compound_nbt_with_version(Some(&nbt), &client.minecraft));
        if let Err(error) = written {
            warn!("Failed to write an entity for Axiom: {error}");
            continue;
        }
        if response.entries.len() + entry.len() > MAX_PAYLOAD_SIZE {
            response.send(context, false);
            response = DataResponse::new(id);
        }
        // Clients don't accept larger ones.
        if entry.len() <= MAX_PAYLOAD_SIZE {
            response.entries.append(&mut entry);
            response.count += 1;
        }
    }
    response.send(context, true);
    Ok(())
}

/// A part of the answer to [`request_data`].
struct DataResponse {
    id: i64,
    count: i32,
    entries: Vec<u8>,
}

impl DataResponse {
    const fn new(id: i64) -> Self {
        Self {
            id,
            count: 0,
            entries: Vec::new(),
        }
    }

    fn write(&self, data: &mut Vec<u8>, finished: bool) -> Result<(), WritingError> {
        data.write_i64_be(self.id)?;
        data.write_bool(finished)?;
        data.write_var_int(&VarInt(self.count))?;
        data.write_slice(&self.entries)
    }

    fn send(&self, context: Context, finished: bool) {
        context.send(ENTITY_DATA, |data| self.write(data, finished));
    }
}

struct Spawn {
    uuid: Uuid,
    position: Vector3<f64>,
    yaw: f32,
    pitch: f32,
    copy_from: Option<Uuid>,
    nbt: NbtCompound,
}

impl Spawn {
    fn read(reader: &mut &[u8], version: JavaMinecraftVersion) -> Result<Self, ReadingError> {
        Ok(Self {
            uuid: reader.get_uuid()?,
            position: read_vector(reader)?,
            yaw: reader.get_f32_be()?,
            pitch: reader.get_f32_be()?,
            copy_from: reader.get_option(NetworkReadExt::get_uuid)?,
            nbt: read_nbt(reader, version)?,
        })
    }

    fn is_valid(&self) -> bool {
        self.position.is_finite()
            && self.yaw.is_finite()
            && self.pitch.is_finite()
            && World::is_valid(BlockPos::floored_v(self.position))
    }

    /// Gives the entity in `nbt` and its passengers their place and new ids. Passengers that
    /// aren't allowed are left out. Returns false if the entity itself isn't.
    fn place(&self, rules: &Rules, nbt: &mut NbtCompound, uuid: Uuid) -> bool {
        let Some(entity_type) = nbt
            .get_string("id")
            .and_then(entity_type)
            .filter(|entity_type| rules.allows_entity(entity_type))
        else {
            return false;
        };
        if let Some(yaw) = hanging_yaw(entity_type, nbt) {
            turn_hanging(entity_type, nbt, self.yaw - yaw);
        }
        nbt.put_uuid("UUID", uuid);
        set_placement(nbt, self.position, self.yaw, self.pitch);
        if let Some(NbtTag::List(passengers)) = nbt.child_tags.get_mut("Passengers") {
            passengers.retain_mut(|passenger| match passenger {
                NbtTag::Compound(passenger) => self.place(rules, passenger, Uuid::new_v4()),
                _ => false,
            });
        }
        true
    }
}

/// `SpawnEntityPacketListener`.
pub fn spawn(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let Some(blocks) = context.blocks() else {
        return Ok(());
    };
    let spawns = read_list(reader, context.list_limit(), |reader| {
        Spawn::read(reader, blocks.version())
    })?;
    let world = context.player.world();
    if !context.may(Permission::EntitySpawn) || !context.may_modify(&world, world.world_key()) {
        return Ok(());
    }
    for mut spawn in spawns {
        if !spawn.is_valid() || world.get_entity_by_uuid(spawn.uuid).is_some() {
            continue;
        }
        let mut nbt = std::mem::take(&mut spawn.nbt);
        if context.axiom.config.sanitize_entities {
            sanitize(&mut nbt);
        }
        blocks.client().upgrade(DataFixType::Entity, &mut nbt);
        if let Some(source) = spawn
            .copy_from
            .and_then(|uuid| world.get_entity_by_uuid(uuid))
            .filter(|source| source.get_entity().entity_type.saveable)
        {
            let mut saved = NbtCompound::new();
            source.write_nbt(&mut saved);
            nbt.merge(&saved);
        }
        if !spawn.place(&context.axiom.rules, &mut nbt, spawn.uuid) {
            continue;
        }
        let Some(entity) = load_entity_from_nbt(&nbt, spawn.position, &world) else {
            continue;
        };
        if world.spawn_entity(entity.clone()) {
            for passenger in self_and_passengers(&entity).into_iter().skip(1) {
                world.spawn_entity(passenger);
            }
        }
    }
    Ok(())
}

struct Movement {
    relative: i8,
    position: Vector3<f64>,
    yaw: f32,
    pitch: f32,
}

impl Movement {
    /// Where an entity ends up, with its new yaw and pitch.
    fn target(&self, position: Vector3<f64>, yaw: f32, pitch: f32) -> (Vector3<f64>, f32, f32) {
        let is_relative = |flag| self.relative & flag != 0;
        let add = |flag, current: f64, change: f64| {
            if is_relative(flag) {
                current + change
            } else {
                change
            }
        };
        let turn = |flag, current: f32, change: f32| {
            if is_relative(flag) {
                current + change
            } else {
                change
            }
        };
        (
            Vector3::new(
                add(RELATIVE_X, position.x, self.position.x),
                add(RELATIVE_Y, position.y, self.position.y),
                add(RELATIVE_Z, position.z, self.position.z),
            ),
            turn(RELATIVE_YAW, yaw, self.yaw),
            turn(RELATIVE_PITCH, pitch, self.pitch),
        )
    }
}

enum Passengers {
    Keep,
    RemoveAll,
    Add(Vec<Uuid>),
    Remove(Vec<Uuid>),
}

/// `ManipulateEntityPacketListener.ManipulateEntry`.
struct Change {
    uuid: Uuid,
    movement: Option<Movement>,
    nbt: NbtCompound,
    passengers: Passengers,
}

impl Change {
    fn read(
        reader: &mut &[u8],
        version: JavaMinecraftVersion,
        limit: usize,
    ) -> Result<Self, ReadingError> {
        let uuid = reader.get_uuid()?;
        let relative = reader.get_i8()?;
        let movement = if relative >= 0 {
            Some(Movement {
                relative,
                position: read_vector(reader)?,
                yaw: reader.get_f32_be()?,
                pitch: reader.get_f32_be()?,
            })
        } else {
            None
        };
        let nbt = read_nbt(reader, version)?;
        let passengers = match reader.get_var_int()?.0 {
            0 => Passengers::Keep,
            1 => Passengers::RemoveAll,
            2 => Passengers::Add(read_list(reader, limit, |reader| reader.get_uuid())?),
            3 => Passengers::Remove(read_list(reader, limit, |reader| reader.get_uuid())?),
            other => {
                return Err(ReadingError::Message(format!(
                    "unknown change of passengers {other}"
                )));
            }
        };
        Ok(Self {
            uuid,
            movement,
            nbt,
            passengers,
        })
    }
}

/// `ManipulateEntityPacketListener`.
pub fn manipulate(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let Some(blocks) = context.blocks() else {
        return Ok(());
    };
    let limit = context.list_limit();
    let changes = read_list(reader, limit, |reader| {
        Change::read(reader, blocks.version(), limit)
    })?;
    let world = context.player.world();
    if !context.may(Permission::EntityManipulate) || !context.may_modify(&world, world.world_key())
    {
        return Ok(());
    }
    for mut change in changes {
        let Some(entity) = find(context, &world, change.uuid) else {
            continue;
        };
        if context.axiom.config.sanitize_entities {
            sanitize(&mut change.nbt);
        }
        if !change.nbt.is_empty() {
            merge_data(blocks.client(), &entity, &world, change.nbt);
        }
        if let Some(movement) = &change.movement {
            move_entity(&entity, &world, movement);
        }
        if can_change_passengers(&entity) {
            change_passengers(context, &world, &entity, change.passengers);
        }
    }
    Ok(())
}

/// Saves the entity, changes that and loads it again.
fn change_data(entity: &Arc<dyn EntityBase>, change: impl FnOnce(&mut NbtCompound)) {
    let mut nbt = NbtCompound::new();
    entity.write_nbt(&mut nbt);
    let mut removed: Vec<Box<str>> = nbt.child_tags.keys().cloned().collect();
    change(&mut nbt);
    removed.retain(|key| !nbt.has(key));
    entity.read_nbt_non_mut(&nbt);
    entity.remove_nbt(&removed);
}

fn merge_data(
    client: ClientVersion,
    entity: &Arc<dyn EntityBase>,
    world: &Arc<World>,
    changes: NbtCompound,
) {
    let base = entity.get_entity();
    let position = base.pos.load();
    let turns = changes.has("Rotation");
    change_data(entity, |nbt| {
        merge_from(client, nbt, changes);
        // Only a movement moves the entity.
        nbt.put("Pos", NbtTag::List(position_list(position)));
    });
    if turns && !base.has_vehicle() {
        base.teleport(
            base.pos.load(),
            Some(base.yaw.load()),
            Some(base.pitch.load()),
            world,
        );
    }
}

fn position_list(position: Vector3<f64>) -> Vec<NbtTag> {
    vec![position.x.into(), position.y.into(), position.z.into()]
}

fn move_entity(entity: &Arc<dyn EntityBase>, world: &Arc<World>, movement: &Movement) {
    let base = entity.get_entity();
    let current_yaw = base.yaw.load();
    let (position, yaw, pitch) = movement.target(base.pos.load(), current_yaw, base.pitch.load());
    if !position.is_finite() || !yaw.is_finite() || !pitch.is_finite() {
        return;
    }
    if base.has_vehicle() {
        base.set_rotation(yaw, pitch);
        return;
    }
    let mut nbt = NbtCompound::new();
    entity.write_nbt(&mut nbt);
    if hanging_yaw(base.entity_type, &nbt).is_none() {
        entity.teleport_with_cause(
            position,
            Some(yaw),
            Some(pitch),
            world.clone(),
            TeleportCause::Plugin,
        );
        return;
    }

    // Paintings and item frames belong to a block, so they load at their new place.
    let Some(position) = base.fire_teleport_event(position) else {
        return;
    };
    let mut turned = false;
    change_data(entity, |nbt| {
        turned = turn_hanging(base.entity_type, nbt, yaw - current_yaw);
        set_placement(nbt, position, yaw, pitch);
    });
    if turned {
        // The direction is only sent when the entity appears.
        world.entity_tracker.respawn_entity(entity, world);
    } else {
        base.teleport(base.pos.load(), Some(yaw), Some(pitch), world);
    }
}

fn can_change_passengers(entity: &Arc<dyn EntityBase>) -> bool {
    let entity_type = entity.get_entity().entity_type;
    entity_type.saveable && entity_type != &EntityType::PLAYER && entity_type != &EntityType::MARKER
}

fn change_passengers(
    context: Context,
    world: &World,
    vehicle: &Arc<dyn EntityBase>,
    change: Passengers,
) {
    let base = vehicle.get_entity();
    let find_passenger = |uuid| {
        find(context, world, uuid).filter(|passenger| {
            self_and_passengers(passenger)
                .iter()
                .all(can_change_passengers)
        })
    };
    match change {
        Passengers::Keep => {}
        Passengers::RemoveAll => {
            let passengers = base
                .passengers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            for passenger in passengers {
                passenger.get_entity().stop_riding();
            }
        }
        Passengers::Add(uuids) => {
            for passenger in uuids.into_iter().filter_map(find_passenger) {
                if !passenger.get_entity().has_vehicle() {
                    base.add_passenger_forced(vehicle.clone(), passenger);
                }
            }
        }
        Passengers::Remove(uuids) => {
            for passenger in uuids.into_iter().filter_map(find_passenger) {
                let rides_this = passenger
                    .get_entity()
                    .get_vehicle()
                    .is_some_and(|vehicle| vehicle.get_entity().entity_id == base.entity_id);
                if rides_this {
                    passenger.get_entity().stop_riding();
                }
            }
        }
    }
}
