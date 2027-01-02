//! Shows Java players the blocks that packs add, see [`puffkin_data::custom_block`].
//!
//! For a Java client there is an invisible block that it can touch, and an item display in it. The
//! world itself only knows the block. Each chunk with such blocks has one entity of
//! [`World::show_entity`] that stands for all of its displays, so the clients that have the chunk
//! get them, and those alone. Blocks that nobody can see have no display.
//!
//! A client works out light by itself and takes these blocks for transparent ones that don't glow.
//! So it gets the light around them from the server, and each display brings its own.
//!
//! Clients with our mod get the blocks themselves instead, see [`block_mod`].

use std::{
    cell::LazyCell,
    f32::consts::FRAC_PI_2,
    iter::once,
    mem::take,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
};

use bytes::Bytes;
use dashmap::{DashMap, Entry};
use puffkin_data::{
    Block, BlockDirection, BlockState, BlockStateId, custom_block,
    data_component::DataComponent,
    data_component_impl::{BlockStateImpl, CustomModelDataImpl},
    entity::EntityType,
    item::Item,
    item_stack::ItemStack,
    packet::CURRENT_MC_VERSION,
    particle::Particle,
    sound::{Sound, SoundCategory},
    tracked_data::item_display,
    world::WorldEvent,
};
use puffkin_protocol::{
    ClientPacket, IdOr, VarInt,
    codec::item_stack_seralizer::ItemStackSerializer,
    java::client::play::{
        CLightUpdate, CParticle, CRemoveEntities, CSetEntityMetadata, CSoundEffect, CSpawnEntity,
        CWorldEvent, Metadata, MetadataSerializer,
    },
    ser::NetworkWriteExt,
};
use puffkin_util::{
    GameMode,
    math::{
        boundingbox::BoundingBox,
        position::{BlockPos, chunk_section_from_pos},
        quaternion::Quaternion,
        vector2::Vector2,
        vector3::Vector3,
    },
};
use puffkin_world::{
    chunk::{ChunkData, palette::BlockPalette},
    level::Level,
    lighting::LightEngine,
};
use rand::RngExt;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use uuid::Uuid;

use super::{WORLD_EVENT_RANGE, World};
use crate::{
    entity::{
        Entity, EntityBase, ShownAs,
        decoration::display::{QuaternionfSerializer, Vector3fSerializer},
        player::Player,
    },
    net::{
        ClientPlatform,
        bedrock::BedrockClient,
        java::{JavaClient, block_mod, chunk_data::light::ChunkLightExt},
    },
    world::entity_islands::AuditedReach,
};

/// The blocks that clients don't draw.
const INVISIBLE: [&Block; 4] = [
    &Block::BARRIER,
    &Block::STRUCTURE_VOID,
    &Block::LIGHT,
    &Block::AIR,
];
/// How far a display reaches over a block that it covers. Closer faces flicker from afar.
const MARGIN: f64 = 0.005;
/// Times 64 blocks. Clients leave out chunks that are too far away by themselves.
const VIEW_RANGE: f32 = 8.0;
/// What a client has to see of it to draw it. Models can be larger than their block.
const CULLING_WIDTH: f32 = 3.0;
const CULLING_HEIGHT: f32 = 2.0;
/// Ends the list of entity data.
pub(super) const METADATA_END: u8 = u8::MAX;
const MAX_LIGHT: u8 = 15;
/// How often chunks that are gone are looked for.
const TICKS_BETWEEN_CLEANUPS: u32 = 100;
/// As many as `ClientLevel.addDestroyBlockEffect` has for a whole block.
const BREAK_PARTICLES: i32 = 64;

/// The components of an item that change how it looks.
const LOOKS: [DataComponent; 9] = [
    DataComponent::ItemModel,
    DataComponent::CustomModelData,
    DataComponent::EnchantmentGlintOverride,
    DataComponent::DyedColor,
    DataComponent::BaseColor,
    DataComponent::BannerPatterns,
    DataComponent::PotDecorations,
    DataComponent::PotionContents,
    DataComponent::Profile,
];

/// How a state looks, as clients get it.
struct Look {
    /// The entity data of its display, but for the light and the end.
    display: Box<[u8]>,
    /// The options of its particles.
    item: Box<[u8]>,
}

static LOOKS_OF_STATES: LazyLock<DashMap<BlockStateId, Arc<Look>, FxBuildHasher>> =
    LazyLock::new(DashMap::default);

impl Look {
    /// How a state with a display looks.
    fn of(state: BlockStateId) -> Arc<Self> {
        if let Some(look) = LOOKS_OF_STATES.get(&state) {
            return look.clone();
        }
        let look = Arc::new(Self::new(state));
        LOOKS_OF_STATES.insert(state, look.clone());
        look
    }

    fn new(state: BlockStateId) -> Self {
        let item = shown_item(state);
        let (scale, translation) = placement(state);
        let turn = facing(state) * ITEM_TURN;
        let mut display = Vec::new();
        write(
            &mut display,
            &Metadata::new(item_display::TRANSLATION, serializer(translation)),
        );
        write(
            &mut display,
            &Metadata::new(item_display::SCALE, serializer(scale)),
        );
        write(
            &mut display,
            &Metadata::new(
                item_display::RIGHT_ROTATION,
                QuaternionfSerializer(turn.x, turn.y, turn.z, turn.w),
            ),
        );
        for (data, value) in [
            (item_display::VIEW_RANGE, VIEW_RANGE),
            (item_display::WIDTH, CULLING_WIDTH),
            (item_display::HEIGHT, CULLING_HEIGHT),
        ] {
            write(&mut display, &Metadata::new(data, value));
        }
        let item = ItemStackSerializer::from(item);
        let mut options = Vec::new();
        if item
            .write_template_with_version(&mut options, &CURRENT_MC_VERSION)
            .is_err()
        {
            options.clear();
        }
        write(&mut display, &Metadata::new(item_display::ITEM, item));
        Self {
            display: display.into(),
            item: options.into(),
        }
    }
}

pub(super) fn write<T: MetadataSerializer>(data: &mut Vec<u8>, entry: &Metadata<T>) {
    let length = data.len();
    if entry.write(&mut *data, &CURRENT_MC_VERSION).is_err() {
        data.truncate(length);
    }
}

pub(super) const fn serializer(vector: Vector3<f64>) -> Vector3fSerializer {
    let vector = vector.to_f32_lossy();
    Vector3fSerializer(vector.x, vector.y, vector.z)
}

/// The item in the display of a state. It tells the model the properties that don't just turn it.
fn shown_item(state: BlockStateId) -> ItemStack {
    let block = state.to_block();
    let item_of = |block: &Block| Item::from_id(block.item_id).unwrap_or(&Item::AIR);
    let item = item_of(block);
    let own = ItemStack::new(1, item);
    // Games before 1.21.2 don't know item models. They see the base of the block, if the pack has
    // nothing for them.
    let has_look_for_them = own.get_data_component::<CustomModelDataImpl>().is_some();
    let known = if has_look_for_them {
        item.base()
    } else if block.works_like(&Block::GLASS) {
        // Some games draw all parts of a texture solid if the item is clear glass.
        item_of(&Block::WHITE_STAINED_GLASS)
    } else {
        item_of(block.base())
    };
    let mut shown = ItemStack::new(1, known);
    for (id, value) in item.components {
        if LOOKS.contains(id) {
            shown.patch.push((*id, Some(value.clone_dyn())));
        }
    }
    let properties: Vec<_> = block
        .property_values(state)
        .map(|property| (property.key_str(), property.value_str()))
        .filter(|(key, _)| !["facing", "axis", "waterlogged"].contains(key))
        .map(|(key, value)| (key.into(), value.into()))
        .collect();
    if !properties.is_empty() && own.get_data_component::<BlockStateImpl>().is_none() {
        shown.set_data_component(BlockStateImpl {
            properties: properties.into(),
        });
    }
    shown
}

/// Clients turn the item in a display around.
const ITEM_TURN: Quaternion = Quaternion::new(0.0, 1.0, 0.0, 0.0);

/// How a model that faces north and stands upright has to turn for a state: the quarter turns
/// around the x axis, and the ones around the y axis that come after them.
pub fn quarter_turns(state: BlockStateId) -> [i8; 2] {
    let mut turns = [0, 0];
    for property in state.to_block().property_values(state) {
        turns = match (property.key_str(), property.value_str()) {
            ("facing", "east") => [0, -1],
            ("facing", "south") => [0, 2],
            ("facing", "west") => [0, 1],
            ("facing", "up") => [1, 0],
            ("facing", "down") | ("axis", "z") => [-1, 0],
            ("axis", "x") => [-1, -1],
            _ => turns,
        };
    }
    turns
}

fn facing(state: BlockStateId) -> Quaternion {
    let [x, y] = quarter_turns(state);
    let around = |turns: i8, x: f64, y: f64| {
        let angle = f32::from(turns) * FRAC_PI_2;
        Quaternion::from_angle_axis(angle, Vector3::new(x, y, 0.0))
    };
    around(y, 0.0, 1.0) * around(x, 1.0, 0.0)
}

/// The outline of a block without the water in it.
pub fn shapes(state: &BlockState) -> Vec<BoundingBox> {
    let count = state.outline_shapes.len();
    state.get_block_outline_shapes().take(count).collect()
}

/// The scale of a display, and where its middle is from the middle of the lower side of its block
/// on. It covers a block that the client draws.
fn placement(state: BlockStateId) -> (Vector3<f64>, Vector3<f64>) {
    let middle = Vector3::new(0.5, 0.5, 0.5);
    let lower_middle = Vector3::new(0.5, 0.0, 0.5);
    let shown = state.for_java();
    let boxes = shapes(shown.to_state());
    let around = (boxes.iter().copied()).reduce(|one, other| one.minmax(&other));
    let Some(around) = around.filter(|_| !INVISIBLE.contains(&shown.to_block())) else {
        return (Vector3::new(1.0, 1.0, 1.0), middle - lower_middle);
    };
    let scale = |min: f64, max: f64| 1.0 + 2.0 * MARGIN / (max - min).max(MARGIN);
    let scale = Vector3::new(
        scale(around.min.x, around.max.x),
        scale(around.min.y, around.max.y),
        scale(around.min.z, around.max.z),
    );
    // The post of a fence is in the middle of its block, whatever it connects to.
    let center = |min: f64, max: f64| {
        let has_middle = min < 0.5 && max > 0.5;
        if has_middle {
            0.5
        } else {
            f64::midpoint(min, max)
        }
    };
    let center = Vector3::new(
        center(around.min.x, around.max.x),
        center(around.min.y, around.max.y),
        center(around.min.z, around.max.z),
    );
    // It grows from there on, which doesn't cover the steps of stairs.
    let step = (BlockDirection::all().into_iter())
        .filter(|direction| has_step(&boxes, &center, *direction))
        .fold(Vector3::default(), |step, direction| {
            step + direction.to_offset().to_f64() * (MARGIN / 2.0)
        });
    (
        scale,
        center + (middle - center).multiply(scale.x, scale.y, scale.z) + step - lower_middle,
    )
}

/// Whether one of the boxes has a side that looks to `direction` and isn't past the center.
fn has_step(boxes: &[BoundingBox], center: &Vector3<f64>, direction: BlockDirection) -> bool {
    const PROBE: f64 = 1.0e-3;
    const QUARTERS: [f64; 2] = [0.25, 0.75];
    let (axis, is_up) = (direction.to_axis().into(), direction.positive());
    let out = if is_up { PROBE } else { -PROBE };
    let parts = || {
        QUARTERS.iter().flat_map(|x| {
            QUARTERS
                .iter()
                .flat_map(move |y| QUARTERS.iter().map(move |z| (*x, *y, *z)))
        })
    };
    boxes.iter().any(|shape| {
        let size = shape.max - shape.min;
        let side = shape.get_side(is_up).get_axis(axis);
        let is_past = (side - center.get_axis(axis)) * out > 0.0;
        !is_past
            && parts().any(|(x, y, z)| {
                let mut point = shape.min + size.multiply(x, y, z);
                point.set_axis(axis, side + out);
                !boxes.iter().any(|shape| shape.contains(point))
            })
    })
}

/// Whether Java clients need a display for a state.
pub fn has_display(state: BlockStateId) -> bool {
    let custom = |state: BlockStateId| state.to_block().custom;
    state.is_custom() && custom(state).is_some_and(|custom| custom.has_display)
}

/// Whether Java clients can't show a state by themselves, or not its light.
fn is_unlike_on_java(state: BlockStateId) -> bool {
    let has_other_light = || {
        let known = state.for_java().to_state();
        LightEngine::has_different_light_properties(state.to_state(), known)
    };
    state.is_custom() && (has_display(state) || has_other_light())
}

fn neighbors(position: &BlockPos) -> impl Iterator<Item = BlockPos> {
    let position = *position;
    (BlockDirection::all().into_iter()).map(move |direction| position.offset(direction.to_offset()))
}

/// The display of one block.
struct Shown {
    id: i32,
    state: BlockStateId,
    /// See [`pack_light`].
    light: i32,
    /// Somebody digs next to it, so it stays.
    is_revealed: bool,
}

impl Shown {
    fn spawn(&self, position: &BlockPos) -> impl Iterator<Item = Bytes> {
        let spawn = CSpawnEntity::new(
            self.id.into(),
            Uuid::new_v4(),
            i32::from(EntityType::ITEM_DISPLAY.id).into(),
            position.0.to_f64() + Vector3::new(0.5, 0.0, 0.5),
            0.0,
            0.0,
            0.0,
            0.into(),
            Vector3::default(),
        );
        encode(&spawn).into_iter().chain(self.data(true))
    }

    /// Its light, and how it looks.
    fn data(&self, with_look: bool) -> Option<Bytes> {
        let mut data = Vec::new();
        if with_look {
            data.extend_from_slice(&Look::of(self.state).display);
        }
        let light = Metadata::new(item_display::BRIGHTNESS, VarInt(self.light));
        write(&mut data, &light);
        data.push(METADATA_END);
        encode(&CSetEntityMetadata::new(self.id.into(), data.into()))
    }
}

/// Vanilla `LightCoordsUtil.pack`.
pub(super) fn pack_light(block: u8, sky: u8) -> i32 {
    let pack = |level: u8| i32::from(level.min(MAX_LIGHT)) << 4;
    pack(block) | pack(sky) << 16
}

pub(super) fn encode(packet: &impl ClientPacket) -> Option<Bytes> {
    JavaClient::encode_packet(packet).ok()
}

/// All displays of a chunk.
struct ChunkDisplays {
    entity: Entity,
    shown: Mutex<FxHashMap<BlockPos, Shown>>,
    /// A chunk next to it was not there yet.
    has_open_border: AtomicBool,
    /// Whether clients don't know the look or the light of a block in it.
    is_unlike_on_java: AtomicBool,
}

impl ChunkDisplays {
    /// Until the packets about a change are sent, so that they come in order.
    fn lock(&self) -> MutexGuard<'_, FxHashMap<BlockPos, Shown>> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state and the light of a display that a block needs. `is_revealed` if one can see it,
    /// whatever is around.
    fn wanted(
        &self,
        world: &World,
        position: &BlockPos,
        is_revealed: bool,
    ) -> Option<(BlockStateId, i32)> {
        let state = world.get_block_state_id_if_loaded(position)?;
        if !has_display(state) {
            return None;
        }
        let is_closed = |position: BlockPos| {
            let state = world.get_block_state_id_if_loaded(&position);
            if state.is_none() {
                self.has_open_border.store(true, Relaxed);
            }
            state.is_some_and(BlockStateId::is_solid_render)
        };
        if neighbors(position).all(is_closed) && !is_revealed {
            return None;
        }
        let (mut block, mut sky) = (state.to_state().luminance, 0);
        for position in neighbors(position).chain(once(*position)) {
            block = block.max(world.get_block_light_level(&position).unwrap_or(0));
            sky = sky.max(world.get_sky_light_level(&position));
        }
        Some((state, pack_light(block, sky)))
    }

    /// Looks again at the blocks at `positions`, and sends what changed.
    fn update<'a>(
        &self,
        world: &World,
        shown: &mut FxHashMap<BlockPos, Shown>,
        positions: impl IntoIterator<Item = &'a BlockPos>,
        is_revealed: bool,
    ) {
        let mut packets = Vec::new();
        let mut gone = Vec::new();
        for position in positions {
            let was_revealed = shown.get(position).is_some_and(|shown| shown.is_revealed);
            let is_revealed = is_revealed || was_revealed;
            let Some((state, light)) = self.wanted(world, position, is_revealed) else {
                gone.extend(shown.remove(position).map(|shown| VarInt(shown.id)));
                continue;
            };
            if let Some(known) = shown.get_mut(position) {
                let has_new_look = known.state != state;
                if has_new_look || known.light != light {
                    (known.state, known.light) = (state, light);
                    packets.extend(known.data(has_new_look));
                }
            } else {
                let id = Entity::reserve_ids(1);
                let new = Shown {
                    id,
                    state,
                    light,
                    is_revealed,
                };
                packets.extend(new.spawn(position));
                shown.insert(*position, new);
            }
        }
        if !gone.is_empty() {
            packets.extend(encode(&CRemoveEntities::new(&gone)));
        }
        if !packets.is_empty()
            && let Some(tracked) = (world.entity_tracker).get_tracked_entity(self.entity.entity_id)
        {
            tracked.for_each_java_viewer(|client| {
                if !client.has_block_mod() {
                    (packets.iter().cloned()).for_each(|packet| client.try_enqueue_packet(packet));
                }
            });
        }
    }

    /// Tells the clients with our mod which blocks are at some positions now.
    fn send_changes(&self, world: &World, positions: &[BlockPos]) {
        let _shown = self.lock();
        let Some(tracked) = (world.entity_tracker).get_tracked_entity(self.entity.entity_id) else {
            return;
        };
        let message = LazyCell::new(|| {
            let positions = positions.iter().copied();
            block_mod::changes(positions.map(|position| {
                let state = world.get_block_state_id_if_loaded(&position);
                (position, state)
            }))
        });
        tracked.for_each_java_viewer(|client| {
            if client.has_block_mod()
                && let Some(message) = &*message
            {
                client.send_to_block_mod(message.clone());
            }
        });
    }
}

impl EntityBase for ChunkDisplays {
    fn belongs_to_chunk(&self) -> bool {
        true
    }

    fn audited_reach(&self) -> Option<AuditedReach> {
        AuditedReach::at_rest(self)
    }

    fn send_java_spawn_packets(&self, client: &JavaClient, send: &mut dyn FnMut(Bytes)) {
        let shown = self.lock();
        if client.has_block_mod() {
            let chunk = self.entity.block_pos.load().chunk_position();
            let world = self.entity.world.load();
            let blocks = (world.level).read_chunk_sync(&chunk, |chunk| block_mod::chunk(chunk));
            if let Some(blocks) = blocks.flatten() {
                client.describe_blocks(send);
                send(blocks);
            }
            return;
        }
        for (position, shown) in &*shown {
            shown.spawn(position).for_each(&mut *send);
        }
    }

    fn send_bedrock_spawn_packets(&self, _client: &BedrockClient, _send: &mut dyn FnMut(Bytes)) {}

    fn shown_as(&self) -> ShownAs {
        ShownAs {
            ids: self.lock().values().map(|shown| shown.id).collect(),
            team: None,
        }
    }

    fn get_entity(&self) -> &Entity {
        &self.entity
    }

    fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct Change {
    position: BlockPos,
    /// Whether an added block is there, or was.
    is_added: bool,
}

/// The displays of a world.
#[derive(Default)]
pub(super) struct BlockDisplays {
    /// The chunks with blocks that need some. The entity tracker holds them.
    chunks: DashMap<Vector2<i32>, Weak<ChunkDisplays>, FxBuildHasher>,
    /// Whether there ever was one. Every block change asks for it.
    is_used: AtomicBool,
    /// Blocks that changed since the clients were told.
    changed: Mutex<Vec<Change>>,
    ticks: AtomicU32,
}

impl BlockDisplays {
    fn get(&self, chunk: Vector2<i32>) -> Option<Arc<ChunkDisplays>> {
        self.chunks.get(&chunk)?.upgrade()
    }

    pub(super) fn on_block_changed(
        &self,
        level: &Level,
        position: &BlockPos,
        old: BlockStateId,
        new: BlockStateId,
    ) {
        let is_added = old.is_custom() || new.is_custom();
        if is_added || self.is_used.load(Relaxed) {
            level.light_engine.report_changes();
            let mut changed = self.changed.lock().unwrap_or_else(PoisonError::into_inner);
            changed.push(Change {
                position: *position,
                is_added,
            });
        }
    }
}

/// What a chunk has of blocks that packs add.
#[derive(Default)]
struct Added {
    with_display: Vec<BlockPos>,
    is_unlike_on_java: bool,
}

/// `None` if a chunk only has blocks of the game.
fn added_blocks(chunk: &ChunkData) -> Option<Added> {
    const SIZE: usize = BlockPalette::SIZE;
    let mut added = None;
    chunk.section.with_blocks(|sections| {
        for (index, section) in sections.iter().enumerate() {
            if !section.contains_matching(BlockStateId::is_custom) {
                continue;
            }
            let added = added.get_or_insert_with(Added::default);
            if !section.contains_matching(is_unlike_on_java) {
                continue;
            }
            added.is_unlike_on_java = true;
            let corner = BlockPos::new(
                chunk.x * SIZE as i32,
                chunk.section.min_y + (index * SIZE) as i32,
                chunk.z * SIZE as i32,
            );
            for y in 0..SIZE {
                for z in 0..SIZE {
                    for x in 0..SIZE {
                        if has_display(section.get(x, y, z)) {
                            (added.with_display).push(corner.add(x as i32, y as i32, z as i32));
                        }
                    }
                }
            }
        }
    });
    added
}

impl World {
    /// Has to run before players who just got chunks get the entities in them.
    pub(crate) fn prepare_block_displays(&self, chunks: &[Vector2<i32>]) {
        if !custom_block::exist() {
            return;
        }
        for &chunk in chunks {
            self.find_block_displays(chunk);
            for beside in chunks_beside(chunk) {
                if let Some(displays) = self.block_displays.get(beside)
                    && displays.has_open_border.swap(false, Relaxed)
                {
                    let mut shown = displays.lock();
                    let border: Vec<_> = shown
                        .keys()
                        .filter(|position| is_on_border(position))
                        .copied()
                        .collect();
                    displays.update(self, &mut shown, &border, false);
                }
            }
        }
    }

    /// Starts to show the blocks of a chunk, if it has some that packs add.
    fn find_block_displays(&self, chunk: Vector2<i32>) {
        if self.block_displays.get(chunk).is_some() {
            return;
        }
        let data = self.level.read_chunk_sync(&chunk, Arc::clone);
        let Some(added) = data.and_then(|chunk| added_blocks(&chunk)) else {
            return;
        };
        let Some(world) = self.weak_self().and_then(|world| world.upgrade()) else {
            return;
        };
        let middle = Vector3::new(chunk.x * 16 + 8, self.get_bottom_y(), chunk.y * 16 + 8);
        let displays = Arc::new(ChunkDisplays {
            entity: Entity::new(world, middle.to_f64(), &EntityType::ITEM_DISPLAY),
            shown: Mutex::default(),
            has_open_border: AtomicBool::new(false),
            is_unlike_on_java: AtomicBool::new(added.is_unlike_on_java),
        });
        let mut shown = displays.lock();
        self.block_displays.is_used.store(true, Relaxed);
        match self.block_displays.chunks.entry(chunk) {
            // Somebody else was faster.
            Entry::Occupied(entry) if entry.get().strong_count() > 0 => return,
            entry => drop(entry.insert(Arc::downgrade(&displays))),
        }
        displays.update(self, &mut shown, &added.with_display, false);
        drop(shown);
        let entity: Arc<dyn EntityBase> = displays;
        self.show_entity(&entity);
    }

    /// Brings the displays up to date with the blocks and the light.
    pub(super) fn update_block_displays(&self) {
        if !custom_block::exist() {
            return;
        }
        let displays = &self.block_displays;
        let changed = take(
            &mut *displays
                .changed
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let mut chunks: FxHashMap<Vector2<i32>, FxHashSet<BlockPos>> = FxHashMap::default();
        let mut added: FxHashMap<Vector2<i32>, Vec<BlockPos>> = FxHashMap::default();
        for Change { position, is_added } in changed {
            if is_added {
                let added = added.entry(position.chunk_position()).or_default();
                added.push(position);
            }
            for position in neighbors(&position).chain(once(position)) {
                let chunk = position.chunk_position();
                let is_shown = || {
                    let displays = displays.get(chunk);
                    displays.is_some_and(|displays| displays.lock().contains_key(&position))
                };
                let state = self.get_block_state_id_if_loaded(&position);
                if state.is_some_and(is_unlike_on_java) || is_shown() {
                    chunks.entry(chunk).or_default().insert(position);
                }
            }
        }
        if !chunks.is_empty() {
            // A block that just came into view would be dark.
            self.level.light_engine.drain_queued(&self.level);
        }
        for (chunk, positions) in &chunks {
            if let Some(displays) = displays.get(*chunk) {
                let is_unlike_on_java = |position| {
                    let state = self.get_block_state_id_if_loaded(position);
                    state.is_some_and(is_unlike_on_java)
                };
                if positions.iter().any(is_unlike_on_java) {
                    displays.is_unlike_on_java.store(true, Relaxed);
                }
                let mut shown = displays.lock();
                displays.update(self, &mut shown, positions, false);
            } else if self.is_watched(*chunk) {
                self.find_block_displays(*chunk);
            }
        }
        for (chunk, positions) in &added {
            if let Some(displays) = displays.get(*chunk) {
                displays.send_changes(self, positions);
            } else if self.is_watched(*chunk) {
                self.find_block_displays(*chunk);
            }
        }
        self.send_light_near_displays();
        let tick = displays.ticks.fetch_add(1, Relaxed);
        if tick.is_multiple_of(TICKS_BETWEEN_CLEANUPS) {
            self.remove_block_displays(|chunk| !self.level.is_chunk_loaded(&chunk));
        }
    }

    fn is_watched(&self, chunk: Vector2<i32>) -> bool {
        let players = self.players.load();
        players.iter().any(|player| {
            let watched = player.watched_section.load();
            watched.is_within_distance(chunk.x, chunk.y)
        })
    }

    /// Forgets the displays of some chunks.
    pub(super) fn remove_block_displays(&self, is_gone: impl Fn(Vector2<i32>) -> bool) {
        let mut gone = Vec::new();
        (self.block_displays.chunks).retain(|chunk, displays| {
            let Some(displays) = displays.upgrade() else {
                return false;
            };
            let is_gone = is_gone(*chunk);
            if is_gone {
                gone.push(displays);
            }
            !is_gone
        });
        for displays in gone {
            self.entity_tracker.remove_entity(displays.as_ref(), self);
        }
    }

    /// Sends the light that changed near displays, and gives them the new one.
    fn send_light_near_displays(&self) {
        let displays = &self.block_displays;
        let sections = self.level.light_engine.take_changes();
        let mut chunks: FxHashMap<Vector2<i32>, Vec<i32>> = FxHashMap::default();
        for section in &sections {
            let chunk = chunks
                .entry(Vector2::new(section.x, section.z))
                .or_default();
            chunk.push(section.y);
        }
        let mut lit = FxHashSet::default();
        for (chunk, heights) in &chunks {
            let around = (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z)));
            let has_displays = around
                .map(|(x, z)| Vector2::new(chunk.x + x, chunk.y + z))
                .filter_map(|chunk| displays.get(chunk))
                .any(|displays| displays.is_unlike_on_java.load(Relaxed));
            if !has_displays {
                continue;
            }
            lit.extend(chunks_beside(*chunk).chain(once(*chunk)));
            if let Some(data) = self.level.read_chunk_sync(chunk, Arc::clone)
                && let Ok(packet) =
                    CLightUpdate::from_sections(&data, self.dimension.has_skylight, heights)
            {
                self.broadcast_to_chunk(*chunk, &packet);
            }
        }
        for displays in lit.into_iter().filter_map(|chunk| displays.get(chunk)) {
            let mut shown = displays.lock();
            let is_lit = |position: BlockPos| sections.contains(&chunk_section_from_pos(&position));
            let changed: Vec<_> = shown
                .keys()
                .filter(|position| is_lit(**position) || neighbors(position).any(is_lit))
                .copied()
                .collect();
            displays.update(self, &mut shown, &changed, false);
        }
    }

    /// Shows the blocks around one that somebody starts to break. A client removes it before the
    /// server could send them.
    pub(crate) fn reveal_blocks_around(&self, position: &BlockPos) {
        if !self.block_displays.is_used.load(Relaxed) {
            return;
        }
        for position in neighbors(position) {
            if let Some(displays) = self.block_displays.get(position.chunk_position()) {
                let mut shown = displays.lock();
                if !shown.contains_key(&position) {
                    displays.update(self, &mut shown, [&position], true);
                }
            }
        }
    }
}

fn chunks_beside(chunk: Vector2<i32>) -> impl Iterator<Item = Vector2<i32>> {
    [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .map(move |(x, z)| Vector2::new(chunk.x + x, chunk.y + z))
}

fn is_on_border(position: &BlockPos) -> bool {
    [position.0.x, position.0.z]
        .iter()
        .any(|at| matches!(at & 15, 0 | 15))
}

/// The particle of a state and its options. `known` is for the blocks that clients know.
pub(super) fn particle_of(state: BlockStateId, known: Particle) -> Option<(Particle, Box<[u8]>)> {
    if has_display(state) {
        let options = Look::of(state).item.clone();
        return (!options.is_empty()).then_some((Particle::Item, options));
    }
    let mut options = Vec::new();
    let state = VarInt(state.as_u16().into());
    options.write_var_int(&state).ok()?;
    Some((known, options.into()))
}

/// What a client plays by itself for the blocks that it knows.
struct Effect {
    sound: Option<Sound>,
    volume: f32,
    pitch: f32,
    particles: CloudOfParticles,
}

struct CloudOfParticles {
    count: i32,
    middle: Vector3<f64>,
    spread: Vector3<f32>,
    speed: f32,
}

/// `LevelEventHandler.levelEvent` for a block with a display that is gone.
fn breaking(state: &BlockState, position: &BlockPos, with_sound: bool) -> Effect {
    let sounds = state.get_sound_type();
    Effect {
        sound: sounds.break_sound.filter(|_| with_sound),
        volume: f32::midpoint(sounds.volume, 1.0),
        pitch: sounds.pitch * 0.8,
        particles: CloudOfParticles {
            count: BREAK_PARTICLES,
            middle: position.to_centered_f64(),
            spread: Vector3::new(0.25, 0.25, 0.25),
            speed: 0.05,
        },
    }
}

/// `LevelEventHandler.levelEvent` for a block with a display that somebody mines.
fn hitting(state: &BlockState, position: &BlockPos, face: i32, with_sound: bool) -> Effect {
    let sounds = state.get_sound_type();
    let face = u8::try_from(face).ok();
    let face = face.and_then(|face| BlockDirection::try_from(i32::from(face)).ok());
    let out = face.map_or_else(Vector3::default, |face| face.to_offset().to_f64());
    let spread = |out: f64| if out == 0.0 { 0.2 } else { 0.0 };
    Effect {
        sound: sounds.hit_sound.filter(|_| with_sound),
        volume: (sounds.volume + 1.0) / 8.0,
        pitch: sounds.pitch * 0.5,
        particles: CloudOfParticles {
            count: 1,
            middle: position.to_centered_f64() + out * 0.6,
            spread: Vector3::new(spread(out.x), spread(out.y), spread(out.z)),
            speed: 0.02,
        },
    }
}

impl World {
    /// Plays an event about a block with a display. A Java client would play it for a block that
    /// it knows. Returns whether it was one.
    ///
    /// The client of `source` already played it for what it has instead.
    pub(super) fn play_block_effect(
        &self,
        source: Option<&Player>,
        event: WorldEvent,
        position: BlockPos,
        data: i32,
    ) -> bool {
        if !custom_block::exist() {
            return false;
        }
        let with_sound = matches!(
            event,
            WorldEvent::ParticlesAndSoundDestroyBlock
                | WorldEvent::ParticlesAndSoundDestroyProgress
        );
        let (state, effect) = match event {
            WorldEvent::ParticlesAndSoundDestroyBlock | WorldEvent::ParticlesDestroyBlock => {
                let state = u16::try_from(data).ok().and_then(BlockStateId::from_raw);
                let Some(state) = state.filter(|state| has_display(*state)) else {
                    return false;
                };
                (state, breaking(state.to_state(), &position, with_sound))
            }
            WorldEvent::ParticlesAndSoundDestroyProgress | WorldEvent::ParticlesDestroyProgress => {
                let state = self.get_block_state_id_if_loaded(&position);
                let Some(state) = state.filter(|state| has_display(*state)) else {
                    return false;
                };
                let effect = hitting(state.to_state(), &position, data, with_sound);
                (state, effect)
            }
            _ => return false,
        };
        let sound = effect.sound.map(|sound| {
            CSoundEffect::new(
                IdOr::Id(sound as u16),
                SoundCategory::Blocks,
                &position.to_centered_f64(),
                effect.volume,
                effect.pitch,
                rand::rng().random(),
            )
        });
        let options = Look::of(state).item.clone();
        let cloud = effect.particles;
        let particles = CParticle::new(
            false,
            false,
            cloud.middle,
            cloud.spread,
            cloud.speed,
            cloud.count,
            VarInt(Particle::Item.to_id() as i32),
            &options,
        );
        let particles = encode(&particles).filter(|_| !options.is_empty());
        let sound = sound.and_then(|sound| encode(&sound));
        // A client with our mod plays the event itself.
        let event = LazyCell::new(|| {
            if matches!(
                event,
                WorldEvent::ParticlesAndSoundDestroyBlock | WorldEvent::ParticlesDestroyBlock
            ) {
                block_mod::event(event, position, state)
            } else {
                encode(&CWorldEvent::new(event as i32, position, data, false))
            }
        });
        // A player in creative mode breaks it at once, and hears it if the two sound alike.
        let heard_by = source.filter(|source| {
            let known = state.for_java().to_state();
            source.gamemode.load() == GameMode::Creative
                && known.get_sound_type().break_sound == effect.sound
        });
        let origin = position.0.to_f64();
        for player in self.players.load().iter() {
            let ClientPlatform::Java(client) = player.client.as_ref() else {
                continue;
            };
            let distance = (player.get_entity().pos.load()).squared_distance_to_vec(&origin);
            if distance >= WORLD_EVENT_RANGE * WORLD_EVENT_RANGE {
                continue;
            }
            if client.has_block_mod() {
                let has_played =
                    source.is_some_and(|source| source.entity_id() == player.entity_id());
                if !has_played && let Some(event) = &*event {
                    client.send_to_block_mod(event.clone());
                }
                continue;
            }
            let has_heard = heard_by.is_some_and(|source| source.entity_id() == player.entity_id());
            let sound = sound.iter().filter(|_| !has_heard);
            for packet in sound.chain(&particles) {
                client.try_enqueue_packet(packet.clone());
            }
        }
        true
    }

    /// Plays the sound of a block that somebody places. Their client already did if it knows the
    /// block.
    pub(crate) fn play_placing_sound(&self, player: &Player, at: &BlockPos) {
        let state = self.get_block_state(at);
        let sounds = state.get_sound_type();
        let Some(sound) = sounds.place_sound else {
            return;
        };
        let (volume, pitch) = (f32::midpoint(sounds.volume, 1.0), sounds.pitch * 0.8);
        let (sound, at) = (sound as u16, at.to_centered_f64());
        let category = SoundCategory::Blocks;
        if state.id.is_custom() {
            self.play_sound_raw(sound, category, &at, volume, pitch);
        } else {
            self.play_sound_raw_expect(player, sound, category, &at, volume, pitch);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, error::Error, num::NonZero};

    use puffkin_data::{
        custom_block::Definition, custom_item, data_component_impl::DataComponentImpl,
        dimension::Dimension,
    };
    use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
    use puffkin_protocol::{
        RawPacket, ServerPacket,
        java::{
            client::play::{CBlockUpdate, CCustomPayload, CKeepAlive},
            packet_decoder::TCPNetworkDecoder,
            server::config::SPluginMessage,
        },
        packet::MultiVersionJavaPacket,
        ser::NetworkReadExt,
    };
    use puffkin_world::{
        chunk::format::LightContainer, cylindrical_chunk_iterator::Cylindrical, world::BlockFlags,
    };
    use tokio::io::{BufReader, DuplexStream};
    use uuid::Uuid;

    use super::*;
    use crate::{
        server::Server,
        test_support::{
            java_connection, java_player_of, java_sound_recipient,
            read_java_packets_through_marker, server,
        },
    };

    type TestResult = Result<(), Box<dyn Error>>;

    fn block(name: &str, definition: Definition) -> &'static Block {
        custom_block::add(&format!("displays:{name}"), &Item::DIAMOND, definition).unwrap()
    }

    /// Gives a player the chunk that they stand in.
    fn watch(player: &Player) {
        let chunk = Vector2::new(0, 0);
        player.get_entity().set_pos(Vector3::new(8.5, 64.0, 8.5));
        let view = Cylindrical::new(chunk, NonZero::new(4).unwrap());
        player.watched_section.store(view);
        (player.chunk_sender.lock().unwrap()).mark_sent_out_of_band(chunk);
    }

    /// A Java client in an empty chunk.
    struct Viewer {
        server: Arc<Server>,
        world: Arc<World>,
        player: Arc<Player>,
        decoder: TCPNetworkDecoder<BufReader<DuplexStream>>,
        /// The places of its displays.
        displays: HashMap<i32, Vector3<f64>>,
        _folder: tempfile::TempDir,
    }

    impl Viewer {
        async fn new() -> Result<Self, Box<dyn Error>> {
            let folder = tempfile::tempdir()?;
            let server = server(&folder).await?;
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            let chunk = ChunkData::empty(0, 0);
            let sections = vec![LightContainer::Empty(0); chunk.section.count];
            chunk.light_engine.lock().unwrap().block_light = sections.into();
            (world.level.loaded_chunks).insert(Vector2::new(0, 0), Arc::new(chunk));
            let (player, peer) = java_sound_recipient(&server, &world, "Viewer")?;
            watch(&player);
            Ok(Self {
                server,
                world,
                player,
                decoder: TCPNetworkDecoder::new(BufReader::new(peer)),
                displays: HashMap::new(),
                _folder: folder,
            })
        }

        /// Somebody else comes, who sees the same. `mod_protocol` is that of their mod, if any.
        async fn change_player(&mut self, mod_protocol: Option<u8>) -> TestResult {
            let (mut connection, peer) = java_connection(&self.server)?;
            let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
            if let Some(protocol) = mod_protocol {
                let hello = SPluginMessage {
                    channel: "puffkin:blocks",
                    data: &[protocol],
                };
                connection.handle_plugin_message(hello).await;
            }
            let player = java_player_of(connection, &self.world, Uuid::new_v4(), "Other")?;
            let client = player.client.java().ok_or("not from Java")?;
            if client.has_block_mod() {
                // What it knows before the game starts
                decoder.get_raw_packet().await?;
            }
            watch(&player);
            let chunks = [Vector2::new(0, 0)];
            self.world.prepare_block_displays(&chunks);
            let tracker = &self.world.entity_tracker;
            tracker.update_player_chunks(&player, &self.world, &chunks);
            self.player = player;
            self.decoder = decoder;
            self.displays.clear();
            Ok(())
        }

        fn place(&self, position: BlockPos, block: &Block) {
            let state = block.default_state.id;
            (self.world).set_block_state(&position, state, BlockFlags::NOTIFY_ALL);
        }

        /// Ends a tick, and returns what the client got.
        async fn packets(&mut self) -> Result<Vec<RawPacket>, Box<dyn Error>> {
            let light = &self.world.level.light_engine;
            light.drain_queued(&self.world.level);
            self.world.flush_block_updates();
            self.player.try_send_client_packet(&CKeepAlive::new(1));
            let version = CURRENT_MC_VERSION;
            let packets = read_java_packets_through_marker(&mut self.decoder, version, 1).await?;
            for packet in &packets {
                let mut data = packet.payload.as_ref();
                if packet.id == CSpawnEntity::to_id(version) {
                    let spawn = CSpawnEntity::read_packet_data(&mut data, &version)?;
                    // A block that breaks drops an item.
                    if spawn.r#type.0 == i32::from(EntityType::ITEM_DISPLAY.id) {
                        self.displays.insert(spawn.entity_id.0, spawn.position);
                    }
                } else if packet.id == CRemoveEntities::to_id(version) {
                    for _ in 0..data.get_var_int()?.0 {
                        assert!(self.displays.remove(&data.get_var_int()?.0).is_some());
                    }
                }
            }
            Ok(packets)
        }

        fn has_display_at(&self, position: BlockPos) -> bool {
            let place = position.0.to_f64() + Vector3::new(0.5, 0.0, 0.5);
            self.displays.values().any(|at| *at == place)
        }
    }

    fn of<P: MultiVersionJavaPacket>(packets: &[RawPacket]) -> Vec<&[u8]> {
        (packets.iter())
            .filter(|packet| packet.id == P::to_id(CURRENT_MC_VERSION))
            .map(|packet| packet.payload.as_ref())
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clients_see_what_is_in_sight() -> TestResult {
        let mut viewer = Viewer::new().await?;
        let lamp = Definition {
            light: Some(12),
            ..Definition::of(&Block::STONE)
        };
        let lamp = block("lamp", lamp);
        let at = BlockPos::new(8, 65, 10);
        viewer.packets().await?;

        viewer.place(at, lamp);
        let packets = viewer.packets().await?;
        let updates = of::<CBlockUpdate>(&packets);
        let [mut update] = updates[..] else {
            panic!("{} blocks", updates.len());
        };
        update.get_i64_be()?;
        let barrier = Block::BARRIER.default_state.id.as_u16();
        assert_eq!(update.get_var_int()?.0, i32::from(barrier));
        assert!(viewer.has_display_at(at));
        // The barrier doesn't glow for the client.
        let lit = of::<CLightUpdate>(&packets);
        let mut lit = *lit.last().ok_or("no light")?;
        let lit = CLightUpdate::read(&mut lit, &CURRENT_MC_VERSION)?;
        assert_eq!((lit.chunk_x.0, lit.chunk_z.0), (0, 0));
        // The section below the world is the first one. It reaches the one below, and no further.
        let section = (at.0.y - viewer.world.get_bottom_y()) as usize / 16 + 1;
        let mask = lit.light_data.block_light_mask;
        let sent: Vec<_> = (0..26).filter(|section| mask.get_bit(*section)).collect();
        assert_eq!(sent, [section - 1, section]);
        assert_eq!(lit.light_data.empty_block_light_mask.as_u64(), 0);
        let index = (at.0.y as usize & 15) << 8 | 10 << 4 | 8;
        assert_eq!(lit.light_data.block_light_arrays[1][index / 2] & 15, 12);

        // Nobody sees it, until somebody digs for it or finds it.
        let around: Vec<_> = neighbors(&at).collect();
        for position in &around {
            viewer.place(*position, &Block::STONE);
        }
        viewer.packets().await?;
        assert!(viewer.displays.is_empty());
        viewer.world.reveal_blocks_around(&around[0]);
        viewer.packets().await?;
        assert!(viewer.has_display_at(at));
        viewer.place(at, &Block::AIR);
        viewer.packets().await?;
        assert!(viewer.displays.is_empty());

        // Somebody else who gets the chunk sees all of it.
        viewer.place(at, lamp);
        viewer.place(around[0], &Block::AIR);
        viewer.packets().await?;
        viewer.change_player(None).await?;
        viewer.packets().await?;
        assert!(viewer.has_display_at(at) && viewer.displays.len() == 1);

        viewer.world.remove_block_displays(|_| true);
        viewer.packets().await?;
        assert!(viewer.displays.is_empty());
        viewer.server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clients_get_the_effects_of_a_block_with_a_display() -> TestResult {
        let mut viewer = Viewer::new().await?;
        let metal = Definition {
            sound: custom_block::sound_type("minecraft:metal"),
            ..Definition::of(&Block::STONE)
        };
        let shown = block("metal", metal.clone());
        let plain = Definition {
            has_display: false,
            ..metal
        };
        let plain = block("plain_metal", plain);
        let at = BlockPos::new(8, 65, 10);
        for (block, is_shown) in [(shown, true), (plain, false)] {
            viewer.place(at, block);
            viewer.packets().await?;
            let flags = BlockFlags::NOTIFY_ALL;
            assert!(viewer.world.break_block_naturally(&at, None, true, flags));
            let packets = viewer.packets().await?;
            let events = of::<CWorldEvent>(&packets);
            assert_eq!(events.len(), usize::from(!is_shown), "{}", block.name);
            for particles in of::<CParticle>(&packets) {
                let item = Particle::Item.to_id() as i32;
                assert_eq!((&*particles).get_var_int()?.0, item);
            }
            assert_eq!(of::<CParticle>(&packets).len(), usize::from(is_shown));
            let sounds: Vec<_> = (of::<CSoundEffect>(&packets).into_iter())
                .map(|mut sound| sound.get_var_int().unwrap().0 - 1)
                .collect();
            let breaking = Sound::BlockMetalBreak as i32;
            assert_eq!(sounds.contains(&breaking), is_shown, "{sounds:?}");
        }
        viewer.server.shutdown().await;
        Ok(())
    }

    /// The messages for the mod.
    fn messages(packets: &[RawPacket]) -> Vec<&[u8]> {
        (of::<CCustomPayload>(packets).into_iter())
            .filter_map(|payload| payload.strip_prefix(b"\x0Epuffkin:blocks"))
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clients_with_our_mod_get_the_blocks_themselves() -> TestResult {
        let mut viewer = Viewer::new().await?;
        let ore = block("real", Definition::of(&Block::STONE));
        let number = ore.default_state.id.as_u16() - BlockStateId::COUNT;
        let (at, above) = (BlockPos::new(8, 65, 10), BlockPos::new(8, 66, 10));
        viewer.place(at, ore);
        viewer.packets().await?;

        // The messages of that version would be different.
        viewer.change_player(Some(2)).await?;
        viewer.packets().await?;
        assert!(viewer.has_display_at(at));
        let rules = &viewer.world.breaking_rules;
        assert!(rules.get(&viewer.player, &at, ore).is_some());

        viewer.change_player(Some(1)).await?;
        let packets = viewer.packets().await?;
        let section = (at.0.y - viewer.world.get_bottom_y()) / 16;
        let [chunk] = messages(&packets)[..] else {
            panic!("not one message");
        };
        assert_eq!(chunk[..11], [2, 0, 0, 0, 0, 0, 0, 0, 0, 1, section as u8]);
        let rules = &viewer.world.breaking_rules;
        assert!(rules.get(&viewer.player, &at, ore).is_none());

        viewer.place(above, ore);
        viewer.place(at, &Block::STONE);
        viewer.place(at.add(1, 0, 0), &Block::STONE);
        let packets = viewer.packets().await?;
        let [changes] = messages(&packets)[..] else {
            panic!("not one message");
        };
        let mut expected = vec![3, 2];
        for (position, number) in [(above, number + 1), (at, 0)] {
            expected.extend(position.as_long().to_be_bytes());
            expected.write_var_int(&VarInt(number.into()))?;
        }
        assert_eq!(changes, expected);

        let flags = BlockFlags::NOTIFY_ALL;
        assert!((viewer.world).break_block_naturally(&above, None, true, flags));
        let packets = viewer.packets().await?;
        let event = WorldEvent::ParticlesAndSoundDestroyBlock as i32;
        let mut expected = vec![4];
        expected.extend(event.to_be_bytes());
        expected.extend(above.as_long().to_be_bytes());
        expected.write_var_int(&VarInt(number.into()))?;
        assert!(messages(&packets).contains(&&*expected));
        assert_eq!(of::<CSoundEffect>(&packets).len(), 0);
        assert!(viewer.displays.is_empty());
        viewer.server.shutdown().await;
        Ok(())
    }

    /// Where a client shows a point of the model, from the corner of the block on. `Display` and
    /// `ItemDisplayRenderer` do the same.
    fn shown_at(state: BlockStateId, point: [f64; 3]) -> Vector3<f64> {
        let (scale, translation) = placement(state);
        let turn = facing(state) * ITEM_TURN * ITEM_TURN;
        let [x, y, z] = point.map(|side| side - 0.5);
        let turned = turn.transform(Vector3::new(x, y, z));
        turned.multiply(scale.x, scale.y, scale.z) + translation + Vector3::new(0.5, 0.0, 0.5)
    }

    #[test]
    fn models_turn_with_their_block() {
        let (front, top) = ([0.5, 0.5, 0.0], [0.5, 1.0, 0.5]);
        for (base, property, point, side) in [
            (&Block::FURNACE, "facing=north", front, [0.5, 0.5, 0.0]),
            (&Block::FURNACE, "facing=south", front, [0.5, 0.5, 1.0]),
            (&Block::FURNACE, "facing=east", front, [1.0, 0.5, 0.5]),
            (&Block::FURNACE, "facing=west", front, [0.0, 0.5, 0.5]),
            (&Block::DISPENSER, "facing=up", front, [0.5, 1.0, 0.5]),
            (&Block::DISPENSER, "facing=down", front, [0.5, 0.0, 0.5]),
            (&Block::OAK_LOG, "axis=y", top, [0.5, 1.0, 0.5]),
            (&Block::OAK_LOG, "axis=x", top, [1.0, 0.5, 0.5]),
            (&Block::OAK_LOG, "axis=z", top, [0.5, 0.5, 0.0]),
        ] {
            let name = format!("turning_{}", base.name);
            let block = block(&name, Definition::of(base));
            let (key, value) = property.split_once('=').unwrap();
            let property = block.parse_property(key, value).unwrap();
            let state = block
                .with_property(block.default_state.id, property)
                .unwrap();
            let [x, y, z] = side;
            let distance = (shown_at(state, point) - Vector3::new(x, y, z)).length();
            assert!(distance < 1.0e-6, "{} {key}={value}", base.name);
        }
    }

    #[test]
    fn older_games_see_the_base() {
        let for_all = || {
            let data = NbtTag::Compound(NbtCompound::new());
            let data = CustomModelDataImpl::read_data(&data).unwrap();
            (DataComponent::CustomModelData, data.clone_dyn())
        };
        for (name, base, looks, known) in [
            ("ore", &Block::IRON_ORE, vec![], &Item::IRON_ORE),
            ("glass", &Block::GLASS, vec![], &Item::WHITE_STAINED_GLASS),
            ("for_all", &Block::IRON_ORE, vec![for_all()], &Item::PAPER),
        ] {
            let name = format!("displays:known_{name}");
            let looks = (looks.into_iter()).map(|(id, look)| (id, Some(look)));
            let item = custom_item::add(&name, &Item::PAPER, looks.collect(), None).unwrap();
            let block = custom_block::add(&name, item, Definition::of(base)).unwrap();
            assert_eq!(shown_item(block.default_state.id).item, known, "{name}");
        }
    }

    #[test]
    fn displays_cover_what_clients_see() {
        for base in [
            &Block::OAK_STAIRS,
            &Block::SMOOTH_STONE_SLAB,
            &Block::OAK_FENCE,
            &Block::ICE,
        ] {
            let name = format!("covering_{}", base.name);
            let block = block(&name, Definition::of(base));
            for state in block.states {
                let (scale, _) = placement(state.id);
                let origin = shown_at(state.id, [0.5; 3]);
                if state.id.for_java() != state.id.base() {
                    continue;
                }
                let boxes = if base == &Block::OAK_FENCE {
                    // The outline doesn't tell the post from the arms.
                    let post = BoundingBox::new_array([0.375, 0.0, 0.375], [0.625, 1.0, 0.625]);
                    vec![post]
                } else {
                    shapes(state)
                };
                let grown: Vec<_> = (boxes.iter())
                    .map(|shape| {
                        let move_side = |side: Vector3<f64>| {
                            let (x, y, z) = (side.x - 0.5, side.y - 0.5, side.z - 0.5);
                            origin + Vector3::new(x * scale.x, y * scale.y, z * scale.z)
                        };
                        BoundingBox::new(move_side(shape.min), move_side(shape.max))
                    })
                    .collect();
                for shape in &boxes {
                    // Close to each corner, and a bit inside.
                    let inner = shape.contract_all(-MARGIN / 10.0);
                    for corner in 0..8 {
                        let side = |bit: i32, min: f64, max: f64| {
                            if corner & bit == 0 { min } else { max }
                        };
                        let point = Vector3::new(
                            side(1, inner.min.x, inner.max.x),
                            side(2, inner.min.y, inner.max.y),
                            side(4, inner.min.z, inner.max.z),
                        );
                        let is_covered = grown.iter().any(|shape| shape.contains(point));
                        assert!(is_covered, "{} at {point:?}", base.name);
                    }
                }
            }
        }
    }
}
