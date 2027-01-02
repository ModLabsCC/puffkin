//! Shows Java players the look that packs give their mobs, see [`puffkin_data::custom_mob`].
//!
//! A client has the mob of the game that the added one works like, but invisible. Item displays
//! ride it, one for each part of the look, so they move as smoothly as the mob itself. The world
//! doesn't know them. They have the ids after the one of the mob.

use std::{
    f32::consts::FRAC_PI_2,
    sync::{Mutex, MutexGuard, PoisonError, atomic::Ordering::Relaxed},
};

use bytes::Bytes;
use puffkin_data::{
    BlockStateId,
    custom_mob::{JavaLook, Movement, Part},
    data_component_impl::{CustomModelDataImpl, ItemModelImpl},
    entity::{EntityPose, EntityType},
    item::Item,
    item_stack::ItemStack,
    tracked_data::{entity::DATA_SHARED_FLAGS_ID, item_display},
};
use puffkin_protocol::{
    VarInt,
    codec::item_stack_seralizer::ItemStackSerializer,
    java::client::play::{CSetEntityMetadata, CSpawnEntity, CUpdateEntityRot, Metadata},
};
use puffkin_util::{
    math::{pack_degrees, quaternion::Quaternion, vector3::Vector3, wrap_degrees},
    text::TextComponent,
};
use uuid::Uuid;

use super::block_displays::{METADATA_END, encode, pack_light, serializer, write};
use crate::entity::{
    Entity, EntityBase, Flag, attachment_point,
    decoration::display::QuaternionfSerializer,
    living::LivingEntity,
    player::{Player, entity_texts::write_name},
    seat_behind_passengers,
};
use crate::net::java::JavaClient;

/// Ticks between two poses. Clients fill them in.
const TICKS_BETWEEN_POSES: u32 = 3;
/// Times 64 blocks, as far as clients get mobs at most.
const VIEW_RANGE: f32 = 2.0;
const PIXELS: f32 = 16.0;
/// Where a mob stands in its models, and what a client puts in the middle of a display.
const FEET: [f32; 3] = [8.0, 0.0, 8.0];
const MIDDLE: [f32; 3] = [8.0, 8.0, 8.0];
/// The light is the one of the place where the display is.
const LIGHT_OF_PLACE: i32 = -1;
/// What a model can be tinted with.
const WHITE: i32 = 0xFF_FF_FF;
const RED: i32 = 0xFF_66_66;
/// Vanilla `LivingEntity.hurtDuration`, and the ticks without damage that start with it.
const HURT_TICKS: i32 = 10;
const INVULNERABLE_TICKS: i32 = 20;
/// Slower ones stand still.
const LOWEST_WALK_SPEED: f32 = 0.02;

/// Whether `player` sees the displays of a mob, not its base.
pub fn sees_displays(player: &Player, mob: &Entity) -> bool {
    mob.entity_type.java_look().is_some()
        && (player.client.java()).is_some_and(JavaClient::knows_item_models)
}

/// The ids of the displays of an entity, if there are any.
pub fn display_ids(entity: &Entity) -> impl Iterator<Item = i32> + use<> {
    let first = entity.entity_id + 1;
    (0..display_count(entity.entity_type)).map(move |index| first + index)
}

pub fn display_count(entity_type: &EntityType) -> i32 {
    (entity_type.java_look()).map_or(0, |look| look.parts.len() as i32)
}

/// Vanilla `WalkAnimationState`, which only clients have there.
#[derive(Default)]
struct Walk {
    /// Where the mob was in the last tick.
    last_position: Option<Vector3<f64>>,
    position: f32,
    speed: f32,
}

impl Walk {
    fn tick(&mut self, mob: &dyn EntityBase) {
        let position = mob.get_entity().pos.load();
        let last = self.last_position.replace(position).unwrap_or(position);
        let living = mob.get_living_entity();
        if mob.is_passenger() || living.is_some_and(LivingEntity::is_dead_or_dying) {
            self.speed = 0.0;
            return;
        }
        let distance = (position.x - last.x).hypot(position.z - last.z) as f32;
        self.speed += ((distance * 4.0).min(1.0) - self.speed) * 0.4;
        let is_baby = living.is_some_and(LivingEntity::is_baby);
        self.position += self.speed * if is_baby { 3.0 } else { 1.0 };
    }

    fn is_moving(&self) -> bool {
        self.speed > LOWEST_WALK_SPEED
    }

    /// The angle of a leg, as in `HumanoidModel.setupAnim`.
    fn swing(&self) -> f32 {
        if self.is_moving() {
            (self.position * 0.6662).cos() * 1.4 * self.speed
        } else {
            0.0
        }
    }
}

/// What a model can tell apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mood {
    is_hidden: bool,
    is_hurt: bool,
    is_moving: bool,
    is_baby: bool,
    is_attacking: bool,
}

impl Mood {
    fn item(self, part: &Part) -> ItemStack {
        if self.is_hidden {
            return ItemStack::EMPTY.clone();
        }
        let mut item = ItemStack::new(1, &Item::PAPER);
        item.set_data_component(ItemModelImpl {
            id: part.model.to_string().into(),
        });
        item.set_data_component(CustomModelDataImpl {
            floats: Vec::new(),
            flags: vec![
                self.is_moving,
                self.is_attacking,
                self.is_hurt,
                self.is_baby,
            ],
            strings: Vec::new(),
            colors: vec![if self.is_hurt { RED } else { WHITE }],
        });
        item
    }
}

/// How a part is turned, and where its middle is from the display on.
#[derive(Clone, Debug, PartialEq)]
struct Pose {
    translation: Vector3<f64>,
    turn: Quaternion,
    scale: f32,
}

impl Pose {
    /// `fall` is the turn of the whole mob around its feet, and `seat` where the display is.
    fn new(
        part: &Part,
        turn: Quaternion,
        fall: Quaternion,
        scale: f32,
        seat: Vector3<f64>,
    ) -> Self {
        // Clients turn an item around, so that its north side looks where the display does.
        let way = |[from_x, from_y, from_z]: [f32; 3], [x, y, z]: [f32; 3]| {
            let way = Vector3::new(from_x - x, y - from_y, from_z - z);
            (way * (scale / PIXELS)).to_f64()
        };
        let middle = way(FEET, part.pivot) + turn.transform(way(part.pivot, MIDDLE));
        Self {
            translation: fall.transform(middle) - seat,
            turn: fall * turn,
            scale,
        }
    }

    fn write(&self, data: &mut Vec<u8>) {
        let Quaternion { x, y, z, w } = self.turn;
        let scale = f64::from(self.scale);
        let scale = Vector3::new(scale, scale, scale);
        write(
            data,
            &Metadata::new(item_display::START_INTERPOLATION, VarInt(0)),
        );
        write(
            data,
            &Metadata::new(item_display::TRANSLATION, serializer(self.translation)),
        );
        write(data, &Metadata::new(item_display::SCALE, serializer(scale)));
        write(
            data,
            &Metadata::new(
                item_display::LEFT_ROTATION,
                QuaternionfSerializer(x, y, z, w),
            ),
        );
    }
}

/// What clients have.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    mood: Mood,
    is_glowing: bool,
    name: Option<TextComponent>,
    place: Place,
}

/// What only changes with a new pose.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    yaw: u8,
    light: i32,
    poses: Vec<Pose>,
}

#[derive(Default)]
struct State {
    walk: Walk,
    /// Nothing while nobody sees it.
    shown: Option<Shown>,
}

/// The displays of one mob.
pub struct MobDisplays {
    look: &'static JavaLook,
    state: Mutex<State>,
}

impl MobDisplays {
    pub fn of(entity: &Entity) -> Option<Self> {
        Some(Self {
            look: entity.entity_type.java_look()?,
            state: Mutex::default(),
        })
    }

    /// Until the packets about a change are sent, so that they come in order.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The displays for a player who just got the mob.
    pub fn spawn(&self, mob: &dyn EntityBase, send: &mut dyn FnMut(Bytes)) {
        let entity = mob.get_entity();
        send_all(send, [hidden(entity, &[])]);
        let mut state = self.lock();
        let State { walk, shown } = &mut *state;
        let shown = shown.get_or_insert_with(|| self.look_at(mob, walk, None));
        let position = entity.pos.load();
        for (index, id) in display_ids(entity).enumerate() {
            let spawn = CSpawnEntity::new_packed(
                id.into(),
                Uuid::new_v4(),
                i32::from(EntityType::ITEM_DISPLAY.id).into(),
                position,
                0,
                shown.place.yaw,
                shown.place.yaw,
                0.into(),
                Vector3::default(),
            );
            let mut data = Vec::new();
            let ticks = VarInt(TICKS_BETWEEN_POSES as i32);
            for duration in [
                item_display::INTERPOLATION_DURATION,
                item_display::TELEPORT_DURATION,
            ] {
                write(&mut data, &Metadata::new(duration, ticks));
            }
            write(
                &mut data,
                &Metadata::new(item_display::VIEW_RANGE, VIEW_RANGE),
            );
            self.write_changes(index, None, shown, &mut data);
            send_all(send, [encode(&spawn), packet(id, data)]);
        }
    }

    /// Sends what changed since the last tick. `tick` counts for this mob.
    pub fn tick(
        &self,
        mob: &dyn EntityBase,
        tick: u32,
        has_viewers: bool,
        send: impl FnOnce(&[Bytes], bool),
    ) {
        let mut state = self.lock();
        let State { walk, shown } = &mut *state;
        walk.tick(mob);
        if !has_viewers {
            *shown = None;
        }
        let Some(known) = shown else {
            return;
        };
        let has_new_pose = tick.is_multiple_of(TICKS_BETWEEN_POSES);
        let place = (!has_new_pose).then(|| known.place.clone());
        let new = self.look_at(mob, walk, place);
        if new == *known {
            return;
        }
        let mut packets = Vec::new();
        for (index, id) in display_ids(mob.get_entity()).enumerate() {
            if new.place.yaw != known.place.yaw {
                let turn = CUpdateEntityRot::new(id.into(), new.place.yaw, 0, false);
                packets.extend(encode(&turn));
            }
            let mut data = Vec::new();
            self.write_changes(index, Some(known), &new, &mut data);
            if !data.is_empty() {
                packets.extend(packet(id, data));
            }
        }
        let has_new_name = new.name != known.name;
        *known = new;
        send(&packets, has_new_name);
    }

    /// How the mob looks now. It stays in its `place` if there is one.
    fn look_at(&self, mob: &dyn EntityBase, walk: &Walk, place: Option<Place>) -> Shown {
        let entity = mob.get_entity();
        let living = mob.get_living_entity();
        let hurt_ticks = living.map_or(0, |living| living.hurt_cooldown.load(Relaxed));
        let has_flag = |flag: Flag| entity.flags.load(Relaxed) & flag.mask() != 0;
        Shown {
            mood: Mood {
                is_hidden: has_flag(Flag::Invisible),
                is_hurt: hurt_ticks > INVULNERABLE_TICKS - HURT_TICKS
                    || living.is_some_and(LivingEntity::is_dead_or_dying),
                is_moving: walk.is_moving(),
                is_baby: living.is_some_and(LivingEntity::is_baby),
                is_attacking: living.is_some_and(LivingEntity::is_swinging),
            },
            is_glowing: has_flag(Flag::Glowing),
            name: (**entity.custom_name.load()).clone(),
            place: place.unwrap_or_else(|| self.place(mob, walk)),
        }
    }

    fn place(&self, mob: &dyn EntityBase, walk: &Walk) -> Place {
        let entity = mob.get_entity();
        let height = entity.get_dimensions(EntityPose::Standing).height;
        let scale = self.look.scale * height / entity.entity_type.height();
        let fall = Quaternion::from_angle_axis(
            -fall_angle(
                mob.get_living_entity()
                    .map_or(0, |living| living.death_time.load(Relaxed)),
            ),
            Vector3::new(0.0, 0.0, 1.0),
        );
        // As exact as the head of the base
        let degrees = |degrees: f32| f32::from(pack_degrees(degrees)) * (360.0 / 256.0);
        let yaw = entity.body_yaw.load();
        let head_yaw = wrap_degrees(degrees(entity.head_yaw.load()) - degrees(yaw));
        let head_pitch = wrap_degrees(degrees(entity.pitch.load()));
        let swing = |angle: f32| Quaternion::from_angle_axis(angle, Vector3::new(1.0, 0.0, 0.0));
        let poses = self.look.parts.iter().enumerate().map(|(index, part)| {
            let turn = match part.movement {
                None => Quaternion::IDENTITY,
                Some(Movement::Head) => Quaternion::from_rotation(head_pitch, head_yaw),
                Some(Movement::Walk) => swing(walk.swing()),
                Some(Movement::WalkOpposite) => swing(-walk.swing()),
            };
            let seat = seat_behind_passengers(mob, index);
            // The display turns by itself.
            let seat = attachment_point([seat.x, seat.y, seat.z], 1.0, -entity.yaw.load());
            Pose::new(part, turn, fall, scale, seat)
        });
        Place {
            yaw: pack_degrees(yaw),
            light: light_of(mob),
            poses: poses.collect(),
        }
    }

    /// Writes what the display at `index` has to know, or everything without `known`.
    fn write_changes(&self, index: usize, known: Option<&Shown>, new: &Shown, data: &mut Vec<u8>) {
        if known.is_none_or(|known| known.is_glowing != new.is_glowing) {
            let flags = if new.is_glowing {
                Flag::Glowing.mask()
            } else {
                0
            };
            write(data, &Metadata::new(DATA_SHARED_FLAGS_ID, flags));
        }
        if index == 0 && known.is_none_or(|known| known.name != new.name) {
            write_name(data, new.name.as_ref());
        }
        let pose = &new.place.poses[index];
        if known.is_none_or(|known| known.place.poses[index] != *pose) {
            pose.write(data);
        }
        if known.is_none_or(|known| known.place.light != new.place.light) {
            let light = Metadata::new(item_display::BRIGHTNESS, VarInt(new.place.light));
            write(data, &light);
        }
        if known.is_none_or(|known| known.mood != new.mood) {
            let item = ItemStackSerializer::from(new.mood.item(&self.look.parts[index]));
            write(data, &Metadata::new(item_display::ITEM, item));
        }
    }
}

/// The entity data of the mob itself for those who see its displays: `entries`, and that it is
/// invisible. Its displays glow in its place.
pub fn hidden(entity: &Entity, entries: &[u8]) -> Option<Bytes> {
    let entries = entries.strip_suffix(&[METADATA_END]).unwrap_or(entries);
    let mut data = entries.to_vec();
    let flags = entity.flags.load(Relaxed) | Flag::Invisible.mask();
    let flags = flags & !Flag::Glowing.mask();
    write(&mut data, &Metadata::new(DATA_SHARED_FLAGS_ID, flags));
    packet(entity.entity_id, data)
}

fn packet(id: i32, mut data: Vec<u8>) -> Option<Bytes> {
    data.push(METADATA_END);
    encode(&CSetEntityMetadata::new(id.into(), data.into()))
}

fn send_all(send: &mut dyn FnMut(Bytes), packets: impl IntoIterator<Item = Option<Bytes>>) {
    packets.into_iter().flatten().for_each(send);
}

/// How far a mob has fallen over, as in `LivingEntityRenderer.setupRotations`. Clients are there
/// with the next pose.
fn fall_angle(death_time: u8) -> f32 {
    if death_time == 0 {
        return 0.0;
    }
    let time = f32::from(death_time) + TICKS_BETWEEN_POSES as f32 - 1.0;
    (time / 20.0 * 1.6).sqrt().min(1.0) * FRAC_PI_2
}

/// The light around a mob with a block over it. The displays are in that one for clients, where it
/// is dark.
fn light_of(mob: &dyn EntityBase) -> i32 {
    let entity = mob.get_entity();
    let world = entity.world.load();
    let top = (entity.pos.load() + seat_behind_passengers(mob, 0)).to_block_pos();
    let above = world.get_block_state_id_if_loaded(&top);
    if !above.is_some_and(BlockStateId::is_solid_render) {
        return LIGHT_OF_PLACE;
    }
    let eyes = mob.get_eye_pos().to_block_pos();
    let block = world.get_block_light_level(&eyes).unwrap_or(0);
    pack_light(block, world.get_sky_light_level(&eyes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEAT: Vector3<f64> = Vector3::new(0.0, 2.0, 0.0);

    /// Where a client draws a pixel of a part, from the feet of the mob on.
    fn drawn(
        part: &Part,
        turn: Quaternion,
        fall: Quaternion,
        scale: f32,
        pixel: [f64; 3],
    ) -> [f64; 3] {
        let pose = Pose::new(part, turn, fall, scale, SEAT);
        // `ItemDisplayRenderer` turns the item around after the transformation of the display.
        let [x, y, z] = pixel.map(|at| at / 16.0 - 0.5);
        let point = Vector3::new(-x, y, -z) * f64::from(pose.scale);
        let point = SEAT + pose.translation + pose.turn.transform(point);
        [point.x, point.y, point.z].map(|at| (at * 1000.0).round() / 1000.0 + 0.0)
    }

    #[test]
    fn parts_turn_around_their_pivot() {
        let part = |pivot| Part {
            model: "poses:part".into(),
            pivot,
            movement: None,
        };
        let still = Quaternion::IDENTITY;
        let body = part(FEET);
        // It stands on its feet, and its north side is the front, which is where z grows.
        assert_eq!(
            drawn(&body, still, still, 1.0, [8.0, 0.0, 8.0]),
            [0.0, 0.0, 0.0]
        );
        assert_eq!(
            drawn(&body, still, still, 2.0, [8.0, 16.0, 0.0]),
            [0.0, 2.0, 1.0]
        );
        assert_eq!(
            drawn(&body, still, still, 1.0, [16.0, 8.0, 8.0]),
            [-0.5, 0.5, 0.0]
        );

        let head = part([8.0, 24.0, 4.0]);
        let nose = [8.0, 24.0, -4.0];
        assert_eq!(drawn(&head, still, still, 1.0, nose), [0.0, 1.5, 0.75]);
        let down = Quaternion::from_rotation(90.0, 0.0);
        assert_eq!(
            drawn(&head, down, still, 1.0, [8.0, 24.0, 4.0]),
            [0.0, 1.5, 0.25]
        );
        assert_eq!(drawn(&head, down, still, 1.0, nose), [0.0, 1.0, 0.25]);
        // Yaw grows to the west for who looks south.
        let west = Quaternion::from_rotation(0.0, 90.0);
        assert_eq!(drawn(&head, west, still, 2.0, nose), [-1.0, 3.0, 0.5]);

        // The whole mob falls to its left side.
        let fall = Quaternion::from_angle_axis(-FRAC_PI_2, Vector3::new(0.0, 0.0, 1.0));
        assert_eq!(
            drawn(&body, still, fall, 1.0, FEET.map(f64::from)),
            [0.0, 0.0, 0.0]
        );
        assert_eq!(drawn(&head, still, fall, 1.0, nose), [1.5, 0.0, 0.75]);
    }

    #[test]
    fn legs_only_swing_while_the_mob_walks() {
        let mut walk = Walk::default();
        assert_eq!(walk.swing(), 0.0);
        let mut angles = Vec::new();
        for _ in 0..40 {
            walk.speed += (0.5 - walk.speed) * 0.4;
            walk.position += walk.speed;
            angles.push(walk.swing());
        }
        assert!(angles.iter().any(|angle| *angle > 0.5));
        assert!(angles.iter().any(|angle| *angle < -0.5));
        walk.speed = 0.01;
        assert_eq!(walk.swing(), 0.0);
    }
}
