//! Who sees whom on the locator bar, vanilla `ServerWaypointManager`.

use std::iter::successors;
use std::sync::{Arc, Mutex, PoisonError};

use pumpkin_data::attributes::Attributes;
use pumpkin_data::data_component_impl::read_rgb_color;
use pumpkin_data::entity::EntityPose;
use pumpkin_nbt::compound::NbtCompound;
use pumpkin_protocol::java::client::play::{
    CWaypoint, TrackedWaypoint, WaypointIcon, WaypointOperation, WaypointTarget,
};
use pumpkin_util::identifier::Identifier;
use pumpkin_util::math::position::BlockPos;
use pumpkin_util::math::vector2::Vector2;
use pumpkin_util::math::vector3::Vector3;
use pumpkin_util::text::color::{NamedColor, RGBColor};
use pumpkin_world::cylindrical_chunk_iterator::Cylindrical;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use uuid::Uuid;

use super::World;
use super::chunker::is_within_chebyshev_distance;
use crate::entity::EntityBase;
use crate::entity::living::LivingEntity;
use crate::entity::player::Player;

/// Vanilla `WaypointTransmitter.REALLY_FAR_DISTANCE`: from here on only the direction is sent.
const REALLY_FAR_DISTANCE: f32 = 332.0;
/// Half a degree. Smaller changes of the direction are not sent.
const MIN_ANGLE_CHANGE: f32 = 0.008_726_646;
/// The members of a black team are shown in gray, like vanilla.
const BLACK_TEAM_COLOR: RGBColor = RGBColor::new(0x30, 0x30, 0x30);
const MIN_RECEIVERS_PER_TASK: usize = 16;

/// How an entity looks on the locator bar, vanilla `Waypoint.Icon`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocatorBarIcon {
    /// `None` is the default style.
    style: Option<Arc<str>>,
    pub color: Option<RGBColor>,
}

impl LocatorBarIcon {
    pub const DEFAULT_STYLE: &str = "minecraft:default";

    pub fn set_style(&mut self, style: &str) {
        self.style = (style != Self::DEFAULT_STYLE).then(|| style.into());
    }

    /// Returns `None` for an invalid icon.
    #[must_use]
    pub fn from_nbt(nbt: &NbtCompound) -> Option<Self> {
        let style = Identifier::parse(nbt.get_string("style")?).ok()?;
        let mut icon = Self::default();
        icon.set_style(&style.to_string());
        if let Some(color) = nbt.get("color") {
            let [_, red, green, blue] = read_rgb_color(color)?.to_be_bytes();
            icon.color = Some(RGBColor::new(red, green, blue));
        }
        Some(icon)
    }

    /// Returns `None` for the default icon, which is not saved.
    #[must_use]
    pub fn to_nbt(&self) -> Option<NbtCompound> {
        if *self == Self::default() {
            return None;
        }
        let mut nbt = NbtCompound::new();
        let style = self.style.as_deref().unwrap_or(Self::DEFAULT_STYLE);
        nbt.put_string("style", style.to_string());
        if let Some(color) = self.color {
            let rgb = i32::from_be_bytes([0, color.red, color.green, color.blue]);
            nbt.put_int("color", rgb);
        }
        Some(nbt)
    }
}

/// A waypoint on a player's locator bar, as last sent to the client.
pub struct ShownWaypoint {
    icon: LocatorBarIcon,
    target: WaypointTarget,
}

/// The waypoints on a player's locator bar, by the entity's UUID.
pub type ShownWaypoints = FxHashMap<Uuid, ShownWaypoint>;

/// What decides how a waypoint is shown. While it stays the same for two entities, nothing
/// changes between them.
#[derive(Clone, PartialEq)]
struct State {
    entity_id: i32,
    block_pos: BlockPos,
    chunk_pos: Vector2<i32>,
    spectator: bool,
    transmit_range: f64,
    receive_range: f64,
    /// Everything the entity rides, directly or not.
    vehicles: Vec<i32>,
    /// The chunks a player sees.
    view: Option<Cylindrical>,
    icon: LocatorBarIcon,
}

/// A player or transmitting entity during one update.
struct Marker {
    uuid: Uuid,
    pos: Vector3<f64>,
    state: State,
    player: Option<Arc<Player>>,
    changed: bool,
    /// It was not in this world the last time.
    new: bool,
}

impl Marker {
    fn new(living: &LivingEntity) -> Self {
        let entity = &living.entity;
        let vehicles = successors(entity.get_vehicle(), |vehicle| {
            vehicle.get_entity().get_vehicle()
        })
        .map(|vehicle| vehicle.get_entity().entity_id)
        .collect();
        Self {
            uuid: entity.entity_uuid,
            pos: entity.pos.load(),
            state: State {
                entity_id: entity.entity_id,
                block_pos: entity.block_pos.load(),
                chunk_pos: entity.chunk_pos.load(),
                spectator: false,
                transmit_range: living.get_attribute_value(&Attributes::WAYPOINT_TRANSMIT_RANGE),
                receive_range: 0.0,
                vehicles,
                view: None,
                icon: living
                    .locator_bar_icon
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone(),
            },
            player: None,
            changed: false,
            new: false,
        }
    }

    fn player(player: &Arc<Player>) -> Self {
        let living = &player.living_entity;
        let mut marker = Self::new(living);
        marker.state.spectator = player.is_spectator();
        marker.state.transmit_range = player_transmit_range(player);
        marker.state.receive_range =
            living.get_attribute_value(&Attributes::WAYPOINT_RECEIVE_RANGE);
        marker.state.view = Some(player.watched_section.load());
        marker.player = Some(player.clone());
        marker
    }

    /// Players are in teams by name, other entities by UUID.
    fn scoreboard_name(&self) -> String {
        self.player.as_ref().map_or_else(
            || self.uuid.to_string(),
            |player| player.gameprofile.name.clone(),
        )
    }

    fn distance_to(&self, other: &Self) -> f32 {
        self.pos.squared_distance_to_vec(&other.pos).sqrt() as f32
    }

    fn sees_chunk(&self, chunk: Vector2<i32>) -> bool {
        self.state
            .view
            .is_some_and(|view| view.is_in_view_distance(chunk.x, chunk.y))
    }

    /// Vanilla `WaypointTransmitter.doesSourceIgnoreReceiver`.
    fn ignores(&self, receiver: &Self) -> bool {
        if receiver.state.spectator {
            return false;
        }
        let range = self.state.transmit_range.min(receiver.state.receive_range);
        self.state.spectator
            || receiver.state.vehicles.contains(&self.state.entity_id)
            || f64::from(self.distance_to(receiver)) >= range
    }

    /// The direction from the receiver to this entity as a yaw in radians.
    fn angle_from(&self, receiver: &Self) -> f32 {
        let x = receiver.pos.x - self.pos.x;
        let z = receiver.pos.z - self.pos.z;
        x.atan2(-z) as f32
    }

    /// Vanilla `LivingEntity.makeWaypointConnectionWith`.
    fn first_target(&self, receiver: &Self) -> WaypointTarget {
        let chunk = self.state.chunk_pos;
        if self.distance_to(receiver) > REALLY_FAR_DISTANCE {
            WaypointTarget::Azimuth(self.angle_from(receiver))
        } else if receiver.sees_chunk(chunk) {
            WaypointTarget::Position(self.state.block_pos)
        } else {
            WaypointTarget::Chunk {
                x: chunk.x,
                z: chunk.y,
            }
        }
    }

    /// Moves a shown target. Returns `None` if the waypoint has to be sent anew, vanilla
    /// `WaypointTransmitter.Connection.isBroken`.
    fn moved_target(&self, receiver: &Self, shown: &WaypointTarget) -> Option<WaypointTarget> {
        let chunk = self.state.chunk_pos;
        match *shown {
            WaypointTarget::Position(last) => {
                let position = self.state.block_pos;
                (position.manhattan_distance(last) <= 1)
                    .then_some(WaypointTarget::Position(position))
            }
            WaypointTarget::Chunk { x, z } => {
                let last = Vector2::new(x, z);
                let moved = is_within_chebyshev_distance(last, chunk, 1);
                (moved && !receiver.sees_chunk(last)).then_some(WaypointTarget::Chunk {
                    x: chunk.x,
                    z: chunk.y,
                })
            }
            WaypointTarget::Azimuth(last) => {
                if receiver.sees_chunk(chunk) || self.distance_to(receiver) <= REALLY_FAR_DISTANCE {
                    return None;
                }
                let angle = self.angle_from(receiver);
                let turned = (angle - last).abs() > MIN_ANGLE_CHANGE;
                Some(WaypointTarget::Azimuth(if turned { angle } else { last }))
            }
            WaypointTarget::Empty => None,
        }
    }

    /// What the receiver's client has to be told about this entity, if anything.
    fn update_for(
        &self,
        receiver: &Self,
        shown: Option<&ShownWaypoint>,
    ) -> Option<(WaypointOperation, WaypointTarget)> {
        if self.state.transmit_range <= 0.0 || self.ignores(receiver) {
            return shown.map(|_| (WaypointOperation::Untrack, WaypointTarget::Empty));
        }
        let moved = shown
            .filter(|shown| shown.icon == self.state.icon)
            .and_then(|shown| Some((shown, self.moved_target(receiver, &shown.target)?)));
        match moved {
            Some((shown, target)) if shown.target == target => None,
            Some((_, target)) => Some((WaypointOperation::Update, target)),
            None => Some((WaypointOperation::Track, self.first_target(receiver))),
        }
    }

    /// Brings this player's locator bar up to date.
    fn update_locator_bar(&self, sources: &[Self], gone: &[Uuid]) {
        let Some(player) = &self.player else {
            return;
        };
        // Only Java clients have this packet.
        if player.as_java().is_none() {
            return;
        }
        if self.new || self.state.receive_range <= 0.0 {
            hide_all(player);
        }
        if self.state.receive_range <= 0.0 {
            return;
        }
        let mut shown = player
            .shown_waypoints
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for uuid in gone {
            if shown.remove(uuid).is_some() {
                player.try_send_client_packet(&CWaypoint::remove(*uuid));
            }
        }
        for source in sources {
            if source.uuid == self.uuid || !(source.changed || self.changed) {
                continue;
            }
            let Some((operation, target)) = source.update_for(self, shown.get(&source.uuid)) else {
                continue;
            };
            if operation == WaypointOperation::Untrack {
                shown.remove(&source.uuid);
                player.try_send_client_packet(&CWaypoint::remove(source.uuid));
                continue;
            }
            let icon = source.state.icon.clone();
            player.try_send_client_packet(&CWaypoint::new(
                operation,
                TrackedWaypoint {
                    identifier: source.uuid,
                    icon: WaypointIcon {
                        style: icon.style.as_deref(),
                        color: icon.color,
                    },
                    target: target.clone(),
                },
            ));
            shown.insert(source.uuid, ShownWaypoint { icon, target });
        }
    }
}

/// Crouching players do not transmit, like vanilla's `waypoint_transmit_range_crouch` modifier.
fn player_transmit_range(player: &Player) -> f64 {
    let living = &player.living_entity;
    if living.entity.pose.load() == EntityPose::Crouching {
        0.0
    } else {
        living.get_attribute_value(&Attributes::WAYPOINT_TRANSMIT_RANGE)
    }
}

fn hide_all(player: &Player) {
    let mut shown = player
        .shown_waypoints
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    for (uuid, _) in shown.drain() {
        player.try_send_client_packet(&CWaypoint::remove(uuid));
    }
}

/// Gives icons without an own color the color of the entity's team.
fn apply_team_colors(world: &World, markers: &mut [Marker]) {
    let scoreboard = world
        .scoreboard
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    // A team without a color is stored as white.
    let mut teams = scoreboard
        .get_teams()
        .values()
        .filter(|team| team.color != NamedColor::White)
        .peekable();
    if teams.peek().is_none() {
        return;
    }
    let mut icons: FxHashMap<String, &mut LocatorBarIcon> = markers
        .iter_mut()
        .filter(|marker| marker.state.icon.color.is_none())
        .map(|marker| (marker.scoreboard_name(), &mut marker.state.icon))
        .collect();
    for team in teams {
        let color = if team.color == NamedColor::Black {
            BLACK_TEAM_COLOR
        } else {
            team.color.to_rgb()
        };
        for member in &team.players {
            if let Some(icon) = icons.get_mut(member) {
                icon.color = Some(color);
            }
        }
    }
}

/// The waypoints of one world.
#[derive(Default)]
pub struct WaypointManager {
    /// Ids of the entities other than players that may transmit.
    entities: Mutex<FxHashSet<i32>>,
    /// The state of every player and transmitting entity at the last update.
    last: Mutex<FxHashMap<Uuid, State>>,
}

impl WaypointManager {
    /// Has to be called when the transmit range of an entity other than a player changes.
    pub fn track(&self, entity_id: i32) {
        self.entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(entity_id);
    }

    fn transmitting_entities(&self, world: &World) -> Vec<Arc<dyn EntityBase>> {
        let mut transmitting = Vec::new();
        self.entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|id| {
                let entity = world.get_entity_by_id(*id).filter(|entity| {
                    entity.get_living_entity().is_some_and(|living| {
                        living.get_attribute_value(&Attributes::WAYPOINT_TRANSMIT_RANGE) > 0.0
                    })
                });
                let keep = entity.is_some();
                transmitting.extend(entity);
                keep
            });
        transmitting
    }

    /// Everyone who transmits a waypoint in this world.
    pub fn transmitters(&self, world: &World) -> Vec<Arc<dyn EntityBase>> {
        let mut transmitters: Vec<Arc<dyn EntityBase>> = Vec::new();
        for player in world.players.load().iter() {
            if player_transmit_range(player) > 0.0 {
                transmitters.push(player.clone());
            }
        }
        transmitters.extend(self.transmitting_entities(world));
        transmitters
    }

    /// Sends what changed on the players' locator bars since the last tick.
    pub fn tick(&self, world: &World) {
        let players = world.players.load();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if players.is_empty() || !world.level_info.load().game_rules.locator_bar {
            for player in players.iter() {
                hide_all(player);
            }
            last.clear();
            return;
        }

        let mut markers: Vec<Marker> = players.iter().map(Marker::player).collect();
        for entity in self.transmitting_entities(world) {
            markers.extend(entity.get_living_entity().map(Marker::new));
        }
        apply_team_colors(world, &mut markers);

        let mut any_changed = false;
        for marker in &mut markers {
            let known = last.get(&marker.uuid);
            if known == Some(&marker.state) {
                continue;
            }
            marker.changed = true;
            marker.new = known.is_none();
            any_changed = true;
            last.insert(marker.uuid, marker.state.clone());
        }
        let mut gone = Vec::new();
        if last.len() > markers.len() {
            let present: FxHashSet<Uuid> = markers.iter().map(|marker| marker.uuid).collect();
            last.retain(|uuid, _| {
                let keep = present.contains(uuid);
                if !keep {
                    gone.push(*uuid);
                }
                keep
            });
        }
        drop(last);

        if any_changed || !gone.is_empty() {
            markers
                .par_iter()
                .with_min_len(MIN_RECEIVERS_PER_TASK)
                .for_each(|receiver| receiver.update_locator_bar(&markers, &gone));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;
    use std::num::NonZero;

    use super::*;

    const RANGE: f64 = 6.0e7;

    fn marker(x: i32, z: i32) -> Marker {
        let chunk_pos = Vector2::new(x >> 4, z >> 4);
        Marker {
            uuid: Uuid::from_u128(1),
            pos: Vector3::new(f64::from(x), 64.0, f64::from(z)),
            state: State {
                entity_id: x,
                block_pos: BlockPos::new(x, 64, z),
                chunk_pos,
                spectator: false,
                transmit_range: RANGE,
                receive_range: RANGE,
                vehicles: Vec::new(),
                view: NonZero::new(4).map(|distance| Cylindrical::new(chunk_pos, distance)),
                icon: LocatorBarIcon::default(),
            },
            player: None,
            changed: true,
            new: false,
        }
    }

    fn shown(target: WaypointTarget) -> ShownWaypoint {
        ShownWaypoint {
            icon: LocatorBarIcon::default(),
            target,
        }
    }

    #[test]
    fn a_waypoint_gets_less_exact_with_the_distance() {
        let receiver = marker(0, 0);
        let first = |x| marker(x, 0).update_for(&receiver, None);

        let near = WaypointTarget::Position(BlockPos::new(16, 64, 0));
        assert_eq!(first(16), Some((WaypointOperation::Track, near)));
        let hidden = WaypointTarget::Chunk { x: 12, z: 0 };
        assert_eq!(first(200), Some((WaypointOperation::Track, hidden)));
        // East is a yaw of -90 degrees.
        let far = WaypointTarget::Azimuth(-FRAC_PI_2);
        assert_eq!(first(400), Some((WaypointOperation::Track, far)));
    }

    #[test]
    fn a_shown_waypoint_follows_until_it_jumps_or_hides() {
        let receiver = marker(0, 0);
        let last = shown(WaypointTarget::Position(BlockPos::new(16, 64, 0)));

        assert_eq!(marker(16, 0).update_for(&receiver, Some(&last)), None);
        let step = WaypointTarget::Position(BlockPos::new(17, 64, 0));
        assert_eq!(
            marker(17, 0).update_for(&receiver, Some(&last)),
            Some((WaypointOperation::Update, step))
        );
        let jump = WaypointTarget::Position(BlockPos::new(20, 64, 0));
        assert_eq!(
            marker(20, 0).update_for(&receiver, Some(&last)),
            Some((WaypointOperation::Track, jump))
        );

        let mut crouching = marker(16, 0);
        crouching.state.transmit_range = 0.0;
        assert_eq!(
            crouching.update_for(&receiver, Some(&last)),
            Some((WaypointOperation::Untrack, WaypointTarget::Empty))
        );
        assert_eq!(crouching.update_for(&receiver, None), None);
    }
}
