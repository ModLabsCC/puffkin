use std::cell::OnceCell;
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64,
    Ordering::{self, Acquire, Relaxed, Release},
};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, Weak};

use bytes::{BufMut, Bytes};
use crossbeam::atomic::AtomicCell;
use dashmap::DashMap;
use puffkin_data::entity::EntityType;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_profiler::scope::Tag;
use puffkin_protocol::bedrock::client::level_event::CVibrationSignal;
use puffkin_protocol::bedrock::client::move_actor_delta::{
    CMoveActorDelta, MOVE_ACTOR_DELTA_FLAG_FORCE_MOVE, MOVE_ACTOR_DELTA_FLAG_HAS_HEAD_YAW,
    MOVE_ACTOR_DELTA_FLAG_HAS_PITCH, MOVE_ACTOR_DELTA_FLAG_HAS_X, MOVE_ACTOR_DELTA_FLAG_HAS_Y,
    MOVE_ACTOR_DELTA_FLAG_HAS_YAW, MOVE_ACTOR_DELTA_FLAG_HAS_Z, MOVE_ACTOR_DELTA_FLAG_ON_GROUND,
};
use puffkin_protocol::bedrock::client::move_player::CMovePlayer;
use puffkin_protocol::bedrock::client::player_list::CPlayerList;
use puffkin_protocol::bedrock::client::remove_actor::CRemoveActor;
use puffkin_protocol::bedrock::client::set_actor_data::{
    CSetActorData, MetadataValue, PropertySyncData, SyncedActorDataList, entity_data_key,
};
use puffkin_protocol::bedrock::client::{CPrimitiveShapes, CSetActorMotion, PrimitiveShape};
use puffkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::codec::var_long::VarLong;
use puffkin_protocol::codec::{var_uint::VarUInt, var_ulong::VarULong};
use puffkin_protocol::java::client::play::{
    CEntityPositionSync, CEntityVelocity, CHeadRot, CMoveMinecartAlongTrack, CProjectilePower,
    CRemoveEntities, CSetEntityMetadata, CSetEquipment, CSetPassengers, CUpdateAttributes,
    CUpdateEntityPos, CUpdateEntityPosRot, CUpdateEntityRot, Metadata, MinecartStep,
};
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_protocol::serial::{PacketRead, PacketWrite};
use puffkin_protocol::{BClientPacket, ClientPacket, Packet, packet::MultiVersionJavaPacket};
use puffkin_util::GameMode;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::math::{pack_degrees, position::chunk_section_from_pos};
use puffkin_util::published_mutex::Lock;
use puffkin_world::cylindrical_chunk_iterator::Cylindrical;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use uuid::Uuid;

use crate::entity::attributes::changed_java_properties;
use crate::entity::decoration::{
    display::TextDisplayEntity, item_frame::ItemFrameEntity, mannequin::MannequinEntity,
};
use crate::entity::player::{
    Player,
    entity_texts::{EntityTexts, write_name},
};
use crate::entity::{Entity, EntityBase, shown_seat_on};
use crate::net::ClientPlatform;
use crate::net::bedrock::{BedrockClient, custom_items::KnownItems};
use crate::net::java::JavaClient;
use crate::net::java::tracked_batch::{MAX_BATCHED_PLAYERS, TrackedBatch};
use crate::world::World;
use crate::world::chunker::get_view_distance;
use crate::world::mob_displays::{MobDisplays, display_ids, hidden, sees_displays};

/// Vanilla `ServerEntity.sendChanges`: framed maps are synced every 10 tracker ticks.
const ITEM_FRAME_MAP_UPDATE_INTERVAL: u32 = 10;
/// Ticks between two looks of an entity at its viewers.
const LOOK_INTERVAL: u32 = 2;
/// Bedrock clients let a mannequin glide to its place unless it is further away.
const BEDROCK_TELEPORT_DISTANCE_SQUARED: f64 = 64.0;
/// Ends the list of entity data.
const METADATA_END: u8 = 255;
/// Entities whose changes one thread sends at once.
const SENT_TOGETHER: usize = 64;

/// Vanilla `VecDeltaCodec.encode`: Java `Math.round` on the 1/4096
fn encode_pos(value: f64) -> i64 {
    (value * 4096.0 + 0.5).floor() as i64
}

/// Vanilla `ServerEntity.sendChanges` packet choice.
#[derive(Clone, Copy)]
enum MoveSync {
    Pos(Vector3<i16>),
    Rot,
    PosRot(Vector3<i16>),
    Absolute,
}

impl MoveSync {
    const fn sends_position(self) -> bool {
        !matches!(self, Self::Rot)
    }

    const fn sends_rotation(self) -> bool {
        !matches!(self, Self::Pos(_))
    }
}

#[derive(Clone, Copy)]
struct PlayerViewSnapshot<'a> {
    player: &'a Arc<Player>,
    entity_id: i32,
    pos: Vector3<f64>,
    watched: Cylindrical,
    view_distance: i32,
}

/// Finds views by place, so that an entity only looks at the players around it.
#[derive(Default)]
struct ViewCells(FxHashMap<Vector2<i32>, Vec<usize>>);

impl ViewCells {
    /// About as wide as a view, so that most views touch four cells.
    const CELL_BITS: i32 = 5;

    fn new(views: impl Iterator<Item = Cylindrical>) -> Self {
        let mut cells = Self::default();
        for (index, view) in views.enumerate() {
            // Further than `Cylindrical::is_within_distance` reaches.
            let reach = i32::from(view.view_distance.get()) + 2;
            let range = |center: i32| {
                (center - reach) >> Self::CELL_BITS..=(center + reach) >> Self::CELL_BITS
            };
            for x in range(view.center.x) {
                for z in range(view.center.y) {
                    cells.0.entry(Vector2::new(x, z)).or_default().push(index);
                }
            }
        }
        cells
    }

    /// All views that can reach `chunk`, in order, and some that don't.
    fn near(&self, chunk: Vector2<i32>) -> &[usize] {
        let cell = Vector2::new(chunk.x >> Self::CELL_BITS, chunk.y >> Self::CELL_BITS);
        self.0.get(&cell).map_or(&[], Vec::as_slice)
    }
}

struct PlayerViews<'a> {
    snapshots: Vec<PlayerViewSnapshot<'a>>,
    cells: ViewCells,
    by_player: FxHashMap<Uuid, usize>,
}

impl<'a> PlayerViews<'a> {
    fn new(snapshots: Vec<PlayerViewSnapshot<'a>>) -> Self {
        Self {
            cells: ViewCells::new(snapshots.iter().map(|view| view.watched)),
            by_player: (snapshots.iter().enumerate())
                .map(|(index, view)| (view.player.gameprofile.id, index))
                .collect(),
            snapshots,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BedrockUpdate {
    Hand(u8),
    Armor,
    Effect(i32),
    Link {
        vehicle: i64,
        rider: i64,
        replacement_role: Option<u8>,
    },
}

impl BedrockUpdate {
    fn overlaps(self, entity_id: i32, mut payload: &[u8]) -> bool {
        use puffkin_protocol::bedrock::client::{
            CMobEffect, mob_armor_equipment::CMobArmorEquipment, mob_equipment::CMobEquipment,
        };
        let Ok(packet) = VarUInt::read(&mut payload) else {
            return false;
        };
        if !matches!(self, Self::Link { .. })
            && !VarULong::read(&mut payload).is_ok_and(|actor| actor.0 == entity_id as u64)
        {
            return false;
        }
        let id = packet.0 as i32;
        match self {
            Self::Link {
                vehicle,
                rider,
                replacement_role,
            } => {
                id == puffkin_protocol::bedrock::client::CSetActorLink::PACKET_ID
                    && VarLong::read(&mut payload).is_ok_and(|id| id.0 == vehicle)
                    && VarLong::read(&mut payload).is_ok_and(|id| id.0 == rider)
                    && u8::read(&mut payload)
                        .is_ok_and(|kind| kind != 0 && Some(kind) != replacement_role)
            }
            // MobEquipment ends in the inventory container ID.
            Self::Hand(container) => {
                id == CMobEquipment::PACKET_ID && payload.last() == Some(&container)
            }
            Self::Armor => id == CMobArmorEquipment::PACKET_ID,
            Self::Effect(effect) => {
                id == CMobEffect::PACKET_ID
                    && u8::read(&mut payload).is_ok()
                    && VarInt::read(&mut payload).is_ok_and(|e| e.0 == effect)
            }
        }
    }
}

/// Replaceable metadata belongs to one pairing. A new pairing gets a complete
/// snapshot from `AddActor`, even if the previous client rejected an update.
#[derive(Default)]
pub struct PendingActorData {
    updates: Mutex<FxHashMap<Uuid, PendingUpdate>>,
}

struct PendingUpdate {
    viewer: std::sync::Weak<TrackingViewer>,
    packet: Arc<CSetActorData>,
    retries: u8,
    skip_ticks: u8,
}

impl PendingActorData {
    fn updates(&self) -> std::sync::MutexGuard<'_, FxHashMap<Uuid, PendingUpdate>> {
        self.updates.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn retry(&self, world: &World, id: i32) {
        if self.updates().is_empty() {
            return;
        }
        if let Some(tracked) = world.entity_tracker.get_tracked_entity(id) {
            self.send(&tracked, None);
        } else {
            self.updates().clear();
        }
    }

    pub(crate) fn send(&self, tracked: &TrackedEntity, data: Option<&SyncedActorDataList>) {
        let packet_for = |actor_data| {
            Arc::new(CSetActorData {
                target_runtime_id: VarULong(tracked.entity_id as u64),
                actor_data,
                synced_properties: PropertySyncData::default(),
                tick: VarULong(0),
            })
        };
        let fresh = data.cloned().map(packet_for);
        let viewers = tracked.bedrock_viewers();
        let mut pending = self.updates();
        pending.retain(|_, entry| entry.viewer.strong_count() > 0);
        let mut sends = Vec::new();
        for viewer in viewers {
            let id = viewer.player.gameprofile.id;
            let spawn_queued = viewer.bedrock_spawn_queued.load(Ordering::Acquire);
            let pairing = Arc::downgrade(&viewer);
            let previous = pending
                .get_mut(&id)
                .filter(|old| old.viewer.ptr_eq(&pairing));
            let packet = if let Some(fresh) = &fresh {
                let packet = previous.map_or_else(
                    || fresh.clone(),
                    |old| {
                        let mut merged = old.packet.actor_data.clone();
                        merged.0.extend(fresh.actor_data.0.clone());
                        packet_for(merged)
                    },
                );
                pending.insert(
                    id,
                    PendingUpdate {
                        viewer: pairing,
                        packet: packet.clone(),
                        retries: 0,
                        skip_ticks: 0,
                    },
                );
                packet
            } else if let Some(old) = previous {
                if !spawn_queued {
                    continue;
                }
                // Retry promptly after transient rejection. A persistent veto
                // should cost at most one attempt per second after two retries.
                if old.skip_ticks > 0 {
                    old.skip_ticks -= 1;
                    continue;
                }
                old.retries = old.retries.saturating_add(1);
                if old.retries >= 2 {
                    old.skip_ticks = 19;
                }
                old.packet.clone()
            } else {
                continue;
            };
            // An AddActor observer can synchronously publish newer metadata.
            // Keep it pending until this pairing has actually queued the actor.
            if spawn_queued {
                sends.push((viewer, packet));
            }
        }
        drop(pending);
        for (viewer, packet) in sends {
            let id = viewer.player.gameprofile.id;
            let current = |updates: &FxHashMap<Uuid, PendingUpdate>| {
                updates
                    .get(&id)
                    .is_some_and(|update| Arc::ptr_eq(&update.packet, &packet))
            };
            if !current(&self.updates()) {
                continue;
            }
            // Observers run before the guard is acquired. A nested update
            // supersedes the older packet through enqueue and acknowledgment.
            let sent = tracked.send_bedrock_viewer(&viewer, packet.as_ref(), || {
                let updates = self.updates();
                current(&updates).then_some(updates)
            });
            if sent {
                let mut updates = self.updates();
                if current(&updates) {
                    updates.remove(&id);
                }
            }
        }
    }
}

struct TrackingViewer {
    bedrock_spawn_queued: AtomicBool,
    forgotten: AtomicBool,
    /// Packed yaw and pitch with which the entity looks at this player, see
    /// [`Entity::look_range`].
    looks_at: AtomicCell<Option<[u8; 2]>>,
    player: Arc<Player>,
}

pub struct TrackedEntity {
    pub entity: Arc<dyn EntityBase>,
    pub entity_id: i32,
    pub tracking_range: u32,
    pub update_interval: u32,
    pub track_deltas: bool,
    seen_by: RwLock<FxHashMap<Uuid, Arc<TrackingViewer>>>,
    retired: AtomicBool,
    /// Bedrock players in `seen_by`.
    bedrock_watchers: AtomicU32,
    pub last_section_pos: AtomicCell<Vector3<i32>>,
    pos_dirty: AtomicBool,
    tick_count: AtomicU32,
    teleport_delay: AtomicU32,
    was_on_ground: AtomicBool,
    was_riding: AtomicBool,
    bedrock_pos: AtomicCell<Vector3<f64>>,
    /// Packed pitch, yaw, head yaw.
    bedrock_rot: AtomicCell<[u8; 3]>,
    /// The entity that this one rides on the screens, see [`World::show_riding`].
    shown_vehicle: OnceLock<Weak<dyn EntityBase>>,
    /// What Java players see of a mob that a pack gives its own look.
    displays: Option<MobDisplays>,
}

/// Whether the entity turned since the last time that the viewers were told.
fn has_turned(entity: &Entity) -> bool {
    pack_degrees(entity.yaw.load()) != entity.last_sent_yaw.load(Relaxed)
        || pack_degrees(entity.pitch.load()) != entity.last_sent_pitch.load(Relaxed)
        || pack_degrees(entity.head_yaw.load()) != entity.last_sent_head_yaw.load(Relaxed)
}

impl TrackedEntity {
    #[must_use]
    pub fn new(
        entity: Arc<dyn EntityBase>,
        range: u32,
        update_interval: u32,
        track_deltas: bool,
    ) -> Self {
        let base = entity.get_entity();
        let entity_id = base.entity_id;
        let pos = entity.tracking_position();
        let on_ground = base.on_ground.load(Relaxed);
        let bedrock_pos = entity.bedrock_pos();
        let rot = [
            pack_degrees(base.pitch.load()),
            pack_degrees(base.yaw.load()),
            pack_degrees(base.head_yaw.load()),
        ];
        let [pitch, yaw, head_yaw, _] = entity.bedrock_rotation();
        // Vanilla `ServerEntity` ctor: sync state starts at the current values.
        base.last_sent_pos.store(pos);
        base.last_sent_velocity.store(base.velocity.load());
        base.last_sent_pitch.store(rot[0], Relaxed);
        base.last_sent_yaw.store(rot[1], Relaxed);
        base.last_sent_head_yaw.store(rot[2], Relaxed);
        let last_section_pos = chunk_section_from_pos(&base.block_pos.load());
        let displays = MobDisplays::of(base);
        Self {
            entity,
            entity_id,
            tracking_range: range,
            update_interval,
            track_deltas,
            seen_by: RwLock::default(),
            retired: AtomicBool::new(false),
            bedrock_watchers: AtomicU32::new(0),
            last_section_pos: AtomicCell::new(last_section_pos),
            pos_dirty: AtomicBool::new(false),
            tick_count: AtomicU32::new(0),
            teleport_delay: AtomicU32::new(0),
            was_on_ground: AtomicBool::new(on_ground),
            was_riding: AtomicBool::new(false),
            bedrock_pos: AtomicCell::new(bedrock_pos),
            bedrock_rot: AtomicCell::new([pitch, yaw, head_yaw].map(pack_degrees)),
            shown_vehicle: OnceLock::new(),
            displays,
        }
    }

    fn shown_vehicle(&self) -> Option<Arc<dyn EntityBase>> {
        self.shown_vehicle.get()?.upgrade()
    }

    /// The tracker of the entity that this one rides on the screens.
    fn tracked_shown_vehicle(&self) -> Option<Arc<Self>> {
        let vehicle = self.shown_vehicle()?;
        let world = self.entity.get_entity().world.load();
        (world.entity_tracker).get_tracked_entity(vehicle.get_entity().entity_id)
    }

    #[must_use]
    pub fn has_bedrock_watchers(&self) -> bool {
        self.bedrock_watchers.load(Relaxed) > 0
    }

    #[must_use]
    pub fn has_viewers(&self) -> bool {
        !self
            .seen_by
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    }

    #[must_use]
    pub fn is_seen_by(&self, uuid: &Uuid) -> bool {
        self.seen_by
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(uuid)
    }

    /// Vanilla `ServerEntity.sendChanges`. Non-player entities only.
    pub fn send_changes(&self, world: &World) {
        let entity = self.entity.get_entity();
        let look_range = entity.look_range.load();
        let is_walking = look_range > 0.0
            && (self.entity.cast_any().downcast_ref::<MannequinEntity>())
                .is_some_and(MannequinEntity::is_walking);
        let mut turned = has_turned(entity);
        if let Some(display) = self.entity.get_display() {
            display.tick_bedrock_place(self.has_bedrock_watchers());
        }
        self.send_bedrock_move(entity, world);
        self.entity.send_bedrock_changes(self);
        let tick = self.tick_count.fetch_add(1, Relaxed);
        if tick.is_multiple_of(ITEM_FRAME_MAP_UPDATE_INTERVAL)
            && let Some(frame) = self.entity.cast_any().downcast_ref::<ItemFrameEntity>()
        {
            frame.send_map_data(world);
        }
        let needs_sync = entity.velocity_dirty.swap(false, Ordering::SeqCst);
        // Head yaw stays live every tick, only position/rotation sync is throttled.
        if tick.is_multiple_of(self.update_interval.max(1))
            || needs_sync
            || entity.synched_data.is_dirty()
        {
            let yaw = pack_degrees(entity.yaw.load());
            let pitch = pack_degrees(entity.pitch.load());
            let rot_changed = yaw != entity.last_sent_yaw.load(Relaxed)
                || pitch != entity.last_sent_pitch.load(Relaxed);

            if self.entity.is_passenger() || self.shown_vehicle.get().is_some() {
                if rot_changed {
                    self.send_move(entity, MoveSync::Rot, yaw, pitch, world);
                    entity.last_sent_yaw.store(yaw, Relaxed);
                    entity.last_sent_pitch.store(pitch, Relaxed);
                }
                entity.last_sent_pos.store(self.entity.tracking_position());
                entity.send_dirty_entity_data();
                self.was_riding.store(true, Relaxed);
            } else if let Some(steps) = self.entity.minecart_lerp_steps() {
                self.send_minecart_steps(entity, steps, tick, rot_changed, world);
                entity.last_sent_yaw.store(yaw, Relaxed);
                entity.last_sent_pitch.store(pitch, Relaxed);
            } else {
                let pos = self.entity.tracking_position();
                let sync = self.pick_move(entity, pos, tick, rot_changed);
                if needs_sync || self.track_deltas || entity.is_fall_flying() {
                    self.send_motion(entity, world, self.entity.projectile_acceleration_power());
                }
                if let Some(sync) = sync {
                    self.send_move(entity, sync, yaw, pitch, world);
                }
                entity.send_dirty_entity_data();
                if let Some(sync) = sync {
                    if sync.sends_position() {
                        entity.last_sent_pos.store(pos);
                    }
                    turned |= sync.sends_rotation();
                    if sync.sends_rotation() {
                        entity.last_sent_yaw.store(yaw, Relaxed);
                        entity.last_sent_pitch.store(pitch, Relaxed);
                    }
                }
                self.was_riding.store(false, Relaxed);
            }
        }

        // Vanilla `ServerEntity.sendChanges`: after the needsSync block, `syncVelocity`
        // (`hurtMarked`) sends motion to tracking players (and self, for players).
        if entity.sync_velocity.swap(false, Ordering::SeqCst) {
            self.send_motion(entity, world, None);
        }

        // Java `CHeadRot` is per-tick. Bedrock watchers of this entity get head yaw from
        // `send_bedrock_move` (`MoveActorDelta` HAS_HEAD_YAW), not from this packet.
        let head_yaw = pack_degrees(entity.head_yaw.load());
        if head_yaw != entity.last_sent_head_yaw.load(Relaxed) {
            self.send_to_tracking_players(&CHeadRot::new(VarInt(self.entity_id), head_yaw), world);
            entity.last_sent_head_yaw.store(head_yaw, Relaxed);
        }

        if look_range > 0.0 && (turned || tick.is_multiple_of(LOOK_INTERVAL)) {
            let range = if is_walking { 0.0 } else { look_range };
            self.look_at_viewers(entity, range, turned);
        }

        if let Some(displays) = &self.displays {
            displays.tick(
                self.entity.as_ref(),
                tick,
                self.has_viewers(),
                |packets, has_new_name| self.send_display_changes(packets, has_new_name),
            );
        }
    }

    fn send_display_changes(&self, packets: &[Bytes], has_new_name: bool) {
        let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
        for viewer in seen_by.values() {
            let player = &viewer.player;
            let Some(client) = player
                .client
                .java()
                .filter(|_| self.shows_displays_to(player))
            else {
                continue;
            };
            (packets.iter().cloned()).for_each(|data| client.try_enqueue_packet(data));
            if has_new_name && let Some(data) = self.own_texts(player, Vec::new()) {
                client.try_enqueue_packet(data);
            }
        }
    }

    fn shows_displays_to(&self, player: &Player) -> bool {
        self.displays.is_some() && sees_displays(player, self.entity.get_entity())
    }

    /// Turns the entity to each viewer nearby, on the screen of this viewer only.
    fn look_at_viewers(&self, entity: &Entity, range: f64, turned: bool) {
        let eyes = self.entity.get_eye_pos();
        let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
        for viewer in seen_by.values() {
            let offset = viewer.player.eye_position() - eyes;
            let looks_at = (offset.length_squared() <= range * range).then(|| {
                let (yaw, pitch) = offset.look_rotation();
                [pack_degrees(yaw), pack_degrees(pitch)]
            });
            if viewer.looks_at.swap(looks_at) == looks_at && !(turned && looks_at.is_some()) {
                continue;
            }
            let own = [entity.yaw.load(), entity.pitch.load()].map(pack_degrees);
            let [yaw, pitch] = looks_at.unwrap_or(own);
            let head_yaw = looks_at.map_or_else(|| pack_degrees(entity.head_yaw.load()), |_| yaw);
            self.send_rotation(&viewer.player, [yaw, pitch, head_yaw]);
        }
    }

    fn send_rotation(&self, player: &Player, [yaw, pitch, head_yaw]: [u8; 3]) {
        let id = VarInt(self.entity_id);
        match player.client.as_ref() {
            ClientPlatform::Java(_) => {
                let on_ground = self.entity.get_entity().on_ground.load(Relaxed);
                player.try_send_client_packet(&CUpdateEntityRot::new(id, yaw, pitch, on_ground));
                player.try_send_client_packet(&CHeadRot::new(id, head_yaw));
            }
            ClientPlatform::Bedrock(client)
                if self.entity.get_entity().entity_type == &EntityType::MANNEQUIN =>
            {
                let packet = self.bedrock_player_move([pitch, yaw, head_yaw], false);
                client.try_enqueue_client_packet(&packet);
            }
            ClientPlatform::Bedrock(client) => {
                let flags = MOVE_ACTOR_DELTA_FLAG_HAS_PITCH
                    | MOVE_ACTOR_DELTA_FLAG_HAS_YAW
                    | MOVE_ACTOR_DELTA_FLAG_HAS_HEAD_YAW;
                let id = VarULong(self.entity_id as u64);
                client.try_enqueue_client_packet(&CMoveActorDelta::new(
                    id, flags, 0.0, 0.0, 0.0, pitch, yaw, head_yaw,
                ));
            }
            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    fn pick_move(
        &self,
        entity: &Entity,
        pos: Vector3<f64>,
        tick: u32,
        rot_changed: bool,
    ) -> Option<MoveSync> {
        let teleport_delay = self.teleport_delay.fetch_add(1, Relaxed) + 1;
        let base = entity.last_sent_pos.load();
        let send_pos = (pos - base).length_squared() >= f64::from(7.629_394_5e-6f32)
            || tick.is_multiple_of(60);
        let delta = match (
            i16::try_from(encode_pos(pos.x) - encode_pos(base.x)),
            i16::try_from(encode_pos(pos.y) - encode_pos(base.y)),
            i16::try_from(encode_pos(pos.z) - encode_pos(base.z)),
        ) {
            (Ok(x), Ok(y), Ok(z)) => Some(Vector3::new(x, y, z)),
            _ => None,
        };
        let on_ground = entity.on_ground.load(Relaxed);
        let is_arrow = [
            &EntityType::ARROW,
            &EntityType::SPECTRAL_ARROW,
            &EntityType::TRIDENT,
        ]
        .contains(&entity.entity_type);

        match delta {
            Some(delta)
                if !entity.requires_precise_position.load(Relaxed)
                    && teleport_delay <= 400
                    && !self.was_riding.load(Relaxed)
                    && self.was_on_ground.load(Relaxed) == on_ground =>
            {
                if (send_pos && rot_changed) || is_arrow {
                    Some(MoveSync::PosRot(delta))
                } else if send_pos {
                    Some(MoveSync::Pos(delta))
                } else if rot_changed {
                    Some(MoveSync::Rot)
                } else {
                    None
                }
            }
            _ => {
                self.was_on_ground.store(on_ground, Relaxed);
                self.teleport_delay.store(0, Relaxed);
                Some(MoveSync::Absolute)
            }
        }
    }

    /// Vanilla `handleMinecartPosRot`: experimental carts move along their track steps.
    fn send_minecart_steps(
        &self,
        entity: &Entity,
        steps: &Mutex<Vec<MinecartStep>>,
        tick: u32,
        rot_changed: bool,
        world: &World,
    ) {
        entity.send_dirty_entity_data();
        let pos = entity.pos.load();
        let steps = std::mem::take(&mut *steps.lock().unwrap_or_else(PoisonError::into_inner));
        let id = VarInt(self.entity_id);
        if steps.is_empty() {
            let velocity = entity.velocity.load();
            // Vanilla never updates `lastSentMovement` here.
            let velocity_changed =
                velocity.squared_distance_to_vec(&entity.last_sent_velocity.load()) > 1.0e-7;
            let pos_changed = (pos - entity.last_sent_pos.load()).length_squared()
                >= f64::from(7.629_394_5e-6f32);
            if pos_changed || tick.is_multiple_of(60) || rot_changed || velocity_changed {
                let step = MinecartStep {
                    position: pos,
                    movement: velocity,
                    yaw: entity.yaw.load(),
                    pitch: entity.pitch.load(),
                    weight: 1.0,
                };
                self.send_to_tracking_players(&CMoveMinecartAlongTrack::new(id, &[step]), world);
            }
        } else {
            self.send_to_tracking_players(&CMoveMinecartAlongTrack::new(id, &steps), world);
        }
        entity.last_sent_pos.store(pos);
    }

    fn send_motion(&self, entity: &Entity, world: &World, projectile_power: Option<f64>) {
        let velocity = entity.velocity.load();
        if entity.velocity_changed_since_sent() {
            entity.last_sent_velocity.store(velocity);
            let motion = CEntityVelocity::new(VarInt(self.entity_id), velocity);
            let bedrock_motion = CSetActorMotion {
                target_runtime_id: VarULong(self.entity_id as u64),
                motion: velocity.to_f32_lossy(),
                tick: VarULong(0),
            };
            if let Some(power) = projectile_power {
                self.send_projectile_motion(&motion, power);
                self.send_to_tracking_players_bedrock(&bedrock_motion, world);
            } else {
                self.send_to_tracking_players_editioned(&motion, &bedrock_motion, world);
            }
        }
    }

    /// Java `ServerEntity.sendChanges` sends motion and acceleration in one bundle.
    fn send_projectile_motion(&self, motion: &CEntityVelocity, power: f64) {
        // Java observers run on the writer, so enqueuing cannot reenter the tracker.
        let viewers = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
        let mut java_viewers = viewers
            .values()
            .filter_map(|viewer| viewer.player.client.java().map(|client| (viewer, client)))
            .peekable();
        if java_viewers.peek().is_none() || self.entity.get_entity().is_removed() {
            return;
        }
        let power = CProjectilePower::new(VarInt(self.entity_id), power, 0.0, 0.0);
        let (Ok(motion), Ok(power)) = (
            JavaClient::encode_packet(motion),
            JavaClient::encode_packet(&power),
        ) else {
            return;
        };
        for (viewer, client) in java_viewers {
            self.enqueue_java_pairing(client, viewer, motion.clone(), Some(power.clone()));
        }
    }

    fn enqueue_java_pairing(
        &self,
        client: &JavaClient,
        viewer: &Arc<TrackingViewer>,
        data: Bytes,
        power: Option<Bytes>,
    ) {
        let viewer = viewer.clone();
        let entity_id = self.entity_id;
        client.enqueue_entity_packets(
            data,
            power,
            move || !viewer.forgotten.load(Ordering::Acquire),
            move |extra| Self::filter_java_pairing_extra(entity_id, extra),
        );
    }

    /// Java only -> Bedrock uses [`Self::send_bedrock_move`].
    fn send_move(&self, entity: &Entity, sync: MoveSync, yaw: u8, pitch: u8, world: &World) {
        let on_ground = entity.on_ground.load(Relaxed);
        let id = VarInt(self.entity_id);
        match sync {
            MoveSync::Pos(delta) => {
                self.send_to_tracking_players(&CUpdateEntityPos::new(id, delta, on_ground), world);
            }
            MoveSync::Rot => {
                self.send_to_tracking_players(
                    &CUpdateEntityRot::new(id, yaw, pitch, on_ground),
                    world,
                );
            }
            MoveSync::PosRot(delta) => self.send_to_tracking_players(
                &CUpdateEntityPosRot::new(id, delta, yaw, pitch, on_ground),
                world,
            ),
            MoveSync::Absolute => {
                let head_yaw = entity.head_yaw.load();
                self.send_to_tracking_players(
                    &CEntityPositionSync::new(
                        id,
                        self.entity.tracking_position(),
                        entity.velocity.load(),
                        entity.yaw.load(),
                        entity.pitch.load(),
                        head_yaw,
                        on_ground,
                    ),
                    world,
                );
                entity
                    .last_sent_head_yaw
                    .store(pack_degrees(head_yaw), Relaxed);
            }
        }
    }

    /// Bedrock -> every tick, only changed fields.
    fn send_bedrock_move(&self, entity: &Entity, world: &World) {
        let display = self.entity.get_display();
        let pos = self.entity.bedrock_pos();
        let [pitch, yaw, head_yaw, _] = self.entity.bedrock_rotation();
        let rot = [pitch, yaw, head_yaw].map(pack_degrees);
        let last_pos = self.bedrock_pos.load();
        let last_rot = self.bedrock_rot.load();

        let mut flags = 0;
        // Bedrock has no seat for a display
        if display.is_some() || !self.entity.is_passenger() {
            for (now, last, flag) in [
                (pos.x, last_pos.x, MOVE_ACTOR_DELTA_FLAG_HAS_X),
                (pos.y, last_pos.y, MOVE_ACTOR_DELTA_FLAG_HAS_Y),
                (pos.z, last_pos.z, MOVE_ACTOR_DELTA_FLAG_HAS_Z),
            ] {
                if (now as f32).to_bits() != (last as f32).to_bits() {
                    flags |= flag;
                }
            }
        }
        for (i, flag) in [
            MOVE_ACTOR_DELTA_FLAG_HAS_PITCH,
            MOVE_ACTOR_DELTA_FLAG_HAS_YAW,
            MOVE_ACTOR_DELTA_FLAG_HAS_HEAD_YAW,
        ]
        .into_iter()
        .enumerate()
        {
            if rot[i] != last_rot[i] {
                flags |= flag;
            }
        }
        if flags == 0 {
            return;
        }

        if flags
            & (MOVE_ACTOR_DELTA_FLAG_HAS_X
                | MOVE_ACTOR_DELTA_FLAG_HAS_Y
                | MOVE_ACTOR_DELTA_FLAG_HAS_Z)
            != 0
        {
            self.bedrock_pos.store(pos);
        }
        self.bedrock_rot.store(rot);
        if !self.has_bedrock_watchers() {
            return;
        }
        if entity.entity_type == &EntityType::MANNEQUIN {
            let is_far = (pos - last_pos).length_squared() > BEDROCK_TELEPORT_DISTANCE_SQUARED;
            self.send_to_tracking_players_bedrock(&self.bedrock_player_move(rot, is_far), world);
            return;
        }
        if entity.on_ground.load(Relaxed) {
            flags |= MOVE_ACTOR_DELTA_FLAG_ON_GROUND;
        }
        if display.is_some_and(|display| display.get_teleport_duration() == 0) {
            flags |= MOVE_ACTOR_DELTA_FLAG_FORCE_MOVE;
        }
        self.send_to_tracking_players_bedrock(
            &CMoveActorDelta::new(
                VarULong(self.entity_id as u64),
                flags,
                pos.x as f32,
                pos.y as f32,
                pos.z as f32,
                rot[0],
                rot[1],
                rot[2],
            ),
            world,
        );
    }

    /// Bedrock clients move players only with this packet.
    fn bedrock_player_move(&self, [pitch, yaw, head_yaw]: [u8; 3], teleports: bool) -> CMovePlayer {
        let mode = if teleports {
            CMovePlayer::MODE_TELEPORT
        } else {
            CMovePlayer::MODE_NORMAL
        };
        // Vanilla `Mth.unpackDegrees`
        let degrees = |packed: u8| f32::from(packed as i8) * 360.0 / 256.0;
        CMovePlayer::new(
            VarULong(self.entity_id as u64),
            self.entity.bedrock_pos().to_f32_lossy(),
            degrees(pitch),
            degrees(yaw),
            degrees(head_yaw),
            mode,
            self.entity.get_entity().on_ground.load(Relaxed),
            VarULong(0),
            0,
            0,
            VarULong(0),
        )
    }

    fn collect_indirect_passengers(
        entity: &Arc<dyn EntityBase>,
        result: &mut Vec<Arc<dyn EntityBase>>,
    ) {
        if let Ok(passengers) = entity.get_entity().passengers.try_lock() {
            for passenger in passengers.iter() {
                result.push(passenger.clone());
                Self::collect_indirect_passengers(passenger, result);
            }
        }
    }

    #[must_use]
    pub fn get_effective_range(&self) -> u32 {
        if let Some(vehicle) = self.tracked_shown_vehicle() {
            return vehicle.get_effective_range();
        }
        let mut effective_range = self.tracking_range;
        let mut passengers = Vec::new();
        Self::collect_indirect_passengers(&self.entity, &mut passengers);
        for passenger in passengers {
            let passenger_range = passenger.get_entity().entity_type.client_tracking_range;
            if passenger_range > effective_range {
                effective_range = passenger_range;
            }
        }
        effective_range
    }

    fn broadcast_to_player(&self, player: &Player) -> bool {
        player.can_see(&self.entity.get_entity().entity_uuid)
            && (player.client.bedrock().is_none() || !self.entity.belongs_to_chunk())
            && self.entity.get_player().is_none_or(|target_player| {
                player.gamemode.load() == GameMode::Spectator
                    || target_player.gamemode.load() != GameMode::Spectator
            })
            // It would stay in the air without the entity that it rides
            && self.tracked_shown_vehicle().is_none_or(|vehicle| {
                vehicle.entity_id == player.entity_id() || vehicle.broadcast_to_player(player)
            })
    }

    pub fn update_player(&self, player: &Arc<Player>, _world: &World) {
        if player.get_entity().entity_id == self.entity_id {
            return;
        }
        let entity_chunk = self.entity.get_entity().chunk_pos.load();
        if !player
            .watched_section
            .load()
            .is_within_distance(entity_chunk.x, entity_chunk.y)
        {
            self.remove_player(player);
            return;
        }
        let player_pos = player.get_entity().pos.load();
        let player_vd = get_view_distance(player).get() as i32;
        let entity_pos = self.entity.get_entity().pos.load();
        self.update_player_in_view(
            player,
            player_pos,
            player_vd,
            entity_chunk,
            entity_pos,
            self.get_effective_range(),
            true,
        );
    }

    #[expect(clippy::too_many_arguments)]
    fn update_player_in_view(
        &self,
        player: &Arc<Player>,
        player_pos: Vector3<f64>,
        player_vd: i32,
        entity_chunk: Vector2<i32>,
        entity_pos: Vector3<f64>,
        effective_range: u32,
        chunk_changed: bool,
    ) {
        let dx = player_pos.x - entity_pos.x;
        let dz = player_pos.z - entity_pos.z;
        let dist_sq = dx * dx + dz * dz;

        let visible_range_blocks = f64::from((effective_range as i32).min(player_vd) * 16);
        let range_sq = visible_range_blocks * visible_range_blocks;

        let is_in_range = dist_sq <= range_sq || self.entity.belongs_to_chunk();
        if is_in_range && self.broadcast_to_player(player) {
            if !chunk_changed
                && self
                    .seen_by
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .contains_key(&player.gameprofile.id)
            {
                return;
            }
            // Vanilla `isChunkTracked`: never spawn before the chunk packet.
            if player
                .chunk_sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_chunk_ready(&entity_chunk)
            {
                if chunk_changed
                    && self
                        .seen_by
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .contains_key(&player.gameprofile.id)
                {
                    return;
                }
                self.add_pairing(player);
                return;
            }
        }
        self.remove_player(player);
    }

    pub fn update_players(&self, players: &[Arc<Player>], _world: &World) {
        if players.is_empty() {
            return;
        }
        let entity_chunk = self.entity.get_entity().chunk_pos.load();
        let mut lazy_state: Option<(Vector3<f64>, u32)> = None;
        for player in players {
            let player_entity = player.get_entity();
            if player_entity.entity_id == self.entity_id {
                continue;
            }
            if !player
                .watched_section
                .load()
                .is_within_distance(entity_chunk.x, entity_chunk.y)
            {
                self.remove_player(player);
                continue;
            }
            let (entity_pos, effective_range) = *lazy_state.get_or_insert_with(|| {
                (
                    self.entity.get_entity().pos.load(),
                    self.get_effective_range(),
                )
            });
            let player_pos = player_entity.pos.load();
            let player_vd = get_view_distance(player).get() as i32;
            self.update_player_in_view(
                player,
                player_pos,
                player_vd,
                entity_chunk,
                entity_pos,
                effective_range,
                true,
            );
        }
    }

    fn update_players_from_views(&self, views: &PlayerViews<'_>, chunk_changed: bool) {
        let entity_chunk = self.entity.get_entity().chunk_pos.load();
        let watched = |view: &PlayerViewSnapshot<'_>| {
            view.watched
                .is_within_distance(entity_chunk.x, entity_chunk.y)
        };
        let too_far: Vec<_> = self
            .seen_by
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .filter_map(|id| Some(&views.snapshots[*views.by_player.get(id)?]))
            .filter(|view| view.entity_id != self.entity_id && !watched(view))
            .collect();
        for view in too_far {
            self.remove_player(view.player);
        }
        let mut lazy_state: Option<(Vector3<f64>, u32)> = None;
        for &index in views.cells.near(entity_chunk) {
            let snap = &views.snapshots[index];
            if snap.entity_id == self.entity_id || !watched(snap) {
                continue;
            }
            let (entity_pos, effective_range) = *lazy_state.get_or_insert_with(|| {
                (
                    self.entity.get_entity().pos.load(),
                    self.get_effective_range(),
                )
            });
            self.update_player_in_view(
                snap.player,
                snap.pos,
                snap.view_distance,
                entity_chunk,
                entity_pos,
                effective_range,
                chunk_changed,
            );
        }
    }

    pub fn add_pairing(&self, player: &Arc<Player>) {
        if let Some(viewer) = self.insert_viewer(player) {
            self.send_pairing(&viewer);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn send_pairing(&self, viewer: &Arc<TrackingViewer>) {
        let player = &viewer.player;
        let lock_if_current = || self.lock_current_viewer(viewer);
        let filter_stale = |extra: Bytes| (!self.is_bedrock_pairing_actor(&extra)).then_some(extra);
        let mut enqueue = |data: Bytes| match player.client.as_ref() {
            ClientPlatform::Java(client) => {
                if let Some(_guard) = lock_if_current() {
                    self.enqueue_java_pairing(client, viewer, data, None);
                }
            }
            ClientPlatform::Bedrock(client) => {
                if lock_if_current().is_some() {
                    let spawn = self.entity.get_entity().entity_type == &EntityType::WARDEN
                        && self.is_bedrock_actor_spawn(&data);
                    let queued = client.try_enqueue_with_replacement(
                        data,
                        lock_if_current,
                        |extra| spawn && self.is_bedrock_actor_spawn(extra),
                        filter_stale,
                    );
                    if spawn && queued {
                        viewer.bedrock_spawn_queued.store(true, Ordering::Release);
                    }
                }
            }
            ClientPlatform::SimulatedPlayer(_) => {}
        };
        match player.client.as_ref() {
            ClientPlatform::Java(client) => {
                self.entity.send_java_spawn_packets(client, &mut enqueue);
                if let Some(displays) = &self.displays
                    && self.shows_displays_to(player)
                {
                    displays.spawn(self.entity.as_ref(), &mut enqueue);
                }
            }
            ClientPlatform::Bedrock(client) => {
                let target_player = self.entity.get_player();
                let entries = &client.temporary_list_entries;
                let mut owner = None;
                self.entity.send_bedrock_spawn_packets(client, &mut |data| {
                    let Some(target) = target_player else {
                        return enqueue(data);
                    };
                    let uuid = target.gameprofile.id;
                    if Self::player_list_entry(&data, uuid, CPlayerList::ACTION_ADD) {
                        // Only an accepted ADD transfers cleanup to a newer pairing.
                        let mut pending = None;
                        if lock_if_current().is_some()
                            && client.try_enqueue_with_replacement(
                                data,
                                || {
                                    let viewer = lock_if_current()?;
                                    pending = Some(
                                        entries.lock().unwrap_or_else(PoisonError::into_inner),
                                    );
                                    Some(viewer)
                                },
                                |extra| {
                                    // Legacy player-list packet IDs belong to the translator.
                                    !client.is_current_protocol()
                                        || Self::player_list_entry(
                                            extra,
                                            uuid,
                                            CPlayerList::ACTION_ADD,
                                        )
                                },
                                |extra| {
                                    Self::without_list_entry(extra, uuid, CPlayerList::ACTION_ADD)
                                        .and_then(filter_stale)
                                },
                            )
                            && let Some(mut pending) = pending
                        {
                            let token = Arc::new(());
                            owner = Some(Arc::downgrade(&token));
                            pending.insert(uuid, token);
                        }
                    } else if Self::player_list_entry(&data, uuid, CPlayerList::ACTION_REMOVE) {
                        if let Some(token) = owner.as_ref() {
                            client.enqueue_list_cleanup(data, |protocol, extras| {
                                self.validate_list_cleanup(
                                    viewer, target, token, entries, protocol, extras,
                                )
                            });
                        }
                    } else {
                        enqueue(data);
                    }
                });
                if let (Some(target), Some(token)) = (target_player, owner) {
                    let mut pending = entries.lock().unwrap_or_else(PoisonError::into_inner);
                    if token.strong_count() != 0 {
                        pending.remove(&target.gameprofile.id);
                    }
                }
            }
            ClientPlatform::SimulatedPlayer(_) => {}
        }
        if lock_if_current().is_none() {
            return;
        }
        player.try_restore_vehicle(&self.entity);

        if let Some(target_player) = self.entity.get_player() {
            let skin_parts = target_player.config.load().skin_parts;
            let target_entity = target_player.get_entity();
            let target_id = target_entity.entity_id;

            if let ClientPlatform::Java(client) = player.client.as_ref() {
                let version = CURRENT_MC_VERSION;
                let mut buf = Vec::new();
                for meta in [
                    Metadata::new(
                        puffkin_data::tracked_data::player::PLAYER_MODE_CUSTOMISATION,
                        skin_parts,
                    ),
                    Metadata::new(
                        puffkin_data::tracked_data::player::PLAYER_MODE_CUSTOMIZATION_ID,
                        skin_parts,
                    ),
                ] {
                    let _ = meta.write(&mut buf, &version);
                }
                buf.put_u8(255);
                let meta_packet = CSetEntityMetadata::new(target_id.into(), buf.into());
                if let Ok(packet_data) = client.serialize_packet(&meta_packet) {
                    enqueue(packet_data);
                }

                let head_yaw = target_entity.head_yaw.load();
                // TODO: use `puffkin_util::math::pack_degrees`.
                let head_rot_packet = CHeadRot::new(
                    target_id.into(),
                    (head_yaw * 256.0 / 360.0).rem_euclid(256.0) as u8,
                );
                if let Ok(data) = client.serialize_packet(&head_rot_packet) {
                    enqueue(data);
                }
            }
        } else if self.entity.get_living_entity().is_some()
            && let ClientPlatform::Java(client) = player.client.as_ref()
        {
            let head_yaw = self.entity.get_entity().head_yaw.load();
            // TODO: use `puffkin_util::math::pack_degrees`.
            let head_rot_packet = CHeadRot::new(
                self.entity_id.into(),
                (head_yaw * 256.0 / 360.0).rem_euclid(256.0) as u8,
            );
            if let Ok(data) = client.serialize_packet(&head_rot_packet) {
                enqueue(data);
            }
        }

        let vel = self.entity.get_entity().velocity.load();
        if vel.length_squared() > 1e-4 {
            match player.client.as_ref() {
                ClientPlatform::Java(client) => {
                    let motion = CEntityVelocity::new(self.entity_id.into(), vel);
                    if let Ok(data) = client.serialize_packet(&motion) {
                        enqueue(data);
                    }
                }
                ClientPlatform::Bedrock(client) => {
                    let motion =
                        puffkin_protocol::bedrock::client::set_actor_motion::CSetActorMotion {
                            target_runtime_id: (self.entity_id as u64).into(),
                            motion: vel.to_f32_lossy(),
                            tick: 0u64.into(),
                        };
                    if let Ok(data) = client.serialize_packet(&motion) {
                        enqueue(data);
                    }
                }
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }

        if let Some(client) = player.client.java()
            && let Some(non_default) = self
                .entity
                .get_entity()
                .synched_data
                .get_non_default_values_for_version(&CURRENT_MC_VERSION)
        {
            let data = if self.shows_displays_to(player) {
                hidden(self.entity.get_entity(), &non_default)
            } else {
                let packet = CSetEntityMetadata::new(self.entity_id.into(), non_default);
                client.serialize_packet(&packet).ok()
            };
            data.into_iter().for_each(&mut enqueue);
        }
        if let Some(data) = self.own_texts(player, Vec::new()) {
            enqueue(data);
        }

        if let Some(living) = self.entity.get_living_entity() {
            match player.client.as_ref() {
                ClientPlatform::Java(client) => {
                    // Acquire the viewer before equipment or effects on both platforms.
                    let Some(_viewer) = lock_if_current() else {
                        return;
                    };
                    let attributes = changed_java_properties(living);
                    if !attributes.is_empty()
                        && let Ok(data) = client.serialize_packet(&CUpdateAttributes::new(
                            self.entity_id.into(),
                            attributes,
                        ))
                    {
                        self.enqueue_java_pairing(client, viewer, data, None);
                    }
                    if !self.shows_displays_to(player)
                        && let Ok(gear) = living.entity_equipment.try_lock()
                    {
                        let equipment: Vec<_> = gear
                            .equipment
                            .iter()
                            .filter(|(_, stack)| !stack.is_empty())
                            .map(|(slot, stack)| {
                                (
                                    slot.discriminant(),
                                    ItemStackSerializer::from(stack.clone()),
                                )
                            })
                            .collect();
                        if !equipment.is_empty()
                            && let Ok(data) = client.serialize_packet(&CSetEquipment::new(
                                self.entity_id.into(),
                                equipment,
                            ))
                        {
                            self.enqueue_java_pairing(client, viewer, data, None);
                        }
                    }
                    if let Ok(effects) = living.active_effects.try_lock() {
                        for effect in effects.values() {
                            let (packet, _) = crate::entity::effect::effect_update_packets(
                                self.entity_id,
                                effect,
                                false,
                                puffkin_protocol::bedrock::client::CMobEffect::EVENT_ADD,
                            );
                            if let Ok(data) = client.serialize_packet(&packet) {
                                self.enqueue_java_pairing(client, viewer, data, None);
                            }
                        }
                    }
                }
                ClientPlatform::Bedrock(client) => {
                    self.send_bedrock_equipment(viewer, client, living);
                    self.send_bedrock_effects(viewer, client, living);
                }
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }

        let entity = self.entity.get_entity();
        self.send_pairing_passengers(viewer, entity);
        if let Some(vehicle) = entity.get_vehicle().or_else(|| self.shown_vehicle()) {
            self.send_pairing_passengers(viewer, vehicle.get_entity());
        }
    }

    fn rider_role(mut ids: impl Iterator<Item = i32>, rider: i64) -> Option<u8> {
        ids.position(|id| i64::from(id) == rider)
            .map(|index| if index == 0 { 1 } else { 2 })
    }

    // A dismount only unlinks the departing rider. Reobserve one changed role,
    // after any independent extras from the stale attempt. Never retry cancellation.
    fn send_rider_role(role: u8, mut send: impl FnMut(u8) -> Option<(u8, bool)>) {
        if let Some((current, true)) = send(role)
            && current != role
        {
            let _ = send(current);
        }
    }

    fn send_pairing_passengers(&self, viewer: &Arc<TrackingViewer>, vehicle: &Entity) {
        use puffkin_protocol::bedrock::client::CSetActorLink;
        let rider_side = vehicle.entity_id != self.entity_id;
        match viewer.player.client.as_ref() {
            ClientPlatform::Java(client) => {
                // Java observers run on the writer. Order this snapshot before any dismount.
                let Some(_guard) = self.lock_current_viewer(viewer) else {
                    return;
                };
                let Ok(passengers) = vehicle.passengers.try_lock() else {
                    return;
                };
                let ids = vehicle.shown_passenger_ids(&passengers);
                if !ids.is_empty()
                    && (!rider_side || ids.contains(&VarInt(self.entity_id)))
                    && let Ok(data) = client
                        .serialize_packet(&CSetPassengers::new(VarInt(vehicle.entity_id), &ids))
                {
                    self.enqueue_java_pairing(client, viewer, data, None);
                }
            }
            ClientPlatform::Bedrock(client) => {
                for link in vehicle.bedrock_actor_links() {
                    let rider = link.rider_unique_id.0;
                    if rider_side && rider != i64::from(self.entity_id) {
                        continue;
                    }
                    let mut packet = CSetActorLink { link };
                    Self::send_rider_role(packet.link.link_type, |role| {
                        packet.link.link_type = role;
                        let data = client.serialize_packet(&packet).ok()?;
                        let mut observed = None;
                        self.enqueue_bedrock_update(
                            viewer,
                            client,
                            data,
                            &vehicle.passengers,
                            |passengers, primary| {
                                let accepted = primary.is_some();
                                let ids = passengers.iter().map(|p| p.get_entity().entity_id);
                                observed =
                                    Self::rider_role(ids, rider).map(|current| (current, accepted));
                                if observed.is_some_and(|(current, _)| current == role) {
                                    return None;
                                }
                                // An accepted primary gets a retry. A cancelled one may
                                // already have a replacement for the new seat.
                                Some(BedrockUpdate::Link {
                                    vehicle: i64::from(vehicle.entity_id),
                                    rider,
                                    replacement_role: observed.and_then(|(current, accepted)| {
                                        (!accepted).then_some(current)
                                    }),
                                })
                            },
                        );
                        observed
                    });
                }
            }
            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    fn validate_list_cleanup<'a>(
        &'a self,
        viewer: &'a Arc<TrackingViewer>,
        target: &'a Player,
        owner: &std::sync::Weak<()>,
        entries: &'a crate::net::bedrock::TemporaryListEntries,
        current_protocol: bool,
        extras: &mut Vec<Bytes>,
    ) -> (bool, impl Sized + use<'a>) {
        let tracking = self.lock_current_viewer(viewer);
        let visibility = target
            .tab_list_visibility
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let entries = entries.lock().unwrap_or_else(PoisonError::into_inner);
        let remove = !target.tab_list_listed.load(Relaxed) && owner.strong_count() != 0;
        // A temporary list entry can outlive tracking, but its actor extras cannot.
        if current_protocol {
            extras.retain_mut(|extra| {
                if tracking.is_none() && self.is_bedrock_pairing_actor(extra) {
                    return false;
                }
                if !remove {
                    let Some(filtered) = Self::without_list_entry(
                        std::mem::take(extra),
                        target.gameprofile.id,
                        CPlayerList::ACTION_REMOVE,
                    ) else {
                        return false;
                    };
                    *extra = filtered;
                }
                true
            });
        } else if !remove || tracking.is_none() {
            extras.clear();
        }
        (remove, (tracking, visibility, entries))
    }

    fn player_list_entries(mut payload: &[u8]) -> Option<impl Iterator<Item = (u8, Uuid, &[u8])>> {
        if VarUInt::read(&mut payload).ok()?.0 as i32 != CPlayerList::PACKET_ID {
            return None;
        }
        let count = VarUInt::read(&mut payload).ok()?.0;
        Some((0..count).map_while(move |_| {
            let start = payload;
            let (action, uuid) = CPlayerList::read_entry_key(&mut payload)?;
            Some((action, uuid, &start[..start.len() - payload.len()]))
        }))
    }

    fn player_list_entry(payload: &[u8], uuid: Uuid, action: u8) -> bool {
        Self::player_list_entries(payload)
            .is_some_and(|mut entries| entries.any(|(kind, id, _)| kind == action && id == uuid))
    }

    pub(in crate::world) fn without_list_entry(
        data: Bytes,
        uuid: Uuid,
        action: u8,
    ) -> Option<Bytes> {
        if !Self::player_list_entry(&data, uuid, action) {
            return Some(data);
        }
        let mut kept = Vec::new();
        let mut count = 0;
        for (kind, id, entry) in Self::player_list_entries(&data)? {
            if kind != action || id != uuid {
                kept.extend_from_slice(entry);
                count += 1;
            }
        }
        if count == 0 {
            return None;
        }
        let mut packet = Vec::new();
        VarUInt(CPlayerList::PACKET_ID as u32)
            .write(&mut packet)
            .ok()?;
        VarUInt(count).write(&mut packet).ok()?;
        packet.extend(kept);
        Some(packet.into())
    }

    fn enqueue_bedrock_update<L: Lock>(
        &self,
        viewer: &Arc<TrackingViewer>,
        client: &crate::net::bedrock::BedrockClient,
        data: Bytes,
        state: &L,
        stale_update: impl FnOnce(&L::Value, Option<&mut Bytes>) -> Option<BedrockUpdate>,
    ) {
        if self.lock_current_viewer(viewer).is_none() {
            return;
        }
        // A state owner can broadcast to viewers. Wait for it outside the viewer lock.
        let current = OnceCell::new();
        client.try_enqueue_packet_data_filtering(
            data,
            |primary| loop {
                let viewer_guard = self.lock_current_viewer(viewer)?;
                let state_guard = match state.try_lock() {
                    Ok(guard) => guard,
                    Err(std::sync::TryLockError::Poisoned(err)) => err.into_inner(),
                    Err(std::sync::TryLockError::WouldBlock) => {
                        drop(viewer_guard);
                        drop(state.lock().unwrap_or_else(PoisonError::into_inner));
                        continue;
                    }
                };
                let stale = stale_update(&state_guard, primary);
                // Keep both guards through filtering and enqueue of replacement packets.
                current.get_or_init(|| (viewer_guard, state_guard, stale));
                return stale.is_none().then_some(());
            },
            |extra| {
                let stale = if let Some((_, _, Some(update))) = current.get() {
                    update.overlaps(self.entity_id, &extra)
                } else {
                    self.is_bedrock_pairing_actor(&extra)
                };
                (!stale).then_some(extra)
            },
        );
    }

    fn send_bedrock_equipment(
        &self,
        viewer: &Arc<TrackingViewer>,
        client: &crate::net::bedrock::BedrockClient,
        living: &crate::entity::living::LivingEntity,
    ) {
        use puffkin_data::data_component_impl::EquipmentSlot;
        use puffkin_data::item_stack::ItemStack;
        let Ok(guard) = living.entity_equipment.try_lock() else {
            return;
        };
        let gear = guard.clone();
        drop(guard);
        let send = |data, update, slots: &[EquipmentSlot]| {
            self.enqueue_bedrock_update(
                viewer,
                client,
                data,
                living.entity_equipment.as_ref(),
                |current, _| {
                    slots
                        .iter()
                        .any(|slot| {
                            let old = gear.equipment.get(slot).unwrap_or(ItemStack::EMPTY);
                            let new = current.equipment.get(slot).unwrap_or(ItemStack::EMPTY);
                            old.uid != new.uid || !old.are_equal(new)
                        })
                        .then_some(update)
                },
            );
        };
        for (slot, container_id) in [
            (EquipmentSlot::MAIN_HAND, 0),
            (EquipmentSlot::OFF_HAND, 119),
        ] {
            let stack = gear.equipment.get(&slot).unwrap_or(ItemStack::EMPTY);
            if !stack.is_empty()
                && let Ok(data) = client.serialize_packet(&living.bedrock_hand_packet(
                    stack,
                    container_id,
                    client.known_items(),
                ))
            {
                send(data, BedrockUpdate::Hand(container_id), &[slot]);
            }
        }
        let armor = [
            EquipmentSlot::HEAD,
            EquipmentSlot::CHEST,
            EquipmentSlot::LEGS,
            EquipmentSlot::FEET,
            EquipmentSlot::BODY,
        ];
        if armor.iter().any(|slot| {
            gear.equipment
                .get(slot)
                .is_some_and(|stack| !stack.is_empty())
        }) && let Ok(data) = client.serialize_packet(&living.bedrock_armor_from_equipment(
            &gear,
            &[],
            client.known_items(),
        )) {
            send(data, BedrockUpdate::Armor, &armor);
        }
    }

    fn send_bedrock_effects(
        &self,
        viewer: &Arc<TrackingViewer>,
        client: &crate::net::bedrock::BedrockClient,
        living: &crate::entity::living::LivingEntity,
    ) {
        use puffkin_protocol::bedrock::client::CMobEffect;
        for (effect, identity) in living.bedrock_pairing_effects() {
            let (_, packet) = crate::entity::effect::effect_update_packets(
                self.entity_id,
                &effect,
                false,
                CMobEffect::EVENT_ADD,
            );
            if let Ok(data) = client.serialize_packet(&packet) {
                self.enqueue_bedrock_update(
                    viewer,
                    client,
                    data,
                    &living.active_effects,
                    |active, primary| {
                        let stale = Some(BedrockUpdate::Effect(packet.effect_id.0));
                        let Some(current) = active.get(effect.effect_type) else {
                            return stale;
                        };
                        if identity.strong_count() == 0 {
                            return stale;
                        }
                        // Ordinary ticking preserves identity but shortens the remaining duration.
                        if current.duration != effect.duration
                            && client.is_current_protocol()
                            && let Some(data) = primary
                        {
                            let mut refreshed = packet;
                            refreshed.effect_duration_ticks = VarInt(current.duration);
                            let Ok(bytes) = client.serialize_packet(&refreshed) else {
                                return stale;
                            };
                            *data = bytes;
                        }
                        None
                    },
                );
            }
        }
    }

    fn java_pairing_actor(mut payload: &[u8]) -> Option<i32> {
        use puffkin_protocol::java::client::play::{
            CRemoveMobEffect, CSpawnEntity, CTeleportEntity, CUpdateMobEffect,
        };

        let id = payload.get_var_int().ok()?.0;
        if [
            CSpawnEntity::to_id(CURRENT_MC_VERSION),
            CUpdateEntityPos::to_id(CURRENT_MC_VERSION),
            CUpdateEntityPosRot::to_id(CURRENT_MC_VERSION),
            CUpdateEntityRot::to_id(CURRENT_MC_VERSION),
            CEntityPositionSync::to_id(CURRENT_MC_VERSION),
            CTeleportEntity::to_id(CURRENT_MC_VERSION),
            CMoveMinecartAlongTrack::to_id(CURRENT_MC_VERSION),
            CSetEntityMetadata::to_id(CURRENT_MC_VERSION),
            CHeadRot::to_id(CURRENT_MC_VERSION),
            CEntityVelocity::to_id(CURRENT_MC_VERSION),
            CProjectilePower::to_id(CURRENT_MC_VERSION),
            CUpdateMobEffect::to_id(CURRENT_MC_VERSION),
            CRemoveMobEffect::to_id(CURRENT_MC_VERSION),
            CUpdateAttributes::to_id(CURRENT_MC_VERSION),
            CSetEquipment::to_id(CURRENT_MC_VERSION),
        ]
        .contains(&id)
        {
            Some(payload.get_var_int().ok()?.0)
        } else {
            None
        }
    }

    fn java_link_update_overlaps(entity_id: i32, mut payload: &[u8]) -> bool {
        use puffkin_protocol::{ServerPacket, java::client::play::CSetEntityLink};

        let Ok(packet_id) = payload.get_var_int() else {
            return false;
        };
        if packet_id.0 == CSetEntityLink::to_id(CURRENT_MC_VERSION) {
            return CSetEntityLink::read(&mut payload, &CURRENT_MC_VERSION).is_ok_and(|link| {
                link.holding_entity_id == entity_id || link.attached_entity_id == entity_id
            });
        }
        if packet_id.0 != CSetPassengers::to_id(CURRENT_MC_VERSION) {
            return false;
        }
        if payload.get_var_int().is_ok_and(|id| id.0 == entity_id) {
            return true;
        }
        payload.get_var_int().is_ok_and(|count| {
            (0..count.0)
                .map_while(|_| payload.get_var_int().ok())
                .any(|id| id.0 == entity_id)
        })
    }

    fn filter_java_pairing_extra(entity_id: i32, data: Bytes) -> Option<Bytes> {
        (Self::java_pairing_actor(&data) != Some(entity_id)
            && !Self::java_link_update_overlaps(entity_id, &data))
        .then_some(data)
        .and_then(|data| Self::without_java_removal(data, entity_id))
    }

    fn without_java_removal(data: Bytes, entity_id: i32) -> Option<Bytes> {
        let mut payload = data.as_ref();
        if !payload
            .get_var_int()
            .is_ok_and(|id| id.0 == CRemoveEntities::to_id(CURRENT_MC_VERSION))
        {
            return Some(data);
        }
        let count = payload.get_var_int().ok()?.0;
        let mut ids = Vec::new();
        for _ in 0..count {
            let id = payload.get_var_int().ok()?;
            if id.0 != entity_id {
                ids.push(id);
            }
        }
        if ids.is_empty() {
            None
        } else if ids.len() == count as usize {
            Some(data)
        } else {
            JavaClient::encode_packet(&CRemoveEntities::new(&ids)).ok()
        }
    }

    // A cancelled AddActor may be replaced by an observer. Neither motion
    // nor a spawn for another actor makes this viewer ready for metadata.
    fn is_bedrock_actor_spawn(&self, mut payload: &[u8]) -> bool {
        use puffkin_protocol::bedrock::client::CAddActor;

        VarUInt::read(&mut payload).is_ok_and(|id| id.0 as i32 == CAddActor::PACKET_ID)
            && VarLong::read(&mut payload).is_ok_and(|id| id.0 == i64::from(self.entity_id))
            && VarULong::read(&mut payload).is_ok_and(|id| id.0 == self.entity_id as u64)
    }

    fn is_bedrock_pairing_actor(&self, mut payload: &[u8]) -> bool {
        use puffkin_protocol::bedrock::client::{
            CAddActor, CAddItemActor, CAddPainting, CAddPlayer, CMobEffect,
            mob_armor_equipment::CMobArmorEquipment, mob_equipment::CMobEquipment,
        };
        let Ok(id) = VarUInt::read(&mut payload) else {
            return false;
        };
        let id = id.0 as i32;
        if id == puffkin_protocol::bedrock::client::CSetActorLink::PACKET_ID {
            let actor = i64::from(self.entity_id);
            return (0..2).any(|_| VarLong::read(&mut payload).is_ok_and(|id| id.0 == actor));
        }
        if id == CRemoveActor::PACKET_ID {
            return VarLong::read(&mut payload).is_ok_and(|id| id.0 == i64::from(self.entity_id));
        }
        if id == CAddPlayer::PACKET_ID {
            let entity = self.entity.get_entity().entity_uuid;
            return Uuid::read(&mut payload).is_ok_and(|uuid| uuid == entity);
        }
        if [
            CAddActor::PACKET_ID,
            CAddItemActor::PACKET_ID,
            CAddPainting::PACKET_ID,
        ]
        .contains(&id)
        {
            return VarLong::read(&mut payload).is_ok_and(|id| id.0 == i64::from(self.entity_id));
        }
        if id == CPrimitiveShapes::PACKET_ID {
            // The only shapes are those of text displays, one for each packet
            return VarUInt::read(&mut payload).is_ok_and(|count| count.0 == 1)
                && VarULong::read(&mut payload).is_ok_and(|id| id.0 == self.entity_id as u64);
        }
        if id == CVibrationSignal::PACKET_ID {
            return CVibrationSignal::actor_target(payload) == Some(i64::from(self.entity_id));
        }
        if id == puffkin_protocol::bedrock::server::actor_event::SActorEvent::PACKET_ID {
            return self.entity.get_entity().entity_type == &EntityType::WARDEN
                && VarULong::read(&mut payload).is_ok_and(|id| id.0 == self.entity_id as u64);
        }
        [
            CMoveActorDelta::PACKET_ID,
            CSetActorMotion::PACKET_ID,
            CSetActorData::PACKET_ID,
            CMobEffect::PACKET_ID,
            CMobEquipment::PACKET_ID,
            CMobArmorEquipment::PACKET_ID,
        ]
        .contains(&id)
            && VarULong::read(&mut payload).is_ok_and(|id| id.0 == self.entity_id as u64)
    }

    fn lock_pairing_transitions(&self) -> std::sync::MutexGuard<'_, ()> {
        self.entity
            .get_entity()
            .tracking_pairing_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn java_removal(&self) -> Vec<Bytes> {
        let shown = self.entity.shown_as();
        let displays = display_ids(self.entity.get_entity());
        let ids: Vec<_> = (shown.ids.iter().copied())
            .chain(displays)
            .map(VarInt)
            .collect();
        let entities = JavaClient::encode_packet(&CRemoveEntities::new(&ids));
        let team = shown.team_removal();
        let team = team.and_then(|team| JavaClient::encode_packet(&team).ok());
        entities.into_iter().chain(team).collect()
    }

    // Called under the transition lock. Java events run later on the writer.
    fn begin_removal(&self, player: &Player, java_data: &OnceCell<Vec<Bytes>>) -> bool {
        match player.client.as_ref() {
            ClientPlatform::Java(client) => {
                for data in java_data.get_or_init(|| self.java_removal()) {
                    client.try_enqueue_packet(data.clone());
                }
                false
            }
            ClientPlatform::Bedrock(client) => {
                client.pending_actor_removals().insert(self.entity_id)
            }
            ClientPlatform::SimulatedPlayer(_) => false,
        }
    }

    fn finish_bedrock_removal(&self, player: &Player, world: &World) {
        let Some(client) = player.client.bedrock() else {
            return;
        };
        if self.entity.get_entity().entity_type == &EntityType::TEXT_DISPLAY {
            client.try_enqueue_client_packet(&CPrimitiveShapes {
                shapes: vec![PrimitiveShape::removal(self.entity_id as u64)],
            });
        }
        // A synchronous observer may re-pair this viewer, even on a replacement tracker.
        for id in self.entity.shown_as().ids {
            client.try_enqueue_client_packet(&CRemoveActor::new(VarLong(i64::from(id))));
        }
        let transition = self.lock_pairing_transitions();
        client.pending_actor_removals().remove(&self.entity_id);
        let current = world.entity_tracker.get_tracked_entity(self.entity_id);
        let tracker = current.as_deref().unwrap_or(self);
        let viewer = tracker
            .seen_by
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&player.gameprofile.id)
            .cloned();
        drop(transition);
        if let Some(viewer) = viewer
            && std::ptr::eq(viewer.player.as_ref(), player)
        {
            tracker.send_pairing(&viewer);
        }
    }

    pub fn broadcast_removed(&self, world: &World) {
        let transition = self.lock_pairing_transitions();
        let mut viewers = {
            let mut viewers = self.seen_by.write().unwrap_or_else(PoisonError::into_inner);
            self.retired.store(true, Relaxed);
            self.bedrock_watchers.store(0, Relaxed);
            std::mem::take(&mut *viewers)
        };
        let java_data = OnceCell::new();
        viewers.retain(|_, viewer| self.begin_removal(&viewer.player, &java_data));
        drop(transition);
        for viewer in viewers.values() {
            self.finish_bedrock_removal(&viewer.player, world);
        }
    }

    /// Vanilla `TrackedEntity.removePlayer`: despawn on the client, only if it was paired.
    pub fn remove_player(&self, player: &Player) {
        // `insert_viewer` makes its checks under the write lock, so a miss comes before them.
        if !self.is_paired_with(player) {
            return;
        }
        let transition = self.lock_pairing_transitions();
        if self.remove_viewer(player, false) && self.begin_removal(player, &OnceCell::new()) {
            drop(transition);
            self.finish_bedrock_removal(player, &self.entity.get_entity().world.load());
        }
    }

    /// Removes the entity for the Bedrock viewers and spawns it anew.
    pub(crate) fn pair_bedrock_viewers_again(&self) {
        for viewer in self.bedrock_viewers() {
            self.remove_player(&viewer.player);
            self.add_pairing(&viewer.player);
        }
    }

    /// Only a client-side reset invalidates queued spawns. An ordered removal must
    /// preserve the spawn for any intervening entity events.
    pub fn forget_player(&self, player: &Player) {
        self.remove_viewer(player, true);
    }

    fn is_paired_with(&self, player: &Player) -> bool {
        self.seen_by
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&player.gameprofile.id)
            .is_some_and(|viewer| std::ptr::eq(viewer.player.as_ref(), player))
    }

    fn remove_viewer(&self, player: &Player, forget: bool) -> bool {
        use std::collections::hash_map::Entry;

        let mut viewers = self.seen_by.write().unwrap_or_else(PoisonError::into_inner);
        if let Entry::Occupied(entry) = viewers.entry(player.gameprofile.id)
            && std::ptr::eq(entry.get().player.as_ref(), player)
        {
            if player.client.bedrock().is_some() {
                self.bedrock_watchers.fetch_sub(1, Relaxed);
            }
            let viewer = entry.remove();
            if forget {
                viewer.forgotten.store(true, Ordering::Release);
            }
            true
        } else {
            false
        }
    }

    fn insert_viewer(&self, player: &Arc<Player>) -> Option<Arc<TrackingViewer>> {
        use std::collections::hash_map::Entry;

        let _transition = self.lock_pairing_transitions();
        let mut viewers = self.seen_by.write().unwrap_or_else(PoisonError::into_inner);
        if self.retired.load(Relaxed) || self.entity.get_entity().is_removed() {
            return None;
        }
        // `Player::hide_player` may have run since the visibility check, and found no pairing.
        if !player.can_see(&self.entity.get_entity().entity_uuid) {
            return None;
        }
        let Entry::Vacant(entry) = viewers.entry(player.gameprofile.id) else {
            return None;
        };
        let viewer = Arc::new(TrackingViewer {
            bedrock_spawn_queued: AtomicBool::new(false),
            forgotten: AtomicBool::new(false),
            looks_at: AtomicCell::new(None),
            player: player.clone(),
        });
        entry.insert(viewer.clone());
        if let Some(client) = player.client.bedrock() {
            self.bedrock_watchers.fetch_add(1, Relaxed);
            if client.pending_actor_removals().contains(&self.entity_id) {
                return None;
            }
        }
        Some(viewer)
    }

    fn lock_current_viewer(&self, viewer: &Arc<TrackingViewer>) -> Option<impl Sized + '_> {
        let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
        (!self.retired.load(Relaxed)
            && !self.entity.get_entity().is_removed()
            && seen_by
                .get(&viewer.player.gameprofile.id)
                .is_some_and(|current| Arc::ptr_eq(current, viewer)))
        .then_some(seen_by)
    }

    pub fn send_to_tracking_players<P: ClientPacket + Sync>(&self, packet: &P, world: &World) {
        let seen_by = self
            .seen_by
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen_by.is_empty() {
            return;
        }
        world.broadcast_tracked(packet, seen_by.values().map(|viewer| &viewer.player));
    }

    /// Sends encoded packets to the players who have this entity.
    pub(crate) fn send_encoded(&self, java: &[Bytes], bedrock: &[Bytes]) {
        let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
        for viewer in seen_by.values() {
            match viewer.player.client.as_ref() {
                ClientPlatform::Java(client) => {
                    (java.iter().cloned()).for_each(|data| client.try_enqueue_packet(data));
                }
                ClientPlatform::Bedrock(client) => {
                    (bedrock.iter().cloned()).for_each(|data| client.try_enqueue_packet(data));
                }
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }
    }

    /// The Java clients that have this entity.
    pub(crate) fn for_each_java_viewer(&self, mut call: impl FnMut(&JavaClient)) {
        let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
        let clients = seen_by.values().map(|viewer| viewer.player.client.java());
        clients.flatten().for_each(&mut call);
    }

    /// Sends entity data to the viewers. Those with texts of their own keep them.
    pub(crate) fn send_metadata(&self, packet: &CSetEntityMetadata, world: &World) {
        if self.displays.is_some() {
            return self.send_metadata_of_base(packet);
        }
        let uuid = &self.entity.get_entity().entity_uuid;
        let own: Vec<_> = {
            let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
            seen_by
                .values()
                .filter_map(|viewer| {
                    let own = viewer.player.own_entity_metadata(uuid)?;
                    Some((viewer.player.clone(), own))
                })
                .collect()
        };
        if own.is_empty() {
            self.send_to_tracking_players(packet, world);
            return;
        }
        self.send_to_tracking_players_filtered(packet, world, |player| {
            !own.iter()
                .any(|(other, _)| std::ptr::eq(Arc::as_ptr(other), player))
        });
        for (player, texts) in own {
            let entries = packet.metadata.strip_suffix(&[METADATA_END]);
            let mut entries = entries.unwrap_or_default().to_vec();
            entries.extend(texts);
            entries.push(METADATA_END);
            let packet = CSetEntityMetadata::new(packet.entity_id, entries.into());
            player.try_send_client_packet(&packet);
        }
    }

    /// [`Self::send_metadata`] for a mob with displays, which is invisible to those who see them.
    fn send_metadata_of_base(&self, packet: &CSetEntityMetadata) {
        let hidden = hidden(self.entity.get_entity(), &packet.metadata);
        let plain = JavaClient::encode_packet(packet).ok();
        let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
        for viewer in seen_by.values() {
            let Some(client) = viewer.player.client.java() else {
                continue;
            };
            if self.shows_displays_to(&viewer.player) {
                if let Some(data) = &hidden {
                    client.try_enqueue_packet(data.clone());
                }
                continue;
            }
            let own = self.own_texts(&viewer.player, Vec::new());
            (plain.iter().cloned().chain(own)).for_each(|data| client.try_enqueue_packet(data));
        }
    }

    /// Sends actor data to the Bedrock viewers, with the name that each of them sees.
    pub(crate) fn send_actor_data(&self, actor_data: &SyncedActorDataList, world: &World) {
        if !self.has_bedrock_watchers() {
            return;
        }
        let actor_data = SyncedActorDataList(actor_data.0.clone());
        let mut packet = Self::actor_data_packet(self.entity_id, actor_data);
        let set_name = |packet: &mut CSetActorData, own: &EntityTexts| {
            let name = self.entity.bedrock_name(own).unwrap_or_default();
            (packet.actor_data).set(entity_data_key::NAME, MetadataValue::String(name));
        };
        let has_name = packet.actor_data.0.contains_key(&entity_data_key::NAME);
        let own: Vec<_> = if has_name {
            set_name(&mut packet, &EntityTexts::default());
            let uuid = &self.entity.get_entity().entity_uuid;
            let viewers = self.bedrock_viewers().into_iter();
            viewers
                .filter_map(|viewer| Some((viewer.player.own_entity_texts(uuid)?, viewer)))
                .collect()
        } else {
            Vec::new()
        };
        if own.is_empty() {
            self.send_to_tracking_players_bedrock(&packet, world);
            return;
        }
        {
            let seen_by = self.seen_by.read().unwrap_or_else(PoisonError::into_inner);
            let others = seen_by
                .values()
                .filter(|viewer| !own.iter().any(|(_, other)| Arc::ptr_eq(viewer, other)))
                .filter_map(|viewer| viewer.player.client.bedrock());
            World::broadcast_bedrock_grouped(&packet, others);
        };
        for (texts, viewer) in own {
            set_name(&mut packet, &texts);
            if let Some(client) = viewer.player.client.bedrock() {
                client.try_enqueue_client_packet(&packet);
            }
        }
    }

    pub(crate) fn actor_data_packet(id: i32, actor_data: SyncedActorDataList) -> CSetActorData {
        CSetActorData {
            target_runtime_id: VarULong(id as u64),
            actor_data,
            synced_properties: PropertySyncData {
                int_entries_list: std::collections::HashMap::new(),
                float_entries_list: std::collections::HashMap::new(),
            },
            tick: VarULong(0),
        }
    }

    /// Sends a viewer entity data and then the texts that only this player sees.
    pub(crate) fn send_own_texts(&self, player: &Player, entries: Vec<u8>) {
        if !self.is_paired_with(player) {
            return;
        }
        let Some(data) = self.own_texts(player, entries) else {
            return;
        };
        match player.client.as_ref() {
            ClientPlatform::Java(client) => client.try_enqueue_packet(data),
            ClientPlatform::Bedrock(client) => {
                client.try_enqueue_packet(data);
                if let Some(text) = self.entity.cast_any().downcast_ref::<TextDisplayEntity>() {
                    text.send_bedrock_shape(client);
                }
            }
            ClientPlatform::SimulatedPlayer(_) => {}
        }
    }

    /// The packet with `entries` and the texts that only `player` sees, or `None` without any.
    fn own_texts(&self, player: &Player, mut entries: Vec<u8>) -> Option<Bytes> {
        let uuid = &self.entity.get_entity().entity_uuid;
        let own = player.own_entity_texts(uuid);
        if own.is_none() && entries.is_empty() {
            return None;
        }
        match player.client.as_ref() {
            ClientPlatform::Java(client) => {
                let mut id = self.entity_id;
                if self.shows_displays_to(player) {
                    // Nobody sees the name of the mob itself.
                    let common = self.entity.get_entity().custom_name.load();
                    let own = own.and_then(|own| own.name);
                    write_name(&mut entries, own.as_ref().or(common.as_ref().as_ref()));
                    id += 1;
                } else {
                    entries.extend(player.own_entity_metadata(uuid).unwrap_or_default());
                }
                entries.push(METADATA_END);
                let packet = CSetEntityMetadata::new(id.into(), entries.into());
                client.serialize_packet(&packet).ok()
            }
            ClientPlatform::Bedrock(client) => {
                let name = self.entity.bedrock_name(&own.unwrap_or_default());
                let mut actor_data = SyncedActorDataList::new();
                let name = MetadataValue::String(name.unwrap_or_default());
                actor_data.set(entity_data_key::NAME, name);
                let packet = Self::actor_data_packet(self.entity_id, actor_data);
                client.serialize_packet(&packet).ok()
            }
            ClientPlatform::SimulatedPlayer(_) => None,
        }
    }

    pub fn send_to_tracking_players_bedrock<P: BClientPacket + Sync>(
        &self,
        packet: &P,
        _world: &World,
    ) {
        if self.entity.get_entity().entity_type == &EntityType::WARDEN {
            self.send_bedrock_if(packet, |_| true);
            return;
        }
        if !self.has_bedrock_watchers() {
            return;
        }
        let seen_by = self
            .seen_by
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let recipients = seen_by
            .values()
            .filter_map(|viewer| viewer.player.client.bedrock());
        World::broadcast_bedrock_grouped(packet, recipients);
    }

    /// Like [`Self::send_to_tracking_players_bedrock`] for items, which not all clients know.
    pub fn send_items_to_tracking_players_bedrock<P: BClientPacket + Sync>(
        &self,
        packet: impl Fn(KnownItems) -> P,
    ) {
        let waits_for_spawn = self.entity.get_entity().entity_type == &EntityType::WARDEN;
        for viewer in self.bedrock_viewers() {
            if waits_for_spawn && !viewer.bedrock_spawn_queued.load(Ordering::Acquire) {
                continue;
            }
            if let Some(client) = viewer.player.client.bedrock() {
                self.send_bedrock_viewer(&viewer, &packet(client.known_items()), || Some(()));
            }
        }
    }

    pub fn for_each_bedrock_client(&self, mut action: impl FnMut(&BedrockClient)) {
        for viewer in self.bedrock_viewers() {
            if let Some(client) = viewer.player.client.bedrock() {
                action(client);
            }
        }
    }

    fn bedrock_viewers(&self) -> Vec<Arc<TrackingViewer>> {
        if !self.has_bedrock_watchers() {
            return Vec::new();
        }
        self.seen_by
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .filter(|v| v.player.client.bedrock().is_some())
            .cloned()
            .collect()
    }

    /// Observers run synchronously and may remove an actor or replace its pairing.
    /// Snapshot recipients, then validate the exact pairing through enqueue.
    fn send_bedrock_viewer<P: BClientPacket + Sync, G>(
        &self,
        viewer: &Arc<TrackingViewer>,
        packet: &P,
        lock_update: impl FnOnce() -> Option<G>,
    ) -> bool {
        let Some(client) = viewer.player.client.bedrock() else {
            return false;
        };
        if self.lock_current_viewer(viewer).is_none() {
            return false;
        }
        client.serialize_packet(packet).is_ok_and(|bytes| {
            let lock_current = || Some((lock_update()?, self.lock_current_viewer(viewer)?));
            // A translator can deliberately omit an unsupported update. Unlike
            // actor pairing, this needs no replacement to finish the send.
            if !client.is_current_protocol() {
                return client.try_enqueue_packet_data_filtering(
                    bytes,
                    |_| lock_current(),
                    |_| None,
                );
            }
            let original = bytes.clone();
            let replaces = |extra: &Bytes| {
                if *extra == original {
                    return true;
                }
                let mut payload = extra.as_ref();
                matches!(
                    P::PACKET_ID,
                    CSetActorData::PACKET_ID | CVibrationSignal::PACKET_ID
                ) && VarUInt::read(&mut payload).is_ok_and(|id| id.0 as i32 == P::PACKET_ID)
                    && self.is_bedrock_pairing_actor(extra)
            };
            client.try_enqueue_with_replacement(bytes, lock_current, replaces, |extra| {
                (extra != original && !self.is_bedrock_pairing_actor(&extra)).then_some(extra)
            })
        })
    }

    pub fn send_warden_vibration(
        &self,
        signal: &CVibrationSignal,
        nearby: impl Fn(&Player) -> bool,
    ) -> bool {
        self.send_bedrock_if(signal, |viewer| nearby(&viewer.player))
    }

    fn send_bedrock_if<P: BClientPacket + Sync>(
        &self,
        packet: &P,
        include: impl Fn(&TrackingViewer) -> bool,
    ) -> bool {
        let mut any = false;
        for viewer in self.bedrock_viewers() {
            if viewer.bedrock_spawn_queued.load(Ordering::Acquire) && include(&viewer) {
                any |= self.send_bedrock_viewer(&viewer, packet, || Some(()));
            }
        }
        any
    }

    pub fn send_to_tracking_players_editioned<J: ClientPacket + Sync, B: BClientPacket + Sync>(
        &self,
        je_packet: &J,
        be_packet: &B,
        world: &World,
    ) {
        if self.entity.get_entity().entity_type == &EntityType::WARDEN {
            self.send_to_tracking_players(je_packet, world);
            self.send_bedrock_if(be_packet, |_| true);
            return;
        }
        let seen_by = self
            .seen_by
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen_by.is_empty() {
            return;
        }
        world.broadcast_tracked(je_packet, seen_by.values().map(|viewer| &viewer.player));
        if self.has_bedrock_watchers() {
            World::broadcast_bedrock_grouped(
                be_packet,
                seen_by
                    .values()
                    .filter_map(|viewer| viewer.player.client.bedrock()),
            );
        }
    }

    pub fn send_to_tracking_players_and_self<P: ClientPacket + Sync>(
        &self,
        packet: &P,
        world: &World,
    ) {
        self.send_to_tracking_players(packet, world);
        if let Some(player) = self.entity.get_player() {
            player.try_send_client_packet(packet);
        }
    }

    pub fn send_to_tracking_players_and_self_editioned<
        J: ClientPacket + Sync,
        B: BClientPacket + Sync,
    >(
        &self,
        je_packet: &J,
        be_packet: &B,
        world: &World,
    ) {
        self.send_to_tracking_players_editioned(je_packet, be_packet, world);
        if let Some(player) = self.entity.get_player() {
            player.try_enqueue_packet_editioned(je_packet, be_packet);
        }
    }

    pub fn send_to_tracking_players_filtered<P: ClientPacket + Sync, F: Fn(&Player) -> bool>(
        &self,
        packet: &P,
        world: &World,
        filter: F,
    ) {
        let seen_by = self
            .seen_by
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen_by.is_empty() {
            return;
        }
        world.broadcast_tracked(
            packet,
            seen_by
                .values()
                .map(|viewer| &viewer.player)
                .filter(|p| filter(p)),
        );
    }

    pub fn send_to_tracking_players_filtered_editioned<
        J: ClientPacket + Sync,
        B: BClientPacket + Sync,
        F: Fn(&Player) -> bool,
    >(
        &self,
        je_packet: &J,
        be_packet: &B,
        world: &World,
        filter: F,
    ) {
        let seen_by = self
            .seen_by
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen_by.is_empty() {
            return;
        }
        let recipients = seen_by
            .values()
            .map(|viewer| &viewer.player)
            .filter(|p| filter(p));
        if !self.has_bedrock_watchers() {
            world.broadcast_tracked(je_packet, recipients);
            return;
        }
        let mut java_recipients = Vec::new();
        let mut bedrock_recipients = Vec::new();
        for p in recipients {
            match p.client.as_ref() {
                ClientPlatform::Java(java_client) => java_recipients.push(java_client),
                ClientPlatform::Bedrock(be_client) => bedrock_recipients.push(be_client),
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }
        World::broadcast_java_clients(je_packet, java_recipients.into_iter());
        World::broadcast_bedrock_grouped(be_packet, bedrock_recipients.into_iter());
    }
}

pub struct EntityTracker {
    entity_map: DashMap<i32, Arc<TrackedEntity>>,
    /// Counts the changes of `entity_map`.
    version: AtomicU64,
    /// What `entity_map` had at a version, so that a tick without changes doesn't walk it.
    listed: Mutex<(u64, Arc<[Arc<TrackedEntity>]>)>,
    /// The entities of [`World::show_riding`] by the ID of the one that they are on.
    shown_riders: DashMap<i32, Vec<Arc<dyn EntityBase>>>,
}

impl Default for EntityTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl EntityTracker {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entity_map: DashMap::new(),
            version: AtomicU64::new(0),
            listed: Mutex::default(),
            shown_riders: DashMap::new(),
        }
    }

    pub(crate) fn shown_rider_ids(&self, vehicle: i32) -> Vec<VarInt> {
        self.shown_riders
            .get(&vehicle)
            .map_or_else(Vec::new, |riders| {
                riders
                    .iter()
                    .map(|rider| VarInt(rider.get_entity().entity_id))
                    .collect()
            })
    }

    /// Lets a tracked entity ride another one of this world on the screens. It can only do so once.
    pub(crate) fn add_shown_rider(
        &self,
        rider: &Arc<dyn EntityBase>,
        vehicle: &Arc<dyn EntityBase>,
    ) -> bool {
        let is_new = self
            .get_tracked_entity(rider.get_entity().entity_id)
            .is_some_and(|tracked| (tracked.shown_vehicle.set(Arc::downgrade(vehicle))).is_ok());
        if is_new {
            let vehicle = vehicle.get_entity().entity_id;
            self.shown_riders
                .entry(vehicle)
                .or_default()
                .push(rider.clone());
        }
        is_new
    }

    /// What an entity of [`World::show_riding`] is on.
    pub(crate) fn get_shown_vehicle(&self, rider: i32) -> Option<Arc<dyn EntityBase>> {
        self.get_tracked_entity(rider)?.shown_vehicle()
    }

    fn remove_shown_rider(&self, rider: &TrackedEntity) {
        let Some(vehicle) = rider.shown_vehicle() else {
            return;
        };
        let vehicle = vehicle.get_entity().entity_id;
        if let Some(mut riders) = self.shown_riders.get_mut(&vehicle) {
            riders.retain(|known| known.get_entity().entity_id != rider.entity_id);
        }
        self.shown_riders
            .remove_if(&vehicle, |_, riders| riders.is_empty());
    }

    /// Moves the entities of [`World::show_riding`] to those that they are on, also to another
    /// world, and removes them once those are gone.
    pub(crate) fn move_shown_riders(&self, world: &World) {
        if self.shown_riders.is_empty() {
            return;
        }
        let riders: Vec<_> = (self.shown_riders.iter())
            .flat_map(|riders| riders.value().clone())
            .collect();
        for rider in riders {
            let entity = rider.get_entity();
            let vehicle = (self.get_shown_vehicle(entity.entity_id))
                .filter(|vehicle| !vehicle.get_entity().is_removed());
            let Some(vehicle) = vehicle else {
                entity.remove();
                continue;
            };
            let base = vehicle.get_entity();
            let position = base.pos.load() + shown_seat_on(vehicle.as_ref(), rider.as_ref());
            let destination = base.world.load_full();
            if !std::ptr::eq(destination.as_ref(), world) {
                let moved = world.move_shown_entity(entity, &destination, || {
                    entity.set_pos(position);
                });
                if let Some(rider) = moved {
                    destination.show_riding(&rider, &vehicle);
                }
            } else if entity.pos.load() != position {
                entity.set_pos(position);
            }
        }
    }

    #[must_use]
    pub fn get_tracked_entity(&self, entity_id: i32) -> Option<Arc<TrackedEntity>> {
        self.entity_map.get(&entity_id).map(|r| r.value().clone())
    }

    #[must_use]
    pub fn has_entity_with_id(&self, entity_id: i32) -> bool {
        self.entity_map.contains_key(&entity_id)
    }

    fn tracking_snapshot(
        &self,
        filter: impl Fn(&TrackedEntity) -> bool,
    ) -> Vec<Arc<TrackedEntity>> {
        // Pairing can fire packet observers that add or remove a tracked entity.
        self.entity_map
            .iter()
            .filter(|entry| filter(entry.value()))
            .map(|entry| entry.value().clone())
            .collect()
    }

    fn all_tracked(&self) -> Arc<[Arc<TrackedEntity>]> {
        let mut listed = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        let version = self.version.load(Acquire);
        if listed.0 != version {
            *listed = (version, self.tracking_snapshot(|_| true).into());
        }
        listed.1.clone()
    }

    fn untrack(&self, entity_id: i32) -> Option<Arc<TrackedEntity>> {
        let (_, tracked) = self.entity_map.remove(&entity_id)?;
        self.version.fetch_add(1, Release);
        self.remove_shown_rider(&tracked);
        Some(tracked)
    }

    #[must_use]
    pub fn is_tracked_by_any_player(&self, entity_id: i32) -> bool {
        self.entity_map
            .get(&entity_id)
            .is_some_and(|t| t.has_viewers())
    }

    pub fn for_each_entity_tracked_by<F: FnMut(&Arc<dyn EntityBase>)>(
        &self,
        player: &Player,
        mut f: F,
    ) {
        for entry in &self.entity_map {
            if entry.value().is_seen_by(&player.gameprofile.id) {
                f(&entry.value().entity);
            }
        }
    }

    pub fn add_entity(&self, entity: &Arc<dyn EntityBase>, world: &World) {
        let entity_type = entity.get_entity().entity_type;
        let range = entity_type.client_tracking_range;
        if range == 0 {
            return;
        }
        let update_interval = entity_type.update_interval;
        let track_deltas = entity_type.track_deltas;
        let entity_id = entity.get_entity().entity_id;

        let tracked = Arc::new(TrackedEntity::new(
            entity.clone(),
            range,
            update_interval,
            track_deltas,
        ));
        self.entity_map.insert(entity_id, tracked.clone());
        self.version.fetch_add(1, Release);

        let players = world.players.load();
        tracked.update_players(players.as_ref(), world);
    }

    /// Must only be called after the player's own `CLogin` packet has been sent.
    pub fn pair_new_player_with_tracked_entities(&self, player_arc: &Arc<Player>, world: &World) {
        let entity_id = player_arc.get_entity().entity_id;
        for tracked in self.tracking_snapshot(|tracked| tracked.entity_id != entity_id) {
            tracked.update_player(player_arc, world);
        }
    }

    /// Vanilla `PlayerList.respawn` -> viewers drop the dead entity, then spawn it fresh.
    pub fn respawn_entity(&self, entity: &Arc<dyn EntityBase>, world: &World) {
        if let Some(tracked) = self.untrack(entity.get_entity().entity_id) {
            tracked.broadcast_removed(world);
        }
        self.add_entity(entity, world);
    }

    /// Vanilla `PlayerList.respawn` recreates the player -> forget and re-pair it as a viewer.
    pub fn repair_respawned_player(&self, player: &Arc<Player>, world: &World) {
        let entity_id = player.get_entity().entity_id;
        for tracked in self.tracking_snapshot(|tracked| tracked.entity_id != entity_id) {
            tracked.forget_player(player);
            tracked.update_player(player, world);
        }
    }

    /// Pairs entities in chunks whose packet was just queued for `player`.
    pub fn update_player_chunks(
        &self,
        player: &Arc<Player>,
        world: &World,
        chunks: &[Vector2<i32>],
    ) {
        if chunks.is_empty() {
            return;
        }
        let chunks: FxHashSet<_> = chunks.iter().copied().collect();
        let entity_id = player.get_entity().entity_id;
        let all = self.all_tracked();
        let there: Vec<_> = all
            .iter()
            .filter(|tracked| {
                tracked.entity_id != entity_id
                    && chunks.contains(&tracked.entity.get_entity().chunk_pos.load())
            })
            .collect();
        for tracked in there {
            tracked.update_player(player, world);
        }
    }

    pub fn remove_entity(&self, entity: &dyn EntityBase, world: &World) {
        let entity_id = entity.get_entity().entity_id;
        if let Some(player) = entity.get_player() {
            for tracked in
                self.tracking_snapshot(|tracked| tracked.is_seen_by(&player.gameprofile.id))
            {
                tracked.remove_player(player);
            }
        }

        if let Some(tracked) = self.untrack(entity_id) {
            tracked.broadcast_removed(world);
        }
    }

    /// Pairs `entity` with `player` or removes it there after its visibility changed.
    pub fn update_viewer(&self, player: &Arc<Player>, entity: &dyn EntityBase, world: &World) {
        if let Some(tracked) = self.get_tracked_entity(entity.get_entity().entity_id) {
            tracked.update_player(player, world);
        }
    }

    pub fn update_player_position(&self, player: &Arc<Player>, _world: &World) {
        let player_id = player.get_entity().entity_id;
        if let Some(tracked) = self.entity_map.get(&player_id) {
            tracked.pos_dirty.store(true, Relaxed);
        }
    }

    pub fn update_entity_position(&self, entity: &dyn EntityBase, world: &World) {
        if let Some(tracked) = self.get_tracked_entity(entity.get_entity().entity_id) {
            let new_pos = chunk_section_from_pos(&entity.get_entity().block_pos.load());
            tracked.last_section_pos.store(new_pos);
            let players = world.players.load();
            tracked.update_players(players.as_ref(), world);
        }
    }

    pub fn update_all(&self, world: &World) {
        let players = world.players.load();
        let snapshots = players
            .iter()
            .map(|player| {
                let entity = player.get_entity();
                PlayerViewSnapshot {
                    player,
                    entity_id: entity.entity_id,
                    pos: entity.pos.load(),
                    watched: player.watched_section.load(),
                    view_distance: get_view_distance(player).get() as i32,
                }
            })
            .collect();
        let all_views = PlayerViews::new(snapshots);

        let tracked_entities = self.all_tracked();

        let tag = Tag::current();
        let mut entity_moved = vec![false; tracked_entities.len()];
        let moved_player_ids: FxHashSet<i32> = tracked_entities
            .par_iter()
            .zip(entity_moved.par_iter_mut())
            .filter_map(|(tracked, moved_slot)| {
                let _scope = tag.enter();
                let new_pos = chunk_section_from_pos(&tracked.entity.get_entity().block_pos.load());
                let old_pos = tracked.last_section_pos.load();
                let section_changed = old_pos != new_pos;
                let sub_section_moved = tracked.pos_dirty.swap(false, Relaxed);
                if !section_changed && !sub_section_moved {
                    None
                } else {
                    *moved_slot = true;
                    let chunk_changed = old_pos.x != new_pos.x || old_pos.z != new_pos.z;
                    tracked.update_players_from_views(&all_views, chunk_changed);
                    if section_changed {
                        tracked.last_section_pos.store(new_pos);
                    }
                    tracked.entity.get_player().map(|_| tracked.entity_id)
                }
            })
            .collect();

        if !moved_player_ids.is_empty() {
            let moved_views = PlayerViews::new(
                (all_views.snapshots.iter().copied())
                    .filter(|view| moved_player_ids.contains(&view.entity_id))
                    .collect(),
            );
            tracked_entities
                .par_iter()
                .zip(entity_moved.par_iter())
                .for_each(|(tracked, &moved)| {
                    let _scope = tag.enter();
                    if !moved {
                        tracked.update_players_from_views(&moved_views, false);
                    }
                });
        }

        let collects = players.len() <= MAX_BATCHED_PLAYERS;
        tracked_entities
            .par_chunks(SENT_TOGETHER)
            .for_each(|together| {
                let _scope = tag.enter();
                let _batch = collects.then(TrackedBatch::start);
                for tracked in together {
                    if tracked.entity.get_player().is_none() {
                        tracked.send_changes(world);
                    } else if tracked.entity.get_entity().synched_data.is_dirty() {
                        tracked.entity.get_entity().send_dirty_entity_data();
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        HANG_TIMEOUT, java_sound_recipient, read_java_packets_through_marker, server,
        world_in_dimension,
    };
    use crate::{
        entity::{
            attributes::{Modifier, ModifierOperation},
            decoration::mannequin::walking::{Destination, WalkOrder},
            player::entity_texts::EntityText,
            r#type::{change_entity_data, load_entity},
        },
        plugin::{BoxFuture, EventPriority, EventRwHandler, server::packet::PacketSentEvent},
        server::Server,
    };
    use puffkin_data::{
        attributes::Attributes, data_component_impl::EquipmentSlot, dimension::Dimension,
        item::Item, item_stack::ItemStack,
    };
    use puffkin_nbt::compound::NbtCompound;
    use puffkin_protocol::ServerPacket;
    use puffkin_protocol::java::{
        client::play::{CBundleDelimiter, CEntityStatus, CKeepAlive, CSpawnEntity},
        packet_decoder::TCPNetworkDecoder,
    };
    use puffkin_protocol::ser::NetworkWriteExt;
    use puffkin_util::random::{RandomImpl, legacy_rand::LegacyRand};
    use puffkin_util::{math::boundingbox::BoundingBox, text::TextComponent};
    use std::num::NonZero;
    use tokio::io::BufReader;

    #[test]
    fn entities_find_every_view_that_reaches_them() {
        let mut random = LegacyRand::from_seed(7);
        let mut next = |bound: i32| random.next_bounded_i32(bound);
        let views: Vec<_> = (0..200)
            .map(|_| {
                let center = Vector2::new(next(300) - 150, next(300) - 150);
                let distance = NonZero::new(1 + next(32) as u8).unwrap();
                Cylindrical::new(center, distance)
            })
            .collect();
        let cells = ViewCells::new(views.iter().copied());
        for x in -200..200 {
            for z in -200..200 {
                let reaching = (0..views.len()).filter(|&i| views[i].is_within_distance(x, z));
                let near = cells.near(Vector2::new(x, z));
                assert!(near.is_sorted());
                assert!(
                    reaching
                        .clone()
                        .all(|index| near.binary_search(&index).is_ok())
                );
            }
        }
    }

    // The writer emits event extras before processing a replacement pairing.
    // The handler may enqueue that pairing behind the first marker.
    async fn drain_pairing(viewer: &Player) -> Result<(), Box<dyn std::error::Error>> {
        let client = viewer.client.java().ok_or("Expected a Java client")?;
        for _ in 0..2 {
            let marker = client.serialize_packet(&CKeepAlive::new(71))?;
            assert!(tokio::time::timeout(HANG_TIMEOUT, client.wait_for_packet(marker)).await?);
        }
        Ok(())
    }

    /// The packets with this ID that belong to `entity_id`, without the entity ID.
    async fn packets_of(
        viewer: &Player,
        decoder: &mut TCPNetworkDecoder<BufReader<tokio::io::DuplexStream>>,
        packet_id: i32,
        entity_id: i32,
    ) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
        packets_during(async {}, viewer, decoder, packet_id, entity_id).await
    }

    /// Reads while `action` runs. One that sends a chunk waits until the client has all of it, and
    /// it can be larger than the buffer of the connection.
    async fn packets_during(
        action: impl Future<Output = ()>,
        viewer: &Player,
        decoder: &mut TCPNetworkDecoder<BufReader<tokio::io::DuplexStream>>,
        packet_id: i32,
        entity_id: i32,
    ) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
        let client = viewer.client.java().ok_or("Expected a Java client")?;
        let send = async {
            action.await;
            assert!(client.try_send_packet(&CKeepAlive::new(73)));
            Ok(())
        };
        let receive = read_java_packets_through_marker(decoder, CURRENT_MC_VERSION, 73);
        let ((), packets) = tokio::try_join!(send, receive)?;
        let mut found = Vec::new();
        for packet in packets.iter().filter(|packet| packet.id == packet_id) {
            let mut payload = packet.payload.as_ref();
            if payload.get_var_int()?.0 == entity_id {
                found.push(payload.to_vec());
            }
        }
        Ok(found)
    }

    fn contains(data: &[u8], text: &str) -> bool {
        (data.windows(text.len())).any(|window| window == text.as_bytes())
    }

    #[tokio::test]
    async fn a_player_keeps_their_own_texts_of_an_entity() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (viewer, peer) = java_sound_recipient(&server, &world, "Viewer")?;
        let (other, other_peer) = java_sound_recipient(&server, &world, "Other")?;
        let mut peer = TCPNetworkDecoder::new(BufReader::new(peer));
        let mut other_peer = TCPNetworkDecoder::new(BufReader::new(other_peer));
        let metadata = CSetEntityMetadata::to_id(CURRENT_MC_VERSION);

        let position = Vector3::new(0.0, 64.0, 0.0);
        let base = Entity::new(world.clone(), position, &EntityType::MANNEQUIN);
        let entity: Arc<dyn EntityBase> = MannequinEntity::new(base);
        let base = entity.get_entity();
        let id = base.entity_id;
        base.set_custom_name(TextComponent::text("Guide"));
        world.show_entity(&entity);
        let tracked = (world.entity_tracker.get_tracked_entity(id)).ok_or("Not tracked")?;

        // From the first moment
        let own = |text: &'static str| Some(TextComponent::text(text));
        assert!(viewer.set_entity_text(entity.as_ref(), EntityText::Name, own("Fremdenfuehrer")));
        assert!(!viewer.set_entity_text(entity.as_ref(), EntityText::Display, own("No text")));
        tracked.add_pairing(&viewer);
        tracked.add_pairing(&other);
        let sent = packets_of(&viewer, &mut peer, metadata, id).await?;
        assert!(contains(
            sent.last().ok_or("Nothing sent")?,
            "Fremdenfuehrer"
        ));
        let sent = packets_of(&other, &mut other_peer, metadata, id).await?;
        assert!(contains(sent.last().ok_or("Nothing sent")?, "Guide"));

        // Also when everyone else sees another one
        base.set_custom_name(TextComponent::text("Shop"));
        tracked.send_changes(&world);
        let sent = packets_of(&viewer, &mut peer, metadata, id).await?;
        let last = sent.last().ok_or("Nothing sent")?;
        assert!(last.ends_with(&[b"Fremdenfuehrer".as_slice(), &[METADATA_END]].concat()));
        let sent = packets_of(&other, &mut other_peer, metadata, id).await?;
        assert!(contains(&sent.concat(), "Shop") && !contains(&sent.concat(), "Fremden"));

        // Until it is taken back
        assert!(viewer.set_entity_text(entity.as_ref(), EntityText::Name, None));
        let sent = packets_of(&viewer, &mut peer, metadata, id).await?;
        assert_eq!(sent.len(), 1);
        assert!(contains(&sent[0], "Shop"));
        assert!(viewer.own_entity_texts(&base.entity_uuid).is_none());

        // An entity that is gone leaves nothing behind
        viewer.set_entity_text(entity.as_ref(), EntityText::Description, own("Below"));
        viewer.hide_entity(entity.as_ref(), true);
        assert!(!tracked.is_seen_by(&viewer.gameprofile.id));
        base.remove();
        assert!(viewer.own_entity_texts(&base.entity_uuid).is_none());
        assert!(viewer.can_see(&base.entity_uuid));
        assert!(world.get_shown_entity(id).is_none());
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn players_who_come_later_learn_the_changed_attributes()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (viewer, peer) = java_sound_recipient(&server, &world, "Viewer")?;
        let mut peer = TCPNetworkDecoder::new(BufReader::new(peer));

        let base = Entity::new(world.clone(), Vector3::default(), &EntityType::MANNEQUIN);
        let id = base.entity_id;
        let entity: Arc<dyn EntityBase> = MannequinEntity::new(base);
        world.show_entity(&entity);
        let tracked = (world.entity_tracker.get_tracked_entity(id)).ok_or("Not tracked")?;
        let living = entity.get_living_entity().ok_or("Not a living entity")?;
        let packet_id = CUpdateAttributes::to_id(CURRENT_MC_VERSION);

        tracked.add_pairing(&viewer);
        let sent = packets_of(&viewer, &mut peer, packet_id, id).await?;
        assert!(sent.is_empty(), "The client knows these from the type");

        living.set_attribute_base(&Attributes::SCALE, 2.5);
        living.set_attribute_base(&Attributes::FOLLOW_RANGE, 7.0);
        (living
            .attributes
            .write()
            .unwrap_or_else(PoisonError::into_inner))
        .get_mut(&Attributes::MOVEMENT_SPEED.id)
        .ok_or("No speed")?
        .add_or_replace_modifier(Modifier {
            id: "test:slow".into(),
            amount: -0.5,
            operation: ModifierOperation::MultiplyBase,
        });
        tracked.remove_player(&viewer);
        tracked.add_pairing(&viewer);
        let sent = packets_of(&viewer, &mut peer, packet_id, id).await?;
        let [sent] = sent.as_slice() else {
            return Err("Expected one packet".into());
        };
        let mut packet = Vec::new();
        packet.write_var_int(&VarInt(id))?;
        packet.extend(sent);
        let mut sent = CUpdateAttributes::read(&mut packet.as_slice(), &CURRENT_MC_VERSION)?;
        sent.properties.sort_by_key(|property| property.id.0);
        let known: Vec<_> = (sent.properties.iter())
            .map(|property| (property.id.0, property.value, property.modifiers.len()))
            .collect();
        let speed = living.get_attribute_base(&Attributes::MOVEMENT_SPEED);
        let mut expected = [
            (i32::from(Attributes::SCALE.id), 2.5, 0),
            (i32::from(Attributes::MOVEMENT_SPEED.id), speed, 1),
        ];
        expected.sort_by_key(|(id, ..)| *id);
        assert_eq!(known, expected);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn an_entity_looks_at_each_player_nearby() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (near, near_peer) = java_sound_recipient(&server, &world, "Near")?;
        let (far, far_peer) = java_sound_recipient(&server, &world, "Far")?;
        let mut near_peer = TCPNetworkDecoder::new(BufReader::new(near_peer));
        let mut far_peer = TCPNetworkDecoder::new(BufReader::new(far_peer));
        let head = CHeadRot::to_id(CURRENT_MC_VERSION);

        let position = Vector3::new(0.0, 64.0, 0.0);
        let base = Entity::new(world.clone(), position, &EntityType::MANNEQUIN);
        let mannequin = MannequinEntity::new(base);
        let entity: Arc<dyn EntityBase> = mannequin.clone();
        let base = entity.get_entity();
        base.look_range.store(8.0);
        base.set_rotation(0.0, 0.0);
        base.head_yaw.store(0.0);
        world.show_entity(&entity);
        let tracked =
            (world.entity_tracker.get_tracked_entity(base.entity_id)).ok_or("Not tracked")?;
        near.get_entity().set_pos(Vector3::new(-5.0, 64.0, 2.0));
        far.get_entity().set_pos(Vector3::new(0.0, 64.0, 20.0));
        tracked.add_pairing(&near);
        tracked.add_pairing(&far);
        let mut turns = async |ticks: u32| {
            for _ in 0..ticks {
                tracked.send_changes(&world);
            }
            let near = packets_of(&near, &mut near_peer, head, base.entity_id).await?;
            let far = packets_of(&far, &mut far_peer, head, base.entity_id).await?;
            Ok::<_, Box<dyn std::error::Error>>((near.concat(), far.concat()))
        };
        // The first one is that of the pairing
        assert_eq!(turns(10).await?, (vec![0, 48], vec![0]));
        assert_eq!(turns(10).await?, (vec![], vec![]));

        // A turn for everyone does not turn it away from those that it looks at
        base.set_rotation(180.0, 0.0);
        base.head_yaw.store(180.0);
        assert_eq!(turns(1).await?, (vec![128, 48], vec![128]));

        // It looks ahead again when the player leaves
        near.get_entity().set_pos(Vector3::new(-9.0, 64.0, 0.0));
        assert_eq!(turns(2).await?, (vec![128], vec![]));
        assert_eq!(base.yaw.load(), 180.0);

        // Also when it walks
        near.get_entity().set_pos(Vector3::new(-5.0, 64.0, 2.0));
        assert_eq!(turns(10).await?, (vec![48], vec![]));
        let _end = mannequin.walk(WalkOrder {
            destination: Destination::Place(position),
            speed: 1.0,
            is_paused: false,
            area: None,
        });
        world.walkers.tick(&world);
        assert_eq!(turns(10).await?, (vec![128], vec![]));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn changed_data_of_a_shown_entity_reaches_its_viewers()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (viewer, peer) = java_sound_recipient(&server, &world, "Viewer")?;
        let mut peer = TCPNetworkDecoder::new(BufReader::new(peer));
        let position = Vector3::new(0.0, 64.0, 0.0);
        let mut data = NbtCompound::new();
        data.put_list("Rotation", vec![90.0f32.into(), 0.0f32.into()]);
        let entity = load_entity(&EntityType::MANNEQUIN, position, &data, &world);
        let id = entity.get_entity().entity_id;
        world.show_entity(&entity);
        let tracked = (world.entity_tracker.get_tracked_entity(id)).ok_or("Not tracked")?;
        tracked.add_pairing(&viewer);
        let equipment = CSetEquipment::to_id(CURRENT_MC_VERSION);
        packets_of(&viewer, &mut peer, equipment, id).await?;

        let sword = ItemStack::new(1, &Item::IRON_SWORD);
        let worn = sword.to_nbt().ok_or("No item")?;
        assert!(change_entity_data(entity.as_ref(), |data| {
            let mut equipment = NbtCompound::new();
            equipment.put_compound("mainhand", worn);
            data.put_compound("equipment", equipment);
        }));
        assert_eq!(
            packets_of(&viewer, &mut peer, equipment, id).await?.len(),
            1
        );
        assert_eq!(entity.get_entity().head_yaw.load(), 90.0);

        // The equipment stays, and only what changed is sent
        assert!(change_entity_data(entity.as_ref(), |data| {
            data.put_bool("Glowing", true);
        }));
        assert!(
            packets_of(&viewer, &mut peer, equipment, id)
                .await?
                .is_empty()
        );
        let living = entity.get_living_entity().ok_or("Not living")?;
        assert!(living.held_item_from_equipment().are_equal(&sword));

        assert!(change_entity_data(entity.as_ref(), |data| {
            data.child_tags.remove("equipment");
        }));
        let sent = packets_of(&viewer, &mut peer, equipment, id).await?;
        assert_eq!(sent.len(), 1, "the hand is empty");
        assert!(!change_entity_data(viewer.as_ref(), |_| ()));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn a_shown_entity_rides_another_one_on_the_screens_only()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let nether_folder = tempfile::tempdir()?;
        let nether = world_in_dimension(&nether_folder, Dimension::THE_NETHER);
        let (viewer, peer) = java_sound_recipient(&server, &world, "Viewer")?;
        let mut peer = TCPNetworkDecoder::new(BufReader::new(peer));
        let passengers = CSetPassengers::to_id(CURRENT_MC_VERSION);
        let position = Vector3::new(0.0, 64.0, 0.0);
        let show = |entity_type: &'static EntityType| {
            let entity = load_entity(entity_type, position, &NbtCompound::new(), &world);
            world.show_entity(&entity);
            entity
        };
        let vehicle = show(&EntityType::MANNEQUIN);
        let base = vehicle.get_entity();
        let vehicle_id = base.entity_id;
        let tracked = |entity: &Arc<dyn EntityBase>| {
            let id = entity.get_entity().entity_id;
            (world.entity_tracker.get_tracked_entity(id)).ok_or("Not tracked")
        };
        let rider = show(&EntityType::TEXT_DISPLAY);
        let rider_id = rider.get_entity().entity_id;
        assert!(world.show_riding(&rider, &vehicle));
        assert!(!world.show_riding(&rider, &vehicle), "it rides already");
        assert!(!world.show_riding(&vehicle, &vehicle));
        assert!(!base.has_passengers() && !rider.is_passenger());

        // Whichever of the two a player sees last
        let mut expected = vec![1];
        expected.write_var_int(&VarInt(rider_id))?;
        tracked(&rider)?.add_pairing(&viewer);
        let sent = packets_of(&viewer, &mut peer, passengers, vehicle_id).await?;
        assert_eq!(sent.last(), Some(&expected));
        tracked(&vehicle)?.add_pairing(&viewer);
        let sent = packets_of(&viewer, &mut peer, passengers, vehicle_id).await?;
        assert_eq!(sent.last(), Some(&expected));
        assert_eq!(
            tracked(&rider)?.get_effective_range(),
            EntityType::MANNEQUIN.client_tracking_range
        );

        // Nobody sees it without the other one
        viewer.hide_entity(vehicle.as_ref(), true);
        assert!(!tracked(&rider)?.broadcast_to_player(&viewer));
        viewer.hide_entity(vehicle.as_ref(), false);
        assert!(tracked(&rider)?.broadcast_to_player(&viewer));

        // Java clients move it themselves, for the others and for clicks it has to be on the seat
        let head = Vector3::new(0.0, f64::from(base.height()), 0.0);
        let to = Vector3::new(3.0, 70.0, -2.0);
        base.set_pos(to);
        world.entity_tracker.move_shown_riders(&world);
        assert_eq!(rider.get_entity().pos.load(), to + head);

        // The client gets a new player entity, which has nothing on it
        let own = show(&EntityType::TEXT_DISPLAY);
        let viewer_entity: Arc<dyn EntityBase> = viewer.clone();
        assert!(world.show_riding(&own, &viewer_entity));
        packets_of(&viewer, &mut peer, passengers, viewer.entity_id()).await?;
        let respawn = world.respawn_player(&viewer, false);
        let own_id = viewer.entity_id();
        let sent = packets_during(respawn, &viewer, &mut peer, passengers, own_id).await?;
        assert_eq!(sent.len(), 1);

        base.teleport(position, None, None, &nether);
        world.entity_tracker.move_shown_riders(&world);
        assert!(world.get_shown_entity(rider_id).is_none());
        assert!(nether.get_shown_entity(rider_id).is_some());
        assert_eq!(rider.get_entity().pos.load(), position + head);
        assert_eq!(
            nether.entity_tracker.shown_rider_ids(vehicle_id),
            [VarInt(rider_id)]
        );

        base.remove();
        nether.entity_tracker.move_shown_riders(&nether);
        assert!(rider.get_entity().is_removed());
        assert!(nether.entity_tracker.shown_riders.is_empty());
        assert!(!own.get_entity().is_removed());
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn the_world_does_not_know_an_entity_that_is_only_shown()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let position = Vector3::new(0.0, 64.0, 0.0);
        let base = Entity::new(world.clone(), position, &EntityType::MANNEQUIN);
        let entity: Arc<dyn EntityBase> = MannequinEntity::new(base);
        let base = entity.get_entity();
        world.show_entity(&entity);

        assert!(world.get_entity_by_id(base.entity_id).is_none());
        assert!(world.get_entity_by_uuid(base.entity_uuid).is_none());
        let around = BoundingBox::new(
            position.add_raw(-5.0, -5.0, -5.0),
            position.add_raw(5.0, 5.0, 5.0),
        );
        assert!(world.get_entities_at_box(&around).is_empty());
        assert!(world.get_shown_entity(base.entity_id).is_some());

        base.remove();
        assert!(base.is_removed());
        assert!(world.get_shown_entity(base.entity_id).is_none());
        world.show_entity(&entity);
        assert!(
            world.get_shown_entity(base.entity_id).is_none(),
            "it stays removed"
        );
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn hidden_players_are_despawned_and_stay_unpaired_until_shown()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (target, _target_peer) = java_sound_recipient(&server, &world, "Hidden")?;
        let (viewer, _viewer_peer) = java_sound_recipient(&server, &world, "Viewer")?;
        let entity: Arc<dyn EntityBase> = target.clone();
        world.entity_tracker.add_entity(&entity, &world);
        let tracked = world
            .entity_tracker
            .get_tracked_entity(target.entity_id())
            .ok_or("Target is not tracked")?;
        let seen = || tracked.is_seen_by(&viewer.gameprofile.id);

        tracked.add_pairing(&viewer);
        assert!(seen());
        viewer.hide_player(&target);
        assert!(!seen());
        tracked.add_pairing(&viewer);
        assert!(!seen());
        viewer.show_player(&target);
        tracked.add_pairing(&viewer);
        assert!(seen());

        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn stale_tracking_drops_only_the_departing_actors_movement()
    -> Result<(), Box<dyn std::error::Error>> {
        let movement = |id| {
            JavaClient::encode_packet(&CUpdateEntityPos::new(
                VarInt(id),
                Vector3::new(1, 0, 0),
                false,
            ))
        };
        let other = movement(301)?;
        assert!(TrackedEntity::filter_java_pairing_extra(300, movement(300)?).is_none());
        assert_eq!(
            TrackedEntity::filter_java_pairing_extra(300, other.clone()),
            Some(other)
        );
        Ok(())
    }

    #[test]
    fn dismount_changes_the_remaining_riders_role() {
        let role = |ids: &[i32]| TrackedEntity::rider_role(ids.iter().copied(), 2);
        assert_eq!(role(&[1, 2]), Some(2));
        assert_eq!(role(&[2]), Some(1));
        assert_eq!(role(&[1]), None);

        for (observed, expected) in [
            (None, &[2][..]),
            (Some((2, true)), &[2]),
            (Some((1, false)), &[2]),
            (Some((1, true)), &[2, 1]),
        ] {
            let mut attempts = Vec::new();
            TrackedEntity::send_rider_role(2, |sent| {
                attempts.push(sent);
                // Even if the role changes back, there is no third attempt.
                if sent == 2 { observed } else { Some((2, true)) }
            });
            assert_eq!(attempts, expected);
        }

        // SetActorLink header followed by signed VarLong IDs and the link type.
        let update = BedrockUpdate::Link {
            vehicle: 3,
            rider: 2,
            replacement_role: role(&[2]),
        };
        let id = puffkin_protocol::bedrock::client::CSetActorLink::PACKET_ID as u8;
        assert!(update.overlaps(3, &[id, 6, 4, 2]));
        assert!(!update.overlaps(3, &[id, 6, 4, 1]));
        assert!(!update.overlaps(3, &[id, 6, 4, 0]));
        assert!(!update.overlaps(3, &[id, 6, 2, 1]));
    }

    #[tokio::test]
    async fn temporary_list_cleanup_filters_extras_when_tracking_or_ownership_expires()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::net::bedrock::{BedrockClient, TemporaryListEntries};
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (target, _peer) = java_sound_recipient(&server, &world, "ListedPlayer")?;
        target.tab_list_listed.store(false, Relaxed);
        let tracked = TrackedEntity::new(target.clone(), 64, 1, true);
        let (player, _viewer_peer) = java_sound_recipient(&server, &world, "ListViewer")?;
        let viewer = tracked.insert_viewer(&player).ok_or("Missing viewer")?;
        let uuid = target.gameprofile.id;
        let owner = Arc::new(());
        let token = Arc::downgrade(&owner);
        let entries = TemporaryListEntries::new([(uuid, owner)].into());
        let delta = |id| -> std::io::Result<Bytes> {
            let mut data = Vec::new();
            BedrockClient::write_raw_packet(
                &CMoveActorDelta::new(
                    VarULong(id),
                    MOVE_ACTOR_DELTA_FLAG_HAS_X,
                    1.,
                    0.,
                    0.,
                    0,
                    0,
                    0,
                ),
                &mut data,
            )?;
            Ok(data.into())
        };
        let actor = delta(tracked.entity_id as u64)?;
        let marker = delta(player.get_entity().entity_id as u64)?;
        let cleanup = |current, extras: &mut Vec<Bytes>| {
            tracked
                .validate_list_cleanup(&viewer, &target, &token, &entries, current, extras)
                .0
        };
        let mut translated = vec![actor, marker.clone()];
        assert!(cleanup(false, &mut translated));
        assert_eq!(translated.len(), 2);
        tracked.forget_player(&player);
        let mut hand = Vec::new();
        BedrockClient::write_raw_packet(
            &target
                .living_entity
                .bedrock_hand_packet(ItemStack::EMPTY, 0, KnownItems::default()),
            &mut hand,
        )?;
        let mut extras = translated.clone();
        extras.push(hand.into());
        assert!(cleanup(true, &mut extras));
        assert_eq!(extras.as_slice(), std::slice::from_ref(&marker));
        assert!(cleanup(false, &mut translated));
        assert!(translated.is_empty());
        entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(uuid, Arc::new(()));
        let encode = |list: &CPlayerList| -> std::io::Result<Bytes> {
            let mut raw = Vec::new();
            BedrockClient::write_raw_packet(list, &mut raw)?;
            Ok(raw.into())
        };
        let mut batch = player.bedrock_player_list();
        batch.entries.extend(target.bedrock_player_list().entries);
        let add = encode(&batch)?;
        assert!(TrackedEntity::player_list_entry(
            &add,
            uuid,
            CPlayerList::ACTION_ADD
        ));
        assert_eq!(
            TrackedEntity::without_list_entry(add, uuid, CPlayerList::ACTION_ADD),
            Some(encode(&player.bedrock_player_list())?)
        );
        batch.action = CPlayerList::ACTION_REMOVE;
        extras.push(encode(&batch)?);
        assert!(!cleanup(true, &mut extras));
        batch.entries.pop();
        assert_eq!(extras, [marker, encode(&batch)?]);
        assert!(!cleanup(false, &mut extras));
        assert!(extras.is_empty());
        server.shutdown().await;
        Ok(())
    }

    struct RepairViewer {
        tracked: Arc<TrackedEntity>,
        viewer: Uuid,
        with_extras: Uuid,
        replacing_motion: Uuid,
        repair_on: i32,
        saw_power: AtomicBool,
        repaired: AtomicBool,
        replaced_motion: AtomicBool,
    }

    impl EventRwHandler<PacketSentEvent> for RepairViewer {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut PacketSentEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                let version = CURRENT_MC_VERSION;
                if event.payload.as_ref().get_var_int().ok() != Some(VarInt(self.tracked.entity_id))
                {
                    return;
                }
                if event.packet_id == CEntityVelocity::to_id(version)
                    && event.player.gameprofile.id == self.replacing_motion
                    && !self.replaced_motion.swap(true, Relaxed)
                {
                    event.cancelled = true;
                    event
                        .extra_packets
                        .push((event.packet_id, event.payload.clone()));
                    return;
                }
                if event.player.gameprofile.id == self.with_extras
                    && [
                        CEntityVelocity::to_id(version),
                        CProjectilePower::to_id(version),
                    ]
                    .contains(&event.packet_id)
                {
                    event.extra_packets.push((
                        CKeepAlive::to_id(version),
                        Bytes::copy_from_slice(&72i64.to_be_bytes()),
                    ));
                }
                if event.player.gameprofile.id != self.viewer {
                    return;
                }
                if event.packet_id == CProjectilePower::to_id(version) {
                    self.saw_power.store(true, Relaxed);
                }
                if event.packet_id != self.repair_on || self.repaired.swap(true, Relaxed) {
                    return;
                }
                self.tracked.forget_player(&event.player);
                self.tracked.add_pairing(&event.player);
                event.extra_packets.extend([
                    (event.packet_id, event.payload.clone()),
                    (
                        CKeepAlive::to_id(version),
                        Bytes::copy_from_slice(&72i64.to_be_bytes()),
                    ),
                ]);
            })
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ChargePacket {
        Spawn(i32),
        Motion,
        Power,
        Bundle,
        Unrelated,
    }

    async fn read_charge_packets(
        viewer: &Player,
        peer: tokio::io::DuplexStream,
        entity_id: i32,
    ) -> Result<Vec<ChargePacket>, Box<dyn std::error::Error>> {
        use ChargePacket::{Bundle, Motion, Power, Spawn, Unrelated};

        let client = viewer.client.java().ok_or("Expected a Java client")?;
        assert!(client.try_send_packet(&CKeepAlive::new(73)));
        let version = CURRENT_MC_VERSION;
        let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
        tokio::time::timeout(HANG_TIMEOUT, async {
            let mut packets = Vec::new();
            loop {
                let packet = decoder.get_raw_packet().await?;
                let mut payload = packet.payload.as_ref();
                let id = packet.id;
                if id == CKeepAlive::to_id(version) {
                    let marker = payload.get_i64_be()?;
                    if marker == 71 {
                        continue;
                    }
                    if marker == 73 {
                        return Ok::<_, Box<dyn std::error::Error>>(packets);
                    }
                    assert_eq!(marker, 72);
                    packets.push(Unrelated);
                } else if id == CBundleDelimiter::to_id(version) {
                    assert!(payload.is_empty());
                    packets.push(Bundle);
                } else if id == CSpawnEntity::to_id(version) {
                    let spawn = CSpawnEntity::read_packet_data(payload, &version)?;
                    if spawn.entity_id.0 == entity_id {
                        packets.push(Spawn(spawn.data.0));
                    }
                } else if id == CEntityVelocity::to_id(version)
                    && payload.get_var_int()?.0 == entity_id
                {
                    packets.push(Motion);
                } else if id == CProjectilePower::to_id(version)
                    && payload.get_var_int()?.0 == entity_id
                {
                    assert_eq!(payload.get_f64_be()?.to_bits(), 0.1f64.to_bits());
                    assert!(payload.is_empty());
                    packets.push(Power);
                }
            }
        })
        .await?
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deflected_breeze_charge_sends_current_owner_and_guarded_power()
    -> Result<(), Box<dyn std::error::Error>> {
        check_deflection(CProjectilePower::to_id(CURRENT_MC_VERSION)).await?;
        check_deflection(CEntityVelocity::to_id(CURRENT_MC_VERSION)).await
    }

    async fn check_deflection(repair_on: i32) -> Result<(), Box<dyn std::error::Error>> {
        use ChargePacket::{Bundle, Motion, Power, Spawn, Unrelated};

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (attacker, attacker_peer) = java_sound_recipient(&server, &world, "Deflector")?;
        let (repaired, repaired_peer) = java_sound_recipient(&server, &world, "ReturningViewer")?;
        let pos = attacker.get_entity().pos.load();
        let shooter =
            crate::entity::r#type::from_type(&EntityType::BREEZE, pos, &world, Uuid::new_v4());
        let charge = crate::entity::r#type::from_type(
            &EntityType::BREEZE_WIND_CHARGE,
            pos,
            &world,
            Uuid::new_v4(),
        );
        let owner = charge
            .get_projectile_owner()
            .ok_or("Expected a projectile owner")?;
        owner.set_uuid(Some(shooter.get_entity().entity_uuid));
        assert!(world.add_entity_silent(shooter.clone()));
        assert!(world.add_entity_silent(charge.clone()));
        let entity = charge.get_entity();
        let tracked = world
            .entity_tracker
            .get_tracked_entity(entity.entity_id)
            .ok_or("Expected a tracker for the Breeze charge")?;
        tracked.add_pairing(&attacker);
        tracked.add_pairing(&repaired);

        assert_eq!(
            charge.projectile_acceleration_power().map(f64::to_bits),
            Some(0.0f64.to_bits())
        );
        attacker.attack(&charge);
        assert_eq!(owner.uuid(), Some(attacker.gameprofile.id));

        let (late, late_peer) = java_sound_recipient(&server, &world, "LateViewer")?;
        tracked.add_pairing(&late);
        let observer = Arc::new(RepairViewer {
            tracked: tracked.clone(),
            viewer: repaired.gameprofile.id,
            with_extras: attacker.gameprofile.id,
            replacing_motion: late.gameprofile.id,
            repair_on,
            saw_power: AtomicBool::new(false),
            repaired: AtomicBool::new(false),
            replaced_motion: AtomicBool::new(false),
        });
        server
            .plugin_manager
            .register_blocking(observer.clone(), EventPriority::Normal, None);
        tracked.send_changes(&world);
        drain_pairing(&repaired).await?;
        drain_pairing(&late).await?;
        assert!(observer.repaired.load(Relaxed));
        assert_eq!(
            observer.saw_power.load(Relaxed),
            repair_on == CProjectilePower::to_id(CURRENT_MC_VERSION)
        );
        assert!(observer.replaced_motion.load(Relaxed));
        assert!(tracked.is_seen_by(&repaired.gameprofile.id));

        // Drive the next motion synchronization without attacking again.
        entity.velocity.store(entity.velocity.load() * 1.1);
        entity.velocity_dirty.store(true, Relaxed);
        tracked.send_changes(&world);

        let initial_owner = shooter.get_entity().entity_id;
        let new_owner = attacker.get_entity().entity_id;
        let update = [Bundle, Motion, Power, Bundle];
        let extras = [Bundle, Motion, Unrelated, Power, Bundle, Unrelated];
        for (viewer, peer, mut expected, updates) in [
            (
                attacker,
                attacker_peer,
                vec![Spawn(initial_owner)],
                extras.repeat(2),
            ),
            (
                repaired,
                repaired_peer,
                vec![Spawn(initial_owner), Unrelated, Spawn(new_owner), Motion],
                update.to_vec(),
            ),
            (
                late,
                late_peer,
                vec![Spawn(new_owner), Motion, Motion, Power],
                update.to_vec(),
            ),
        ] {
            let packets = read_charge_packets(&viewer, peer, entity.entity_id).await?;
            expected.extend(updates);
            assert_eq!(packets, expected);
        }
        server.shutdown().await;
        Ok(())
    }

    struct ChangePairingDuringSpawnAndRemoval {
        tracked: Arc<TrackedEntity>,
        skipped_spawn: AtomicBool,
        repaired_equipment: AtomicBool,
        repaired_removal: AtomicBool,
        cancel_removal: AtomicBool,
        stall_removal: AtomicBool,
        entered: tokio::sync::Notify,
        resume: tokio::sync::Notify,
    }

    impl ChangePairingDuringSpawnAndRemoval {
        fn register(server: &Server, tracked: Arc<TrackedEntity>) -> Arc<Self> {
            let observer = Arc::new(Self {
                tracked,
                skipped_spawn: AtomicBool::new(false),
                repaired_equipment: AtomicBool::new(false),
                repaired_removal: AtomicBool::new(false),
                cancel_removal: AtomicBool::new(false),
                stall_removal: AtomicBool::new(false),
                entered: tokio::sync::Notify::new(),
                resume: tokio::sync::Notify::new(),
            });
            server
                .plugin_manager
                .register_blocking(observer.clone(), EventPriority::Normal, None);
            observer
        }
    }

    impl EventRwHandler<PacketSentEvent> for ChangePairingDuringSpawnAndRemoval {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut PacketSentEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                let version = CURRENT_MC_VERSION;
                let mut payload = event.payload.as_ref();
                let actor = Some(VarInt(self.tracked.entity_id));
                if event.packet_id == CKeepAlive::to_id(version)
                    && event.payload.as_ref() == 74i64.to_be_bytes()
                {
                    self.entered.notify_one();
                    self.resume.notified().await;
                    event.cancelled = true;
                    return;
                }
                if event.packet_id == CSpawnEntity::to_id(version)
                    && payload.get_var_int().ok() == actor
                    && !self.skipped_spawn.swap(true, Relaxed)
                {
                    self.tracked.forget_player(&event.player);
                } else if event.packet_id == CSetEquipment::to_id(version)
                    && payload.get_var_int().ok() == actor
                    && !self.repaired_equipment.swap(true, Relaxed)
                {
                    self.tracked.forget_player(&event.player);
                    self.tracked.add_pairing(&event.player);
                } else if event.packet_id == CRemoveEntities::to_id(version)
                    && payload.get_var_int().ok() == Some(VarInt(1))
                    && payload.get_var_int().ok() == actor
                {
                    if self.stall_removal.swap(false, Relaxed) {
                        self.entered.notify_one();
                        self.resume.notified().await;
                        return;
                    }
                    if self.cancel_removal.swap(false, Relaxed) {
                        event.cancelled = true;
                    } else if !self.repaired_removal.swap(true, Relaxed) {
                        self.tracked.add_pairing(&event.player);
                    } else {
                        return;
                    }
                } else {
                    return;
                }
                if event.packet_id != CRemoveEntities::to_id(version) {
                    event
                        .extra_packets
                        .push((event.packet_id, event.payload.clone()));
                }
                event.extra_packets.push((
                    CKeepAlive::to_id(version),
                    Bytes::copy_from_slice(&72i64.to_be_bytes()),
                ));
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stale_spawn_filters_extras_and_queued_removal_precedes_repair()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (viewer, peer) = java_sound_recipient(&server, &world, "PairingViewer")?;
        let client = viewer.client.java().ok_or("Expected a Java client")?;
        let mob = crate::entity::r#type::from_type(
            &EntityType::ZOMBIE,
            viewer.get_entity().pos.load(),
            &world,
            Uuid::new_v4(),
        );
        let slot = EquipmentSlot::MAIN_HAND;
        mob.get_living_entity()
            .ok_or("Expected a living entity")?
            .entity_equipment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .equipment
            .insert(slot, ItemStack::new(1, &Item::IRON_SWORD));
        let entity = mob.get_entity();
        assert!(world.add_entity_silent(mob.clone()));
        let tracked = world
            .entity_tracker
            .get_tracked_entity(entity.entity_id)
            .ok_or("Expected a tracker for the mob")?;
        let viewer_id = viewer.gameprofile.id;
        assert!(!tracked.is_seen_by(&viewer_id));

        let observer = ChangePairingDuringSpawnAndRemoval::register(&server, tracked.clone());

        tracked.add_pairing(&viewer);
        drain_pairing(&viewer).await?;
        assert!(observer.skipped_spawn.load(Relaxed));
        assert!(!tracked.is_seen_by(&viewer_id));
        tracked.add_pairing(&viewer);
        drain_pairing(&viewer).await?;
        assert!(observer.repaired_equipment.load(Relaxed));
        assert!(tracked.is_seen_by(&viewer_id));
        tracked.remove_player(&viewer);
        drain_pairing(&viewer).await?;
        assert!(observer.repaired_removal.load(Relaxed));
        assert!(tracked.is_seen_by(&viewer_id));
        // Re-pair before the writer starts the removal, first on the same tracker,
        // then on a replacement tracker as in same-dimension respawn.
        for respawn in [false, true] {
            assert!(client.try_send_packet(&CKeepAlive::new(74)));
            tokio::time::timeout(HANG_TIMEOUT, observer.entered.notified()).await?;
            if respawn {
                world.entity_tracker.respawn_entity(&mob, &world);
            } else {
                tracked.remove_player(&viewer);
            }
            let current = world
                .entity_tracker
                .get_tracked_entity(entity.entity_id)
                .ok_or("Expected the current tracker")?;
            assert_eq!(Arc::ptr_eq(&tracked, &current), !respawn);
            current.add_pairing(&viewer);
            assert!(current.is_seen_by(&viewer_id));
            observer.resume.notify_one();
            drain_pairing(&viewer).await?;
        }
        let replacement = world
            .entity_tracker
            .get_tracked_entity(entity.entity_id)
            .ok_or("Expected a replacement tracker")?;
        observer.stall_removal.store(true, Relaxed);
        replacement.remove_player(&viewer);
        tokio::time::timeout(HANG_TIMEOUT, observer.entered.notified()).await?;
        world.entity_tracker.respawn_entity(&mob, &world);
        let fresh = world
            .entity_tracker
            .get_tracked_entity(entity.entity_id)
            .ok_or("Expected a fresh tracker during the removal event")?;
        fresh.add_pairing(&viewer);
        assert!(fresh.is_seen_by(&viewer_id));
        observer.resume.notify_one();
        drain_pairing(&viewer).await?;
        observer.cancel_removal.store(true, Relaxed);
        fresh.remove_player(&viewer);
        // The entity can disappear before the writer reaches its spawn and final event.
        assert!(client.try_send_packet(&CKeepAlive::new(74)));
        tokio::time::timeout(HANG_TIMEOUT, observer.entered.notified()).await?;
        fresh.add_pairing(&viewer);
        fresh.send_to_tracking_players(
            &CEntityStatus::new(
                entity.entity_id,
                puffkin_data::entity::EntityStatus::Death as i8,
            ),
            &world,
        );
        entity.remove();
        observer.resume.notify_one();
        assert!(client.try_send_packet(&CKeepAlive::new(73)));

        assert_pairing_packets(peer, entity.entity_id).await?;
        server.shutdown().await;
        Ok(())
    }

    async fn assert_pairing_packets(
        peer: tokio::io::DuplexStream,
        entity_id: i32,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let version = CURRENT_MC_VERSION;
        let spawn = CSpawnEntity::to_id(version);
        let equipment = CSetEquipment::to_id(version);
        let removal = CRemoveEntities::to_id(version);
        let status = CEntityStatus::to_id(version);
        let keep_alive = CKeepAlive::to_id(version);
        let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
        let packets = tokio::time::timeout(HANG_TIMEOUT, async {
            let mut observed = Vec::new();
            loop {
                let packet = decoder.get_raw_packet().await?;
                let mut payload = packet.payload.as_ref();
                if packet.id == keep_alive {
                    let marker = payload.get_i64_be()?;
                    if marker == 71 {
                        continue;
                    }
                    if marker == 73 {
                        return Ok::<_, Box<dyn std::error::Error>>(observed);
                    }
                    assert_eq!(marker, 72);
                } else if packet.id == spawn {
                    assert_eq!(payload.get_var_int()?.0, entity_id);
                } else if packet.id == equipment {
                    let update = CSetEquipment::read(&mut payload, &version)?;
                    assert_eq!(update.entity_id.0, entity_id);
                    assert!(update.equipment.iter().any(|(id, stack)| {
                        *id == EquipmentSlot::MAIN_HAND.discriminant()
                            && stack.0.item.id == Item::IRON_SWORD.id
                    }));
                } else if packet.id == status {
                    assert_eq!(payload.get_i32_be()?, entity_id);
                } else if packet.id == removal {
                    assert_eq!(payload.get_var_int()?.0, 1);
                    assert_eq!(payload.get_var_int()?.0, entity_id);
                } else {
                    continue;
                }
                observed.push(packet.id);
            }
        })
        .await??;
        assert_eq!(
            packets,
            [
                keep_alive, spawn, keep_alive, spawn, equipment, removal, keep_alive, spawn,
                equipment, removal, spawn, equipment, removal, spawn, equipment, removal, spawn,
                equipment, keep_alive, spawn, equipment, status, removal
            ]
        );
        Ok(())
    }
}
