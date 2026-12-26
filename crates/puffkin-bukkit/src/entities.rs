//! Entities, their properties, attributes and effects.

use std::sync::{Arc, PoisonError, atomic::Ordering::Relaxed};

use puffkin_core::{
    entity::{
        EntityBase,
        attributes::{Modifier, ModifierOperation},
        living::LivingEntity,
        mob::{
            Mob,
            spawn::{EntitySpawnReason, finalize_spawn},
        },
        player::{Player, PlayerWeather},
        r#type::{from_type, load_entity},
    },
    plugin::player::player_teleport::TeleportCause,
};
use puffkin_data::{damage::DamageType, entity::EntityType, potion::Effect};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{
    GameMode,
    math::{boundingbox::BoundingBox, vector3::Vector3},
};
use soulshale_abi::{
    Aabb, DataValue, Key, Location, Str, Uuid, Value, Vec3, WorldHandle,
    entities::{
        ActionSpec, AttributeModifier, AttributeValue, DamageSpec, EffectSpec, EntityInfo,
        SpawnSpec, attribute_op, effect_flag, entity_action, entity_limits, prop, teleport_flag,
    },
    key, status,
};
use soulshale_plugin_host::{
    Text,
    api::{self, Error, Result},
};

use crate::{
    convert,
    data_values::{self, ENTITY_ROOT},
    registry,
    values::{NO_VALUE, as_bool, as_f32, as_float, as_i32, boolean, float, id, int},
    world::WorldView,
};

pub fn living(entity: &dyn EntityBase) -> Result<&LivingEntity> {
    entity
        .get_living_entity()
        .ok_or_else(|| Error::invalid("not a living entity"))
}

fn of_kind(entity: &dyn EntityBase, kind: Option<&'static EntityType>) -> bool {
    kind.is_none_or(|kind| entity.get_entity().entity_type == kind)
}

/// The type a search asks for; none for any.
fn wanted(kind: Key) -> Result<Option<&'static EntityType>> {
    if kind == key::NONE {
        Ok(None)
    } else {
        registry::entity_type(kind).map(Some)
    }
}

fn info(entity: &dyn EntityBase) -> Result<EntityInfo> {
    let entity = entity.get_entity();
    Ok(EntityInfo {
        uuid: convert::abi_uuid(entity.entity_uuid),
        pos: convert::abi_vec(entity.pos.load()),
        yaw: entity.yaw.load(),
        pitch: entity.pitch.load(),
        kind: convert::key(entity.entity_type.resource_name)?,
    })
}

/// Writes as many entities as `found` holds and answers how many there are.
fn write_found(entities: &[Arc<dyn EntityBase>], found: &mut [EntityInfo]) -> Result<u32> {
    for (entity, found) in entities.iter().zip(found) {
        *found = info(entity.as_ref())?;
    }
    Ok(convert::count(entities.len()))
}

fn not_a_player(entity: &dyn EntityBase) -> Result<()> {
    if entity.get_player().is_some() {
        return Err(Error::invalid("not for players"));
    }
    Ok(())
}

const fn operation(operation: ModifierOperation) -> u32 {
    match operation {
        ModifierOperation::Add => attribute_op::ADD_VALUE,
        ModifierOperation::MultiplyBase => attribute_op::ADD_MULTIPLIED_BASE,
        ModifierOperation::MultiplyTotal => attribute_op::ADD_MULTIPLIED_TOTAL,
    }
}

/// Vanilla's bounds of a player's food level and exhaustion.
const MAX_FOOD: i32 = 20;
const MAX_EXHAUSTION: f32 = 40.0;

fn player_property(player: &Player, prop: u32) -> Result<Value> {
    let abilities = || {
        player
            .abilities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    };
    Ok(match prop {
        prop::PLAYER_FOOD => int(player.get_food_level()),
        prop::PLAYER_SATURATION => float(player.get_saturation()),
        prop::PLAYER_EXHAUSTION => float(player.get_exhaustion()),
        prop::PLAYER_XP_LEVEL => int(player.get_experience_level()),
        prop::PLAYER_XP_PROGRESS => float(player.get_experience_progress()),
        prop::PLAYER_XP_TOTAL => int(player.get_total_experience()),
        prop::PLAYER_GAME_MODE => int(convert::abi_game_mode(player.gamemode.load())),
        prop::PLAYER_FLYING => boolean(abilities().flying),
        prop::PLAYER_MAY_FLY => boolean(abilities().allow_flying),
        prop::PLAYER_FLY_SPEED => float(abilities().fly_speed),
        prop::PLAYER_WALK_SPEED => float(abilities().walk_speed),
        prop::PLAYER_SELECTED_SLOT => int(player.inventory().get_selected_slot()),
        prop::PLAYER_TIME_FIXED => boolean(!player.is_player_time_relative()),
        prop::PLAYER_WEATHER => int(match player.get_player_weather() {
            None => 0,
            Some(PlayerWeather::Clear) => 1,
            Some(PlayerWeather::Downfall) => 2,
        }),
        _ => return Err(Error::unsupported()),
    })
}

fn set_player_property(player: &Arc<Player>, prop: u32, value: &Value) -> Result<()> {
    match prop {
        prop::PLAYER_FOOD => {
            let food = as_i32(value)?.clamp(0, MAX_FOOD);
            player
                .hunger_manager
                .set_level(u8::try_from(food).unwrap_or_default());
            player.send_health();
        }
        prop::PLAYER_SATURATION => player.set_saturation(as_f32(value)?.max(0.0)),
        prop::PLAYER_EXHAUSTION => {
            player.set_exhaustion(as_f32(value)?.clamp(0.0, MAX_EXHAUSTION));
        }
        prop::PLAYER_XP_LEVEL => player.set_experience_level(as_i32(value)?.max(0), true),
        prop::PLAYER_XP_PROGRESS => player.set_experience_progress(as_f32(value)?),
        prop::PLAYER_GAME_MODE => {
            let mode = GameMode::try_from(as_i32(value)?)
                .map_err(|()| Error::invalid("no such game mode"))?;
            player.set_gamemode(mode);
        }
        prop::PLAYER_FLYING => player.set_flying(as_bool(value)?),
        prop::PLAYER_MAY_FLY => {
            let may_fly = as_bool(value)?;
            player.set_allow_flight(may_fly);
            if !may_fly {
                player.set_flying(false);
            }
        }
        prop::PLAYER_FLY_SPEED => player.set_fly_speed(as_f32(value)?.clamp(-1.0, 1.0)),
        prop::PLAYER_WALK_SPEED => player.set_walk_speed(as_f32(value)?.clamp(-1.0, 1.0)),
        prop::PLAYER_WEATHER => match as_i32(value)? {
            1 => player.set_player_weather(PlayerWeather::Clear),
            2 => player.set_player_weather(PlayerWeather::Downfall),
            _ => player.reset_player_weather(),
        },
        _ => return Err(Error::unsupported()),
    }
    Ok(())
}

pub fn attribute_value(entity: &dyn EntityBase, attribute: Key) -> Result<AttributeValue> {
    let attribute = registry::attribute(attribute)?;
    let living = living(entity)?;
    let has = |a: &(puffkin_data::attributes::Attributes, f64)| a.0.id == attribute.id;
    let own = entity.get_entity().entity_type.attributes.iter().any(has);
    let added = || {
        living
            .attributes
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&attribute.id)
    };
    if !own && !added() {
        return Err(Error::not_found("the entity has no such attribute"));
    }
    Ok(AttributeValue {
        base: living.get_attribute_base(attribute),
        value: living.get_attribute_value(attribute),
    })
}

/// Settings the server has no switch for, at the value it always behaves by. Plugins may read
/// them and set just that value.
const fn fixed(prop: u32) -> Option<i64> {
    Some(match prop {
        prop::VISIBLE_BY_DEFAULT
        | prop::COLLIDABLE
        | prop::AWARE
        | prop::SAVED
        | prop::MOB_PICKUP
        | prop::ARMOR_STAND_TICKS
        | prop::ARMOR_STAND_MOVES
        | prop::BURNS_IN_DAY
        | prop::PLAYER_AFFECTS_SPAWNING => 1,
        prop::MAX_NO_DAMAGE_TICKS => 20,
        prop::PLAYER_VIEW_DISTANCE
        | prop::PLAYER_SIMULATION_DISTANCE
        | prop::PLAYER_FLYING_FALL_DAMAGE
        | prop::DESPAWN_IN_PEACEFUL
        | prop::FRICTION_STATE => -1,
        prop::PLAYER_SATURATED_REGEN_RATE => 10,
        prop::PLAYER_UNSATURATED_REGEN_RATE => 80,
        _ => return None,
    })
}

pub fn property(base: &dyn EntityBase, prop: u32) -> Result<Value> {
    if let (Some(player), prop::PLAYER_FOOD..=prop::PLAYER_STARVATION_RATE, None) =
        (base.get_player(), prop, fixed(prop))
    {
        return player_property(player, prop);
    }
    let entity = base.get_entity();
    let mob = || {
        base.get_mob()
            .map(Mob::get_mob_entity)
            .ok_or_else(|| Error::invalid("not a mob"))
    };
    Ok(match prop {
        prop::HEALTH => float(living(base)?.health.load()),
        prop::MAX_HEALTH => float(living(base)?.get_max_health()),
        prop::ABSORPTION => float(living(base)?.get_absorption()),
        prop::FIRE_TICKS => int(entity.fire_ticks.load(Relaxed)),
        prop::FREEZE_TICKS => int(entity.get_frozen_ticks()),
        prop::AIR => int(entity.air_supply.load(Relaxed)),
        prop::MAX_AIR => int(base.get_max_air_supply()),
        prop::FALL_DISTANCE => float(entity.fall_distance.load()),
        prop::NO_GRAVITY => boolean(entity.has_no_gravity()),
        prop::SILENT => boolean(entity.is_silent()),
        prop::GLOWING => boolean(entity.has_glowing_tag.load(Relaxed)),
        prop::INVULNERABLE => boolean(entity.invulnerable.load(Relaxed)),
        prop::NO_AI => boolean(mob()?.is_no_ai()),
        prop::PERSISTENT => boolean(mob()?.persistence_required.load(Relaxed)),
        prop::CUSTOM_NAME_VISIBLE => boolean(entity.custom_name_visible.load(Relaxed)),
        prop::INVISIBLE => boolean(entity.invisible.load(Relaxed)),
        prop::ON_GROUND => boolean(entity.on_ground.load(Relaxed)),
        prop::AGE => int(entity.age.load(Relaxed)),
        prop::TICKS_LIVED => int(entity.tick_count.load(Relaxed)),
        prop::PORTAL_COOLDOWN => int(entity.portal_cooldown.load(Relaxed)),
        prop::SNEAKING => boolean(entity.is_sneaking()),
        prop::SPRINTING => boolean(entity.is_sprinting()),
        prop::NETWORK_ID => int(entity.entity_id),
        prop::WIDTH => float(entity.entity_dimension.load().width),
        prop::HEIGHT => float(entity.entity_dimension.load().height),
        prop::YAW => float(entity.yaw.load()),
        prop::PITCH => float(entity.pitch.load()),
        prop::HEAD_YAW => float(entity.head_yaw.load()),
        prop::BODY_YAW => float(entity.body_yaw.load()),
        prop::POSE => int(entity.pose.load() as i32),
        prop::NO_DAMAGE_TICKS => int(living(base)?.hurt_cooldown.load(Relaxed)),
        prop::LAST_DAMAGE => float(living(base)?.last_damage_taken.load()),
        prop::GLIDING => boolean(entity.is_fall_flying()),
        prop::SWIMMING => boolean(entity.is_swimming()),
        prop::NO_PHYSICS => boolean(entity.no_physics.load(Relaxed)),
        prop::DEFAULT_GRAVITY => float(base.get_default_gravity()),
        prop::JUMPING => boolean(living(base)?.jumping.load(Relaxed)),
        prop::NO_ACTION_TICKS => int(living(base)?.no_action_time.load(Relaxed)),
        prop::KILLER => id(living(base)?.last_hurt_by_player.load()),
        _ => int(fixed(prop).ok_or_else(Error::unsupported)?),
    })
}

pub fn set_property(base: &dyn EntityBase, prop: u32, value: &Value) -> Result<()> {
    let entity = base.get_entity();
    match prop {
        prop::HEALTH => {
            let living = living(base)?;
            let health = as_f32(value)?.clamp(0.0, living.get_max_health());
            if health <= 0.0 {
                base.kill(base);
            } else {
                living.set_health(health);
            }
        }
        prop::ABSORPTION => living(base)?.set_absorption(as_f32(value)?.max(0.0)),
        prop::FIRE_TICKS => {
            let ticks = as_i32(value)?;
            entity.fire_ticks.store(ticks, Relaxed);
            entity.set_on_fire(ticks > 0);
        }
        prop::FREEZE_TICKS => entity.set_frozen_ticks(as_i32(value)?),
        prop::AIR => entity.set_air_supply(as_i32(value)?),
        prop::FALL_DISTANCE => entity.fall_distance.store(as_float(value)?),
        prop::NO_GRAVITY => entity.set_has_no_gravity(as_bool(value)?),
        prop::SILENT => entity.set_silent(as_bool(value)?),
        prop::GLOWING => entity.set_glowing(as_bool(value)?),
        prop::INVULNERABLE => entity.set_invulnerable(as_bool(value)?),
        prop::NO_AI | prop::PERSISTENT => {
            let mob = base
                .get_mob()
                .ok_or_else(|| Error::invalid("not a mob"))?
                .get_mob_entity();
            if prop == prop::NO_AI {
                mob.set_no_ai(as_bool(value)?);
            } else {
                mob.persistence_required.store(as_bool(value)?, Relaxed);
            }
        }
        prop::CUSTOM_NAME_VISIBLE => entity.set_custom_name_visible(as_bool(value)?),
        prop::INVISIBLE => entity.set_invisible(as_bool(value)?),
        prop::AGE => entity.set_age(as_i32(value)?),
        prop::TICKS_LIVED => entity.tick_count.store(as_i32(value)?, Relaxed),
        prop::PORTAL_COOLDOWN => entity
            .portal_cooldown
            .store(u32::try_from(as_i32(value)?).unwrap_or(0), Relaxed),
        prop::SNEAKING => entity.set_sneaking(as_bool(value)?),
        prop::SPRINTING => base.set_sprinting(as_bool(value)?),
        prop::YAW => entity.set_rotation(as_f32(value)?, entity.pitch.load()),
        prop::PITCH => entity.set_rotation(entity.yaw.load(), as_f32(value)?),
        prop::HEAD_YAW => entity.head_yaw.store(as_f32(value)?),
        prop::BODY_YAW => entity.body_yaw.store(as_f32(value)?),
        prop::NO_DAMAGE_TICKS => living(base)?.hurt_cooldown.store(as_i32(value)?, Relaxed),
        prop::LAST_DAMAGE => living(base)?.last_damage_taken.store(as_f32(value)?),
        prop::GLIDING => entity.set_fall_flying(as_bool(value)?),
        prop::SWIMMING => entity.set_swimming(as_bool(value)?),
        prop::NO_PHYSICS => entity.no_physics.store(as_bool(value)?, Relaxed),
        prop::JUMPING => living(base)?.jumping.store(as_bool(value)?, Relaxed),
        prop::NO_ACTION_TICKS => living(base)?.no_action_time.store(as_i32(value)?, Relaxed),
        _ if fixed(prop)
            .is_some_and(|fixed| as_i32(value).is_ok_and(|set| i64::from(set) == fixed)) => {}
        _ => return Err(Error::unsupported()),
    }
    Ok(())
}

impl WorldView {
    fn new_entity(&self, kind: &'static EntityType, pos: Vec3) -> Arc<dyn EntityBase> {
        let pos = convert::vector(pos);
        let entity = from_type(kind, pos, &self.world, uuid::Uuid::new_v4());
        entity.get_entity().set_pos(pos);
        finalize_spawn(&entity, &self.world, EntitySpawnReason::Command, None);
        entity
    }

    fn add_entity(&self, entity: Arc<dyn EntityBase>, spec: &SpawnSpec) -> Result<Uuid> {
        entity.get_entity().set_pos(convert::vector(spec.pos));
        entity.get_entity().set_rotation(spec.yaw, spec.pitch);
        let id = entity.get_entity().entity_uuid;
        if !self.world.spawn_entity(entity) {
            return Err(Error::new(status::DENIED, "the spawn was cancelled"));
        }
        Ok(convert::abi_uuid(id))
    }

    fn entity_nbt(&self, entity: Uuid) -> Result<NbtCompound> {
        let mut nbt = NbtCompound::new();
        self.entity(entity)?.write_nbt(&mut nbt);
        Ok(nbt)
    }

    /// As `/data merge entity`.
    fn merge_entity(&self, entity: Uuid, change: &NbtCompound) -> Result<()> {
        let entity = self.entity(entity)?;
        not_a_player(entity.as_ref())?;
        let mut nbt = NbtCompound::new();
        entity.write_nbt(&mut nbt);
        nbt.merge(change);
        entity.read_nbt_non_mut(&nbt);
        Ok(())
    }

    fn entities_in(&self, area: &Aabb, kind: Key) -> Result<Vec<Arc<dyn EntityBase>>> {
        let kind = wanted(kind)?;
        let (min, max) = (convert::vector(area.min), convert::vector(area.max));
        let side = max.sub(&min);
        if [side.x, side.y, side.z]
            .iter()
            .any(|side| *side > f64::from(entity_limits::MAX_BOX_SIDE))
        {
            return Err(Error::new(status::LIMIT, "the box is too large"));
        }
        let mut found = self.world.get_all_at_box(&BoundingBox::new(min, max));
        found.retain(|entity| of_kind(entity.as_ref(), kind));
        Ok(found)
    }

    fn all_entities(&self) -> Vec<Arc<dyn EntityBase>> {
        let players = self.world.players.load();
        let players = players
            .iter()
            .map(|player| player.clone() as Arc<dyn EntityBase>);
        self.world
            .entities
            .load()
            .iter()
            .cloned()
            .chain(players)
            .collect()
    }

    fn teleport_entity(&self, entity: Uuid, to: &Location, flags: u32) -> Result<()> {
        let entity = self.entity(entity)?;
        let world = self.game.world(to.world)?;
        let base = entity.get_entity();
        if flags & teleport_flag::VEHICLE == 0
            && let Some(vehicle) = base.get_vehicle()
        {
            vehicle.get_entity().remove_passenger(base.entity_id);
        }
        let motion = base.velocity.load();
        let keep = |flag, value| if flags & flag == 0 { 0.0 } else { value };
        entity.teleport_with_cause(
            convert::vector(to.pos),
            Some(to.yaw),
            Some(to.pitch),
            world,
            TeleportCause::Plugin,
        );
        let kept = Vector3::new(
            keep(teleport_flag::VELOCITY_X, motion.x),
            keep(teleport_flag::VELOCITY_Y, motion.y),
            keep(teleport_flag::VELOCITY_Z, motion.z),
        );
        if entity.get_player().is_none() || kept.length_squared() > 0.0 {
            base.set_velocity(kept);
        }
        Ok(())
    }
}

impl api::EntitiesRead for WorldView {
    fn location(&self, entity: Uuid) -> Result<Location> {
        let entity = self.entity(entity)?;
        let entity = entity.get_entity();
        Ok(Location {
            world: self.game.handle(&self.world),
            pos: convert::abi_vec(entity.pos.load()),
            yaw: entity.yaw.load(),
            pitch: entity.pitch.load(),
        })
    }

    fn kind(&self, entity: Uuid) -> Result<Key> {
        convert::key(self.entity(entity)?.get_entity().entity_type.resource_name)
    }

    fn near(
        &self,
        _: WorldHandle,
        center: Vec3,
        radius: f64,
        kind: Key,
        out: &mut dyn FnMut(&Uuid),
    ) -> Result<()> {
        let kind = wanted(kind)?;
        let center = convert::vector(center);
        let distance = |entity: &Arc<dyn EntityBase>| {
            entity
                .get_entity()
                .pos
                .load()
                .squared_distance_to_vec(&center)
        };
        let mut found: Vec<_> = self
            .all_entities()
            .into_iter()
            .filter(|entity| of_kind(entity.as_ref(), kind))
            .map(|entity| (distance(&entity), entity.get_entity().entity_uuid))
            .filter(|(distance, _)| *distance <= radius * radius)
            .collect();
        found.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        for (_, id) in found {
            out(&convert::abi_uuid(id));
        }
        Ok(())
    }

    fn in_box(
        &self,
        _: WorldHandle,
        area: Aabb,
        kind: Key,
        out: &mut dyn FnMut(&EntityInfo),
    ) -> Result<()> {
        for entity in self.entities_in(&area, kind)? {
            out(&info(entity.as_ref())?);
        }
        Ok(())
    }

    fn in_box_into(
        &self,
        _: WorldHandle,
        area: Aabb,
        kind: Key,
        found: &mut [EntityInfo],
    ) -> Result<u32> {
        write_found(&self.entities_in(&area, kind)?, found)
    }

    fn all_into(&self, _: WorldHandle, kind: Key, found: &mut [EntityInfo]) -> Result<u32> {
        let kind = wanted(kind)?;
        let mut entities = self.all_entities();
        entities.retain(|entity| of_kind(entity.as_ref(), kind));
        write_found(&entities, found)
    }

    fn get(&self, entity: Uuid, prop: u32) -> Result<Value> {
        property(self.entity(entity)?.as_ref(), prop)
    }

    fn get_many(&self, entity: Uuid, props: &[u32], out: &mut [Value]) -> Result<()> {
        let entity = self.entity(entity)?;
        for (prop, out) in props.iter().zip(out) {
            *out = property(entity.as_ref(), *prop).unwrap_or(NO_VALUE);
        }
        Ok(())
    }

    fn name(&self, entity: Uuid) -> Result<String> {
        self.entity(entity)?
            .get_entity()
            .custom_name
            .load()
            .as_ref()
            .as_ref()
            .map(convert::json)
            .ok_or_else(|| Error::not_found("no custom name"))
    }

    fn passengers(&self, entity: Uuid, out: &mut dyn FnMut(&Uuid)) -> Result<()> {
        let entity = self.entity(entity)?;
        let passengers = entity
            .get_entity()
            .passengers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for passenger in passengers {
            out(&convert::abi_uuid(passenger.get_entity().entity_uuid));
        }
        Ok(())
    }

    fn vehicle(&self, entity: Uuid) -> Result<Uuid> {
        let vehicle = self.entity(entity)?.get_entity().get_vehicle();
        Ok(convert::abi_uuid(
            vehicle.map_or_else(uuid::Uuid::nil, |v| v.get_entity().entity_uuid),
        ))
    }

    fn velocity(&self, entity: Uuid) -> Result<Vec3> {
        Ok(convert::abi_vec(
            self.entity(entity)?.get_entity().velocity.load(),
        ))
    }

    fn attribute(&self, entity: Uuid, attribute: Key) -> Result<AttributeValue> {
        attribute_value(self.entity(entity)?.as_ref(), attribute)
    }

    fn viewers(&self, entity: Uuid, out: &mut dyn FnMut(&Uuid)) -> Result<()> {
        let id = self.entity(entity)?.get_entity().entity_id;
        let Some(tracked) = self.world.entity_tracker.get_tracked_entity(id) else {
            return Ok(());
        };
        for player in self.world.players.load().iter() {
            if tracked.is_seen_by(&player.gameprofile.id) {
                out(&convert::abi_uuid(player.gameprofile.id));
            }
        }
        Ok(())
    }

    fn modifiers(
        &self,
        entity: Uuid,
        attribute: Key,
        out: &mut dyn FnMut(&AttributeModifier),
    ) -> Result<()> {
        let attribute = registry::attribute(attribute)?;
        let entity = self.entity(entity)?;
        let modifiers = living(entity.as_ref())?
            .attributes
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&attribute.id)
            .map(|instance| instance.modifiers.clone())
            .unwrap_or_default();
        for modifier in modifiers {
            out(&AttributeModifier {
                id: Str::new(&modifier.id),
                amount: modifier.amount,
                operation: operation(modifier.operation),
            });
        }
        Ok(())
    }

    fn nbt(&self, entity: Uuid) -> Result<String> {
        Ok(self.entity_nbt(entity)?.to_string())
    }

    fn nbt_bytes(&self, entity: Uuid) -> Result<Vec<u8>> {
        self.entity_nbt(entity).map(convert::nbt_bytes)
    }

    fn data(&self, entity: Uuid, key: &str, out: &mut dyn FnMut(&DataValue)) -> Result<()> {
        let entity = self.entity(entity)?;
        let data = entity
            .get_entity()
            .custom_data
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        data_values::get(Some(&data), ENTITY_ROOT, key, out)
    }

    fn data_keys(&self, entity: Uuid, out: &mut dyn FnMut(&Str)) -> Result<()> {
        let entity = self.entity(entity)?;
        let data = entity
            .get_entity()
            .custom_data
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        data_values::keys(Some(&data), ENTITY_ROOT, out);
        Ok(())
    }
}

impl api::EntitiesWrite for WorldView {
    fn teleport(&mut self, entity: Uuid, to: &Location) -> Result<()> {
        self.teleport_entity(entity, to, 0)
    }

    fn teleport_with(&mut self, entity: Uuid, to: &Location, flags: u32) -> Result<()> {
        self.teleport_entity(entity, to, flags)
    }

    fn set_velocity(&mut self, entity: Uuid, velocity: Vec3) -> Result<()> {
        let entity = self.entity(entity)?;
        let velocity = convert::vector(velocity);
        if let Some(player) = entity.get_player() {
            player.set_velocity(velocity);
        } else {
            entity.get_entity().set_velocity(velocity);
        }
        Ok(())
    }

    fn spawn(&mut self, _: WorldHandle, spec: &SpawnSpec) -> Result<Uuid> {
        let kind = registry::entity_type(spec.kind)?;
        if !kind.summonable {
            return Err(Error::invalid("entities of this type can't be summoned"));
        }
        let nbt = convert::str_of(&spec.nbt)?;
        if !nbt.is_empty() {
            let nbt = convert::snbt_compound(nbt)?;
            let entity = load_entity(kind, convert::vector(spec.pos), &nbt, &self.world);
            return self.add_entity(entity, spec);
        }
        let entity = self.new_entity(kind, spec.pos);
        self.add_entity(entity, spec)
    }

    fn prepare_mob(&mut self, _: WorldHandle, kind: Key, pos: Vec3) -> Result<u64> {
        let mob = self.new_entity(registry::entity_type(kind)?, pos);
        Ok(self.game.drafts.add(mob))
    }

    fn spawn_prepared(&mut self, _: WorldHandle, draft: u64, spec: &SpawnSpec) -> Result<Uuid> {
        let draft = self
            .game
            .drafts
            .take(draft)
            .ok_or_else(|| Error::not_found("no such prepared mob"))?;
        // An entity's UUID is fixed, and the spawn data names the one to use
        let mut nbt = NbtCompound::new();
        draft.write_nbt(&mut nbt);
        let given = convert::snbt_compound(convert::str_of(&spec.nbt)?)?;
        nbt.child_tags.extend(given.child_tags);
        let draft = draft.get_entity();
        let pos = convert::vector(spec.pos);
        let entity = load_entity(draft.entity_type, pos, &nbt, &self.world);
        entity
            .get_entity()
            .set_invisible(draft.invisible.load(Relaxed));
        self.add_entity(entity, spec)
    }

    fn touch_attribute(&mut self, entity: Uuid, attribute: Key) -> Result<()> {
        attribute_value(self.entity(entity)?.as_ref(), attribute).map(drop)
    }

    fn act(&mut self, entity: Uuid, spec: &ActionSpec) -> Result<Value> {
        match spec.action {
            entity_action::RESET_ATTACK_STRENGTH => {
                self.player(entity)?.reset_attack_strength_ticker();
            }
            entity_action::PLAYER_WAKE_UP => {
                let player = self.player(entity)?;
                let slept = player.is_sleeping();
                if slept {
                    player.stop_sleep_in_bed(true, spec.arg == 1);
                }
                return Ok(boolean(slept));
            }
            _ => return Err(Error::unsupported()),
        }
        Ok(boolean(true))
    }

    fn remove(&mut self, entity: Uuid) -> Result<()> {
        let entity = self.entity(entity)?;
        not_a_player(entity.as_ref())?;
        self.world.remove_entity(entity.as_ref());
        Ok(())
    }

    fn set(&mut self, entity: Uuid, prop: u32, value: &Value) -> Result<()> {
        if let (prop::PLAYER_FOOD..=prop::PLAYER_STARVATION_RATE, None) = (prop, fixed(prop)) {
            return set_player_property(&self.player(entity)?, prop, value);
        }
        set_property(self.entity(entity)?.as_ref(), prop, value)
    }

    fn set_name(&mut self, entity: Uuid, name: Text<'_>) -> Result<()> {
        let entity = self.entity(entity)?;
        match convert::optional_text(name) {
            Some(name) => entity.set_custom_name(name),
            None => entity.get_entity().clear_custom_name(),
        }
        Ok(())
    }

    fn mount(&mut self, entity: Uuid, vehicle: Uuid) -> Result<()> {
        let (entity, vehicle) = (self.entity(entity)?, self.entity(vehicle)?);
        if let Some(old) = entity.get_entity().get_vehicle() {
            old.get_entity()
                .remove_passenger(entity.get_entity().entity_id);
        }
        let mounted = vehicle
            .get_entity()
            .add_passenger_forced(vehicle.clone(), entity);
        if !mounted {
            return Err(Error::new(status::DENIED, "the entity can't ride there"));
        }
        Ok(())
    }

    fn dismount(&mut self, entity: Uuid) -> Result<()> {
        let entity = self.entity(entity)?;
        if let Some(vehicle) = entity.get_entity().get_vehicle() {
            vehicle
                .get_entity()
                .remove_passenger(entity.get_entity().entity_id);
        }
        Ok(())
    }

    fn set_attribute_base(&mut self, entity: Uuid, attribute: Key, base: f64) -> Result<()> {
        let attribute = registry::attribute(attribute)?;
        living(self.entity(entity)?.as_ref())?.set_attribute_base(attribute, base);
        Ok(())
    }

    fn add_modifier(
        &mut self,
        entity: Uuid,
        attribute: Key,
        modifier: &AttributeModifier,
    ) -> Result<()> {
        let attribute = registry::attribute(attribute)?;
        let modifier = Modifier {
            id: convert::str_of(&modifier.id)?.to_owned(),
            amount: modifier.amount,
            operation: match modifier.operation {
                attribute_op::ADD_VALUE => ModifierOperation::Add,
                attribute_op::ADD_MULTIPLIED_BASE => ModifierOperation::MultiplyBase,
                attribute_op::ADD_MULTIPLIED_TOTAL => ModifierOperation::MultiplyTotal,
                _ => return Err(Error::invalid("no such operation")),
            },
        };
        living(self.entity(entity)?.as_ref())?.update_attribute(attribute, |instance| {
            instance.add_or_replace_permanent_modifier(modifier);
        });
        Ok(())
    }

    fn remove_modifier(&mut self, entity: Uuid, attribute: Key, id: &str) -> Result<()> {
        let attribute = registry::attribute(attribute)?;
        living(self.entity(entity)?.as_ref())?
            .update_attribute(attribute, |instance| instance.remove_modifier(id));
        Ok(())
    }

    fn add_effect(&mut self, entity: Uuid, spec: &EffectSpec) -> Result<()> {
        let effect = Effect {
            effect_type: registry::effect(spec.effect)?,
            duration: spec.duration_ticks,
            amplifier: u8::try_from(spec.amplifier.clamp(0, 255)).unwrap_or(0),
            ambient: spec.flags & effect_flag::AMBIENT != 0,
            show_particles: spec.flags & effect_flag::HIDE_PARTICLES == 0,
            show_icon: spec.flags & effect_flag::HIDE_ICON == 0,
            blend: false,
        };
        let entity = self.entity(entity)?;
        if let Some(player) = entity.get_player() {
            player.add_effect(effect);
        } else {
            living(entity.as_ref())?.add_effect(effect);
        }
        Ok(())
    }

    fn remove_effect(&mut self, entity: Uuid, effect: Key) -> Result<()> {
        let effect = registry::effect(effect)?;
        let entity = self.entity(entity)?;
        if let Some(player) = entity.get_player() {
            player.remove_effect(effect);
        } else {
            living(entity.as_ref())?.remove_effect(effect);
        }
        Ok(())
    }

    fn damage(&mut self, entity: Uuid, amount: f32, source: &DamageSpec) -> Result<bool> {
        let kind = if source.kind == key::NONE {
            DamageType::GENERIC
        } else {
            DamageType::from_name(convert::short_name(source.kind)?)
                .ok_or_else(|| Error::not_found("no such damage type"))?
        };
        let entity = self.entity(entity)?;
        let causing = self.entity(source.causing).ok();
        let direct = self.entity(source.direct).ok();
        Ok(entity.damage_with_context(
            entity.as_ref(),
            amount,
            kind,
            (source.has_pos != 0).then(|| convert::vector(source.pos)),
            direct.as_deref().or(causing.as_deref()),
            causing.as_deref(),
        ))
    }

    fn merge_nbt(&mut self, entity: Uuid, snbt: &str) -> Result<()> {
        self.merge_entity(entity, &convert::snbt_compound(snbt)?)
    }

    fn merge_nbt_bytes(&mut self, entity: Uuid, nbt: &[u8]) -> Result<()> {
        self.merge_entity(entity, &convert::nbt(nbt)?)
    }

    fn load_nbt_bytes(&mut self, entity: Uuid, nbt: &[u8]) -> Result<()> {
        let nbt = convert::nbt(nbt)?;
        let entity = self.entity(entity)?;
        not_a_player(entity.as_ref())?;
        let kind = convert::qualified(entity.get_entity().entity_type.resource_name);
        if nbt
            .get_string("id")
            .is_some_and(|id| convert::qualified(id) != kind)
        {
            return Err(Error::invalid("the data is of another entity type"));
        }
        entity.read_nbt_non_mut(&nbt);
        Ok(())
    }

    fn set_data(&mut self, entity: Uuid, key: &str, value: &DataValue) -> Result<()> {
        let value = data_values::read(value)?;
        let entity = self.entity(entity)?;
        let mut data = entity
            .get_entity()
            .custom_data
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        data_values::set(&mut data, ENTITY_ROOT, key, Some(value));
        Ok(())
    }

    fn remove_data(&mut self, entity: Uuid, key: &str) -> Result<()> {
        let entity = self.entity(entity)?;
        let mut data = entity
            .get_entity()
            .custom_data
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        data_values::set(&mut data, ENTITY_ROOT, key, None);
        Ok(())
    }
}
