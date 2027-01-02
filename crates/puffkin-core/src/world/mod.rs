use crate::block::common::beehive;
use crate::block::common::command_block;
use crate::block::common::creaking_heart;
use crate::block::common::infested;
use crate::block::entities::beacon::BeaconBlockEntity;
use crate::block::entities::command_block::CommandBlockEntity;
pub use crate::block::entities::piston::PistonBlockEntity;
use crate::block::entities::state_actor::{build_state_actor, chunk_state_actors};
use crate::block::entities::{BlockEntity, BlockEntityChanges, block_entity_from_nbt};
use crate::content::MobConstructor;
use crate::entity::decoration::display::DisplayEntity;
use crate::entity::decoration::mannequin::walking::Walkers;
use crate::net::bedrock::{
    built_in_pack::actor_identifiers,
    custom_blocks::{self, KnownBlocks},
    custom_items::{self, KnownItems},
};
use crate::world::redstone::moving_blocks::MovingBlocks;
use crossbeam::{atomic::AtomicCell, channel::Receiver, utils::CachePadded};
use dashmap::{DashMap, Entry};
use indexmap::IndexMap;
use puffkin_data::chunk::Biome;
use puffkin_data::item::{BedrockItem, BedrockItemVersion};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::poi_type::PoiType;
use puffkin_profiler::cost::{self, CostKind};
use puffkin_profiler::scope::{self, Phase, Tag, WorldId};
use puffkin_protocol::bedrock::client::item_registry::{CItemRegistry, ItemData};
use puffkin_protocol::bedrock::client::level_event::{CLevelEvent, LevelEvent};
use puffkin_protocol::bedrock::client::{
    CBiomeDefinitionList, CJigsawStructureData, CUpdateBlock, CVoxelShapes,
    block_actor_data::CBlockActorData,
};
use puffkin_protocol::bedrock::network_item::NetworkItemDescriptor;
use puffkin_protocol::codec::data_component::data_to_proto_sound;
use puffkin_world::generation::generator::WorldGenerator;
use puffkin_world::generation::proto_chunk::{GenerationCache, ProtoChunk};
use puffkin_world::poi::{PoiStorage, SectionPos};
use puffkin_world::tick::{OrderedTick, set::TickSet};
use puffkin_world::world_info::data_files::{read_forced_chunks, read_raids, read_world_border};
use rayon::prelude::*;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, LazyLock, RwLock, Weak};
use std::{collections::HashMap, sync::atomic::Ordering};
use tracing::{debug, error, info, trace, warn};

pub mod chunks;
pub use chunks::{chunker, generation_cache};
pub mod entities;
pub(crate) use entities::EntityIndex;
pub use entities::{entity_islands, entity_list, entity_tracker, tick_graph};
mod block_update;
pub mod explosion;
pub mod game_event;
pub use game_event::vibration;
pub mod loot;
pub mod map;
pub mod poi;
pub use poi::poi_scan;
pub mod portal;
pub mod raid;
pub mod random;
pub mod random_sequences;
mod random_ticks;
pub mod redstone;
pub mod spawner;
pub use spawner::{
    cat_spawner, natural_spawner, patrol_spawner, phantom_spawner, village_siege,
    wandering_trader_spawner,
};
pub mod stopwatches;
pub mod surroundings;

use crate::block::RandomTickArgs;
use crate::world::chunker::is_within_chebyshev_distance;
use crate::{block::BlockEvent, entity::item::ItemEntity};
use crate::{
    block::{
        HandlePrecipitationArgs, OnScheduledTickArgs, PlayerWillDestroyArgs,
        registry::BlockRegistry,
    },
    command::client_suggestions,
    entity::{
        Entity, EntityBase, RemovalReason,
        attributes::send_all_attributes_for_living,
        player::Player,
        shown_seat_on,
        r#type::{load_entity_from_nbt, load_static_entity_from_nbt, self_and_passengers},
    },
    error::PuffkinError,
    net::{ClientPlatform, bedrock::BedrockClient, java::JavaClient, voice_chat},
    plugin::{
        block::block_break::BlockBreakEvent,
        packet_filter::PacketEdition,
        player::{
            player_change_world::PlayerChangeWorldEvent, player_join::PlayerJoinEvent,
            player_leave::PlayerLeaveEvent, player_respawn::PlayerRespawnEvent,
            player_spawn_location::PlayerSpawnLocationEvent,
        },
        server::packet::PacketSentEvent,
    },
    server::Server,
};
use arc_swap::ArcSwap;
use block_changes::{BlockChanges, SectionChanges};
use border::Worldborder;
use bytes::BufMut;
use chunks::{
    active_chunks::{ActiveChunkTracker, ActivePlayerArea},
    tick_order,
};
pub use explosion::{
    BlockInteraction, DefaultExplosionDamageCalculator, Explosion, ExplosionDamageCalculator,
    ExplosionInteraction, SimpleExplosionDamageCalculator,
};
use puffkin_config::BasicConfiguration;
use puffkin_data::block_properties::{blocks_movement, is_air};
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::MobCategory;
use puffkin_data::fluid::FluidState;
use puffkin_data::game_rules::{GameRule, GameRuleValue};
use puffkin_data::{
    Block, BlockStateId,
    entity::{EntityStatus, EntityType},
    fluid::Fluid,
    item_stack::ItemStack,
    particle::Particle,
    sound::{Sound, SoundCategory},
    world::{RAW, WorldEvent},
};
use puffkin_data::{BlockDirection, BlockId, BlockState, HorizontalFacingExt, translation};
use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
use puffkin_inventory::screen_handler::InventoryPlayer;
use puffkin_inventory::{Clearable, Inventory};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::bedrock::client::set_actor_data::{
    CActorPropertySchema, CSetActorData, PropertySyncData,
};
use puffkin_protocol::bedrock::client::start_game::{CStartGame, ServerTelemetryData};
use puffkin_protocol::java::client::play::{
    CBlockUpdate, CDisguisedChatMessage, CExplosion, CRespawn, CSetBlockDestroyStage,
    CSetPassengers, CWorldEvent, PlayerSpawnData,
};
use puffkin_protocol::java::client::play::{
    CPlayerSpawnPosition, CRecipeBookGive, CRecipeBookSettings, CSystemChatMessage, CUpdateRecipes,
};
use puffkin_protocol::java::client::play::{CSetEntityMetadata, Metadata};
use puffkin_protocol::{
    BClientPacket, ClientPacket, IdOr, SoundEvent,
    bedrock::{
        client::{
            block_event::CBlockEvent as CBedrockBlockEvent,
            creative_content::{
                CCreativeContent, CreativeCategory, CreativeGroupInfoPayload,
                CreativeItemEntryPayload,
            },
            level_sound_event::CLevelSoundEvent,
            player_list::CPlayerList,
            remove_actor::CRemoveActor,
            start_game::{Experiments, GamePublishSetting, LevelSettings},
            update_attributes::{AttributeData, CUpdateAttributes},
        },
        server::{
            actor_event::{ActorEventID, SActorEvent},
            text::SText,
        },
    },
    codec::{var_int::VarInt, var_long::VarLong, var_uint::VarUInt, var_ulong::VarULong},
    java::{
        self,
        client::play::{
            CBlockEntityData, CCustomPayload, CDamageEvent, CEntityStatus, CGameEvent, CLogin,
            CMultiBlockUpdate, CPlayerInfoUpdate, CRemoveEntities, CRemovePlayerInfo,
            CSetSelectedSlot, CSoundEffect, GameEvent, PlayerAction, PlayerInfoFlags,
        },
        server::play::SChatMessage,
    },
};
use puffkin_protocol::{
    codec::item_stack_seralizer::ItemStackSerializer,
    java::client::play::{
        CBlockEvent, CParticle, CRemoveMobEffect, CSetEquipment, CUpdateMobEffect,
    },
};
use puffkin_util::published_mutex::PublishedMutex;
use puffkin_util::resource_location::ResourceLocation;
use puffkin_util::text::{TextComponent, color::NamedColor};
use puffkin_util::version::JavaMinecraftVersion;
use puffkin_util::{
    Difficulty, HeightMap,
    math::{boundingbox::BoundingBox, position::BlockPos, vector3::Vector3},
};
use puffkin_util::{math::get_section_cord, math::vector2::Vector2, random::RandomSource};
use puffkin_world::world::{GetBlockError, ShapeUpdateLevel, WorldPortalExt};
use puffkin_world::{
    CURRENT_BEDROCK_MC_VERSION, biome,
    chunk::{io::Dirtiable, palette::bedrock_water_state},
};
use puffkin_world::{chunk::ChunkData, chunk_system::ChunkPos, world::BlockAccessor};
use puffkin_world::{
    level::{ChunkSaveHook, Level, RandomTickSample},
    tick::{TickPriority, order},
};
pub use puffkin_world::{world::BlockFlags, world_info::LevelData};
use rand::{RngExt, rng};
use scoreboard::Scoreboard;
use time::LevelTime;

pub mod areas;
mod block_changes;
pub mod border;
pub mod bossbar;
pub mod breaking_rules;
pub mod bulk_edit;
pub mod structure_placement;
pub use bossbar::custom_bossbar;
pub mod end;
pub mod fluid_border;
mod generators;
pub use end::{dragon_fight, end_podium};
pub mod environment;
pub mod particles;
mod players;
pub(crate) use players::player_touch::pickup_area;
pub(crate) mod block_displays;
pub(crate) mod mob_displays;
pub mod scoreboard;
pub mod solid_boxes;
pub mod waypoints;

pub use environment::{EnvironmentAttributes, brightness, sleep_status, time, weather};
pub use puffkin_data::environment_attribute::{Activity, MoonPhase};

use crate::custom_container::{ContainerCarriers, ContainerKinds, stays_on};
use crate::entity::mob::{
    Mob,
    spawn::{EntitySpawnReason, SpawnRuleLevel, finalize_spawn, save_with_riders},
};
use crate::plugin::api::events::player::player_teleport::TeleportCause;
use crate::plugin::api::events::world::spawn_change::SpawnChangeEvent;
use crate::plugin::api::events::{Cancellable, Payload};
use crate::plugin::{HandlerMap, has_handlers};
use crate::world::block_displays::particle_of;
use crate::world::natural_spawner::{ChunkRows, NaturalSpawner, SpawnRegion, SpawnState};
use crate::world::players::player_touch::{pickup_body, touch_entities};
use crate::world::tick_graph::{IdleEntity, TickGraph};
use puffkin_config::lighting::LightingEngineConfig;
use puffkin_config::redstone::RedstoneMode;
use puffkin_data::effect::StatusEffect;
use puffkin_world::chunk::ChunkHeightmapType::{self, MotionBlocking, WorldSurface};
use uuid::Uuid;
use weather::Weather;

pub const MAX_LIGHT_LEVEL: u8 = 15;
pub const POI_TYPE_TEST_INSTANCE: &str = "minecraft:test_instance";
const LIGHTNING_ROD_SEARCH_RADIUS: i32 = 128;
const CLIENT_GAME_RULES: [GameRule; 3] = [
    GameRule::ReducedDebugInfo,
    GameRule::ImmediateRespawn,
    GameRule::LimitedCrafting,
];
/// How far a world event reaches, in blocks.
const WORLD_EVENT_RANGE: f64 = 64.0;
/// Vanilla `ServerLevel.runBlockEvents` broadcast range.
const BLOCK_EVENT_RANGE: f64 = 64.0;
/// How far from a player a global world event is placed at most, in blocks.
const GLOBAL_EVENT_DISTANCE: f64 = 32.0;
pub const MOON_BRIGHTNESS_PER_PHASE: [f32; 8] = [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75];

#[must_use]
pub fn bedrock_chest_block_actor(
    state_id: BlockStateId,
    position: BlockPos,
) -> Option<NbtCompound> {
    crate::block::entities::chest_like_block_entity::build_chest_actor(position, state_id, None)
}

/// Vanilla `Mth.nextDouble` for a range that is not empty.
fn next_f64_between(random: &RandomSource, min: f64, max: f64) -> f64 {
    random.next_f64() * (max - min) + min
}

fn tick_entity(entity: &dyn EntityBase, server: &Server) {
    let base = entity.get_entity();
    base.tick_count.fetch_add(1, Relaxed);
    // Vanilla `rideTick`: a rider starts its tick without motion.
    if base.has_vehicle() {
        base.velocity.store(Vector3::default());
    }
    cost::measure(
        CostKind::Entity,
        base.entity_type.name(),
        || profiled_chunk(base.chunk_pos.load()),
        || entity.tick(entity, server),
    );
}

const fn profiled_chunk(chunk: Vector2<i32>) -> (i32, i32) {
    (chunk.x, chunk.y)
}

fn tick_passengers(vehicle: &dyn EntityBase, ticking: &FxHashSet<i32>, server: &Server) {
    let base = vehicle.get_entity();
    let passengers = base
        .passengers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    for passenger in passengers {
        let rider = passenger.get_entity();
        if rider.is_removed()
            || rider
                .get_vehicle()
                .is_none_or(|current| current.get_entity().entity_id != base.entity_id)
        {
            continue;
        }
        if passenger.get_player().is_some() {
            // The rest of its tick runs with its packets
            rider.velocity.store(Vector3::default());
            crate::entity::ride_tick(passenger.as_ref());
        } else {
            let active = ticking.contains(&rider.entity_id);
            if active {
                tick_entity(passenger.as_ref(), server);
                if rider.is_removed() {
                    continue;
                }
            }
            crate::entity::ride_tick(passenger.as_ref());
            if !active {
                // Keep positioning inactive riders without ticking their subtree.
                crate::entity::ride_tick_riders(passenger.as_ref());
                continue;
            }
        }
        tick_passengers(passenger.as_ref(), ticking, server);
    }
}

use ringmap::RingSet;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

impl PuffkinError for GetBlockError {
    fn is_kick(&self) -> bool {
        false
    }

    fn severity(&self) -> tracing::Level {
        tracing::Level::WARN
    }

    fn client_kick_reason(&self) -> Option<String> {
        None
    }
}

/// Represents a Minecraft world, containing entities, players, and the underlying level data.
///
/// Each dimension (Overworld, Nether, End) typically has its own `World`.
///
/// **Key Responsibilities:**
///
/// - Manages the `Level` instance for handling chunk-related operations.
/// - Stores and tracks active `Player` entities within the world.
/// - Provides a central hub for interacting with the world's entities and environment.
struct PendingPortalTeleport {
    entity_id: i32,
    cause: TeleportCause,
    transition: portal::PortalDestination,
}

/// Where the custom data of a world is saved. Dimensions share their root folder, not this file.
fn custom_data_path(level: &Level) -> std::path::PathBuf {
    level
        .level_folder
        .dim_folder
        .join("puffkin_custom_data.nbt")
}

/// Puffkin's own world data, empty when missing or unreadable.
fn read_custom_data(level: &Level) -> NbtCompound {
    if let Ok(bytes) = std::fs::read(custom_data_path(level))
        && let Ok(nbt) = puffkin_nbt::Nbt::read(
            &mut puffkin_nbt::deserializer::NbtReadHelperJava::new(std::io::Cursor::new(bytes)),
        )
    {
        nbt.root_tag
    } else {
        NbtCompound::new()
    }
}

/// Vanilla `LevelTicks.toRunThisTick` with its lazy `toRunThisTickSet`.
#[derive(Default)]
struct BlockTicksThisTick {
    ticks: Vec<OrderedTick<&'static Block>>,
    next: usize,
    /// Ticks not run yet, built on the first query.
    set: TickSet<BlockId>,
}

impl BlockTicksThisTick {
    const fn start(&mut self, ticks: &mut Vec<OrderedTick<&'static Block>>) {
        std::mem::swap(&mut self.ticks, ticks);
        self.next = 0;
    }

    fn next(&mut self) -> Option<(BlockPos, &'static Block)> {
        let tick = self.ticks.get(self.next)?;
        let entry = (tick.position, tick.value);
        self.next += 1;
        if !self.set.is_empty() {
            self.set.remove(&entry.0, entry.1.id);
        }
        Some(entry)
    }

    fn finish(&mut self, ticks: &mut Vec<OrderedTick<&'static Block>>) {
        std::mem::swap(&mut self.ticks, ticks);
        self.next = 0;
        self.set.clear();
    }

    fn contains(&mut self, pos: BlockPos, block: BlockId) -> bool {
        if self.set.is_empty() && self.next < self.ticks.len() {
            for tick in &self.ticks[self.next..] {
                self.set.insert(&tick.position, tick.value.id);
            }
        }
        self.set.contains(&pos, block)
    }
}

type ChunkTickers = IndexMap<BlockPos, Arc<dyn BlockEntity>, FxBuildHasher>;
type TickerLists = DashMap<Vector2<i32>, ChunkTickers, FxBuildHasher>;

#[derive(puffkin_macros::ThreadSafe)]
#[repr(C)]
pub struct World {
    /// Represents the World's Unique Identifier
    pub uuid: Uuid,
    /// The key clients know this world by. Distinct for every world of the server.
    key: String,
    /// The underlying level, responsible for chunk management and terrain generation.
    pub level: Arc<Level>,
    pub(crate) profiler_id: WorldId,
    pub level_info: Arc<ArcSwap<LevelData>>,
    pub(crate) metadata_save: Arc<std::sync::Mutex<()>>,
    /// A map of active players within the world, keyed by their unique UUID.
    pub players: ArcSwap<Vec<Arc<Player>>>,
    /// Players watching the end credits after leaving this world through the End's exit
    /// portal. Like vanilla `removePlayerImmediately` they are out of the level (not
    /// ticked, tracked or counted here) but still online, so the server finds them.
    pub players_in_credits: ArcSwap<Vec<Arc<Player>>>,
    /// A map of active entities within the world, keyed by their unique UUID.
    /// This does not include players.
    pub entities: entity_list::EntityList,
    pub(crate) entity_index: Arc<EntityIndex>,
    island_schedule: std::sync::Mutex<entity_islands::Schedule>,
    pub random: random::WorldRandom,
    ignores_players: std::sync::atomic::AtomicBool,
    /// The server's scoreboard. Every world shares it, as vanilla's `ServerLevel.getScoreboard`
    /// returns the server's.
    pub scoreboard: Arc<std::sync::Mutex<Scoreboard>>,
    /// The world's worldborder, defining the playable area and controlling its expansion or contraction.
    pub worldborder: std::sync::Mutex<Worldborder>,
    /// What the border holds fluids in, if it does. It follows the border once per tick.
    fluid_limits: AtomicCell<Option<fluid_border::FluidLimits>>,
    generators: generators::Generators,
    /// The areas that plugins set up in this world.
    pub areas: Arc<areas::Areas>,
    /// How blocks break where plugins say so.
    pub breaking_rules: breaking_rules::BreakingRules,
    /// The world's time, including counting ticks for weather, time cycles, and statistics.
    pub level_time: PublishedMutex<LevelTime>,
    /// The type of dimension the world is in.
    pub dimension: Dimension,
    pub sea_level: i32,
    pub min_y: i32,
    /// The world's weather, including rain and thunder levels.
    pub weather: PublishedMutex<Weather>,
    sleep_status: std::sync::Mutex<sleep_status::SleepStatus>,
    /// Block Behaviour
    pub block_registry: Arc<BlockRegistry>,
    pub mob_constructor: MobConstructor,
    pub server: Weak<Server>,
    /// Those of the server's plugin manager. Every hopper asks for them, and many threads that
    /// upgrade `server` at once slow each other down.
    plugin_handlers: Arc<ArcSwap<HandlerMap>>,
    pub(crate) container_kinds: Arc<ContainerKinds>,
    /// Whether there was a saved container of a plugin, which can be missing now.
    pub(crate) has_saved_containers: std::sync::atomic::AtomicBool,
    pub(crate) container_carriers: ContainerCarriers,
    /// Vanilla's `ObjectLinkedOpenHashSet<BlockEventData>`: FIFO, and an event equal to one
    /// still waiting is not queued twice.
    pub synced_block_event_queue: std::sync::Mutex<RingSet<BlockEvent, FxBuildHasher>>,
    handling_tick: std::sync::atomic::AtomicBool,
    /// Block ticks of the running tick, for `will_block_tick_this_tick`.
    block_ticks_this_tick: std::sync::Mutex<BlockTicksThisTick>,
    /// See [`World::neighbor_updates_observed`].
    neighbor_updates_observed: std::sync::atomic::AtomicBool,
    /// How many blocks have changed, see [`World::count_block_change`].
    block_changes: CachePadded<std::sync::atomic::AtomicU64>,
    /// A map of unsent block changes, keyed by block position.
    unsent_block_changes: std::sync::Mutex<BlockChanges>,
    /// Persisted vanilla POI storage for portals, test controllers, and other block POIs.
    pub portal_poi: std::sync::Mutex<portal::PortalPoiStorage>,
    pending_portal_teleports: crossbeam::queue::SegQueue<PendingPortalTeleport>,
    portal_tickets: std::sync::Mutex<FxHashMap<Vector2<i32>, i64>>,
    pending_mounts: crossbeam::queue::SegQueue<(i32, Uuid)>,
    poi_chunk_receiver: std::sync::Mutex<Receiver<(ChunkPos, Weak<ChunkData>)>>,
    /// Occupied beds of newly loaded chunks, waiting for the chunk's entities.
    pub unchecked_beds: std::sync::Mutex<Vec<BlockPos>>,
    /// Villager job sites and their current owners.
    pub wandering_trader_spawner: wandering_trader_spawner::WanderingTraderSpawner,
    pub patrol_spawner: patrol_spawner::PatrolSpawner,
    pub phantom_spawner: phantom_spawner::PhantomSpawner,
    pub cat_spawner: cat_spawner::CatSpawner,
    pub village_siege: village_siege::VillageSiege,
    /// Active raids in this world.
    pub raids: std::sync::Mutex<raid::Raids>,
    /// Serializes `World::tick`'s `std::mem::take` window against `save_dimension_data` snapshots,
    /// `activate_entity_chunk` raider restoration, and active raid chunk retention.
    pub raids_tick_lock: std::sync::Mutex<()>,
    /// Serializes `save_dimension_data` snapshot capture and disk replacement so concurrent saves
    /// cannot rename an older snapshot over a newer one.
    pub dimension_data_save_lock: tokio::sync::Mutex<()>,
    /// End Dragon fight manager (only present in `THE_END` dimension).
    pub dragon_fight: Option<std::sync::Mutex<dragon_fight::DragonFight>>,
    pub spawn_state: ArcSwap<SpawnState>,
    natural_spawn_chunk_cache: std::sync::Mutex<NaturalSpawnChunkCache>,
    pub active_chunks: RwLock<Arc<FxHashSet<Vector2<i32>>>>,
    /// Scheduled and random tick buffers, reused every tick.
    tick_data: std::sync::Mutex<puffkin_world::level::TickData>,
    pub navigation_change_sequence: std::sync::atomic::AtomicU64,
    /// Entities spawned by ticking entities, with their sequential order.
    tick_spawns: std::sync::Mutex<Vec<(u64, i32)>>,
    active_chunk_tracker: std::sync::Mutex<ActiveChunkTracker>,
    pending_forced_entity_chunks: std::sync::Mutex<FxHashSet<Vector2<i32>>>,
    pending_entity_chunks: std::sync::Mutex<FxHashSet<Vector2<i32>>>,
    pub forced_chunks: std::sync::Mutex<FxHashSet<Vector2<i32>>>,
    /// Mode changes temporarily replace the block entity, so the edit lock must outlive it.
    pub(crate) command_block_edit_lock: std::sync::Mutex<()>,
    /// Chunks kept loaded and ticking by `GameTest`s and plugins and how often each one is held.
    /// Unlike `/forceload` chunks they aren't saved.
    held_chunks: std::sync::Mutex<FxHashMap<Vector2<i32>, usize>>,
    /// Block entities indexed by chunk, so ticking only visits the currently
    /// active chunks instead of scanning every loaded block entity each tick.
    pub block_entities:
        DashMap<Vector2<i32>, FxHashMap<BlockPos, Arc<dyn BlockEntity>>, FxBuildHasher>,
    /// Vanilla ticks in registration order. Adjacent hoppers depend on that order.
    ticking_block_entities: TickerLists,
    /// The live block entities that listen to game events, which hardly any chunk has.
    pub(crate) listening_block_entities: TickerLists,
    /// Positions of live block entities whose change flags were set; drained after the
    /// block entity tick.
    changed_block_entities: Arc<crate::block::entities::changes::ChangeQueue>,
    /// Chunks whose saved block entities are older than the live ones.
    outdated_block_entities: DashMap<Vector2<i32>, (), FxBuildHasher>,
    /// Moving blocks, for their tick order and collisions.
    pub moving_blocks: redstone::moving_blocks::MovingBlocks,
    pub solid_boxes: solid_boxes::SolidBoxIndex,
    block_displays: block_displays::BlockDisplays,
    extra_steps: redstone::extra_steps::ExtraSteps,
    pending_block_entity_migrations: crossbeam::queue::SegQueue<Vector2<i32>>,
    /// Persistent custom data for the world (matching Bukkit's `PersistentDataHolder`)
    pub custom_data: std::sync::Mutex<NbtCompound>,
    /// Persistent custom data for block entities at specific positions
    pub custom_block_entity_data: DashMap<BlockPos, NbtCompound, FxBuildHasher>,
    pub(crate) encoded_chunk_cache: crate::net::chunk_sender::EncodedChunkCache,
    /// Entity tracker responsible for tracking entity visibility and sending delta/status packets to watchers.
    pub entity_tracker: entity_tracker::EntityTracker,
    pub walkers: Walkers,
    /// The waypoints on the players' locator bars.
    pub waypoints: waypoints::WaypointManager,
}

#[derive(Clone, Copy)]
pub(crate) enum BlockBreakingProgress {
    Start { stage: i32, speed: f32 },
    Update { stage: i32, speed: Option<f32> },
    Stop,
}

impl PartialEq for World {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
    }
}

impl Eq for World {}

pub struct BlockChange {
    pub previous: BlockStateId,
    outgoing_entity: Option<Arc<dyn BlockEntity>>,
}

fn detach_before_callbacks(old: &Block, new: &Block) -> bool {
    old.works_like(&Block::CREAKING_HEART)
        || old.works_like(&Block::SCULK_SHRIEKER)
        // A moving block must not be saved without its entity.
        || old == &Block::MOVING_PISTON
        || (old.has_block_entity() && old.block_entity_type == new.block_entity_type)
}

/// `Level.canHaveWeather`
fn dimension_has_weather(dimension: &Dimension) -> bool {
    dimension.has_skylight && !dimension.has_ceiling && *dimension != Dimension::THE_END
}

pub enum BlockEntityLookup {
    Unloaded,
    Loaded(Option<Arc<dyn BlockEntity>>),
}

impl World {
    const TAB_LIST_ADD_FLAGS: u8 = PlayerInfoFlags::ADD_PLAYER.bits()
        | PlayerInfoFlags::UPDATE_LISTED.bits()
        | PlayerInfoFlags::UPDATE_GAME_MODE.bits()
        | PlayerInfoFlags::UPDATE_LATENCY.bits()
        | PlayerInfoFlags::UPDATE_DISPLAY_NAME.bits()
        | PlayerInfoFlags::UPDATE_LIST_PRIORITY.bits()
        | PlayerInfoFlags::UPDATE_HAT.bits();

    #[must_use]
    pub fn is_flat(&self) -> bool {
        // Vanilla ServerLevel.isFlat uses the Overworld generator for every dimension.
        let overworld_id = Dimension::OVERWORLD.minecraft_name;
        if let Some(server) = self.server.upgrade()
            && let Some(overworld) = server
                .worlds
                .load()
                .iter()
                .find(|world| world.dimension.minecraft_name == overworld_id)
        {
            return matches!(
                overworld.level.world_gen().as_ref(),
                WorldGenerator::Flat(_)
            );
        }
        if self.dimension.minecraft_name == overworld_id {
            return matches!(self.level.world_gen().as_ref(), WorldGenerator::Flat(_));
        }
        self.level_info
            .load()
            .world_gen_settings
            .dimensions
            .get(overworld_id)
            .is_some_and(|dimension| dimension.generator.generator_type == "minecraft:flat")
    }

    pub async fn get_block_state_id_async(&self, position: &BlockPos) -> BlockStateId {
        if !self.is_in_build_limit(*position) {
            return Block::AIR.default_state.id;
        }

        let (chunk_coordinate, relative) = position.chunk_and_chunk_relative_position();
        self.level
            .get_or_fetch_chunk(chunk_coordinate, |chunk| {
                chunk
                    .section
                    .get_block_absolute_y(relative.x as usize, relative.y, relative.z as usize)
                    .unwrap_or(Block::AIR.default_state.id)
            })
            .await
    }

    pub async fn get_block_state_async(&self, position: &BlockPos) -> &'static BlockState {
        let id = self.get_block_state_id_async(position).await;
        BlockState::from_id(id)
    }

    pub async fn get_heightmap_height_async(
        &self,
        height_map: ChunkHeightmapType,
        x: i32,
        z: i32,
    ) -> i32 {
        let chunk_pos = Vector2::new(x >> 4, z >> 4);
        self.level
            .get_or_fetch_chunk(chunk_pos, |chunk| {
                chunk
                    .heightmap
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(height_map, x, z, self.min_y)
            })
            .await
    }

    #[must_use]
    #[expect(clippy::too_many_lines)]
    pub fn load(
        level: Arc<Level>,
        level_info: Arc<ArcSwap<LevelData>>,
        dimension: Dimension,
        block_registry: Arc<BlockRegistry>,
        mob_constructor: MobConstructor,
        server: Weak<Server>,
    ) -> Self {
        if level.redstone_config.mode == RedstoneMode::Optimized {
            level.set_tick_speeds(block_registry.tick_speeds());
        }
        let has_redstone_tick_rate = level.redstone_config.has_tick_rate();
        if level_info.load().has_redstone_tick_rate != has_redstone_tick_rate {
            level_info.rcu(|info| {
                let mut info = (**info).clone();
                info.has_redstone_tick_rate = has_redstone_tick_rate;
                info
            });
        }
        let sea_level = level.world_gen().heights().sea_level;
        let level_time = LevelTime::for_dimension(&dimension, &level_info.load());
        let weather = Weather::for_dimension(&dimension, &level_info.load());

        // POI regions are loaded from disk when queried.
        let portal_poi = portal::PortalPoiStorage::new(level.level_folder.poi_folder.clone());
        let poi_chunk_receiver = level.chunk_listener.add_global_chunk_listener();
        let custom_data = read_custom_data(&level);

        let (scoreboard, plugin_handlers, container_kinds) =
            server.upgrade().map_or_else(Default::default, |server| {
                let _ = level.rt_handle.set(server.runtime.clone());
                (
                    server.scoreboard.clone(),
                    server.plugin_manager.handlers.clone(),
                    server.container_kinds.clone(),
                )
            });

        let dimension_folder = &level.level_folder.dim_folder;
        // Several worlds can have the same dimension.
        let profiler_id = WorldId::register(&format!(
            "{} {}",
            Self::folder_name(&level),
            dimension.minecraft_name
        ));
        let dragon_fight = dragon_fight::DragonFight::for_dimension(&level, &dimension);
        let forced_chunks: FxHashSet<_> =
            read_forced_chunks(dimension_folder).into_iter().collect();
        let raids = raid::Raids::from_save_data(read_raids(dimension_folder));
        let worldborder = Worldborder::from_data(&read_world_border(
            dimension_folder,
            &dimension,
            &level_info.load().legacy_world_border,
        ));
        let areas = areas::Areas::load(dimension_folder);
        let mut chunk_loading = level
            .chunk_loading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for &pos in &forced_chunks {
            chunk_loading.add_force_ticket(pos);
        }
        chunk_loading.send_change();
        drop(chunk_loading);

        Self {
            uuid: Uuid::new_v4(),
            key: dimension.minecraft_name.to_string(),
            level,
            profiler_id,
            level_info,
            metadata_save: Arc::default(),
            players: ArcSwap::new(Arc::new(Vec::new())),
            players_in_credits: ArcSwap::new(Arc::new(Vec::new())),
            entities: entity_list::EntityList::default(),
            entity_index: Arc::default(),
            island_schedule: std::sync::Mutex::default(),
            random: random::WorldRandom::default(),
            ignores_players: std::sync::atomic::AtomicBool::new(false),
            scoreboard,
            plugin_handlers,
            container_kinds,
            has_saved_containers: std::sync::atomic::AtomicBool::new(false),
            container_carriers: ContainerCarriers::default(),
            worldborder: std::sync::Mutex::new(worldborder),
            fluid_limits: AtomicCell::new(None),
            generators: generators::Generators::default(),
            areas: Arc::new(areas),
            breaking_rules: breaking_rules::BreakingRules::default(),
            level_time: PublishedMutex::new(level_time),
            weather: PublishedMutex::new(weather),
            sleep_status: std::sync::Mutex::new(sleep_status::SleepStatus::default()),
            block_registry,
            mob_constructor,
            sea_level,
            min_y: dimension.min_y,
            dimension,
            synced_block_event_queue: std::sync::Mutex::new(RingSet::default()),
            handling_tick: std::sync::atomic::AtomicBool::new(false),
            block_ticks_this_tick: std::sync::Mutex::default(),
            neighbor_updates_observed: std::sync::atomic::AtomicBool::new(false),
            block_changes: CachePadded::default(),
            unsent_block_changes: std::sync::Mutex::default(),
            portal_poi: std::sync::Mutex::new(portal_poi),
            pending_portal_teleports: crossbeam::queue::SegQueue::new(),
            portal_tickets: std::sync::Mutex::default(),
            pending_mounts: crossbeam::queue::SegQueue::new(),
            poi_chunk_receiver: std::sync::Mutex::new(poi_chunk_receiver),
            unchecked_beds: std::sync::Mutex::new(Vec::new()),
            wandering_trader_spawner: wandering_trader_spawner::WanderingTraderSpawner::default(),
            patrol_spawner: patrol_spawner::PatrolSpawner::default(),
            phantom_spawner: phantom_spawner::PhantomSpawner::default(),
            cat_spawner: cat_spawner::CatSpawner::default(),
            village_siege: village_siege::VillageSiege::default(),
            raids: std::sync::Mutex::new(raids),
            raids_tick_lock: std::sync::Mutex::new(()),
            dimension_data_save_lock: tokio::sync::Mutex::new(()),
            dragon_fight,
            spawn_state: ArcSwap::new(Arc::new(SpawnState::empty())),
            natural_spawn_chunk_cache: std::sync::Mutex::new(NaturalSpawnChunkCache::default()),
            active_chunks: RwLock::new(Arc::default()),
            tick_data: std::sync::Mutex::default(),
            navigation_change_sequence: std::sync::atomic::AtomicU64::new(0),
            tick_spawns: std::sync::Mutex::new(Vec::new()),
            active_chunk_tracker: std::sync::Mutex::new(ActiveChunkTracker::default()),
            pending_forced_entity_chunks: std::sync::Mutex::new(FxHashSet::default()),
            pending_entity_chunks: std::sync::Mutex::new(FxHashSet::default()),
            forced_chunks: std::sync::Mutex::new(forced_chunks),
            held_chunks: std::sync::Mutex::new(FxHashMap::default()),
            server,
            command_block_edit_lock: std::sync::Mutex::new(()),
            block_entities: DashMap::default(),
            ticking_block_entities: DashMap::default(),
            listening_block_entities: DashMap::default(),
            changed_block_entities: Arc::default(),
            outdated_block_entities: DashMap::default(),
            moving_blocks: redstone::moving_blocks::MovingBlocks::default(),
            solid_boxes: solid_boxes::SolidBoxIndex::default(),
            block_displays: block_displays::BlockDisplays::default(),
            extra_steps: redstone::extra_steps::ExtraSteps::default(),
            pending_block_entity_migrations: crossbeam::queue::SegQueue::new(),
            custom_data: std::sync::Mutex::new(custom_data),
            custom_block_entity_data: DashMap::default(),
            encoded_chunk_cache: crate::net::chunk_sender::EncodedChunkCache::default(),
            entity_tracker: entity_tracker::EntityTracker::new(),
            walkers: Walkers::default(),
            waypoints: waypoints::WaypointManager::default(),
        }
    }

    /// Vanilla `LevelChunk.postProcessGeneration` for each generated chunk whose neighbours are
    /// complete now, also outside simulation distance.
    pub fn post_process_chunks(self: &Arc<Self>, loaded: &[ChunkPos]) {
        if loaded.is_empty() {
            return;
        }
        let around = |center: ChunkPos| {
            (center.x - 1..=center.x + 1)
                .flat_map(move |x| (center.y - 1..=center.y + 1).map(move |z| ChunkPos::new(x, z)))
        };
        // The fluids flow into the chunks around, so those must not unload.
        let _unloads = self.level.hold_unloads();
        for pos in loaded.iter().copied().flat_map(around) {
            let Some(chunk) = self.level.read_chunk_sync(&pos, Arc::clone) else {
                continue;
            };
            if chunk.needs_post_processing()
                && around(pos).all(|pos| self.level.is_chunk_loaded(&pos))
            {
                for marked in chunk.take_post_processing() {
                    self.post_process(marked);
                }
            }
        }
    }

    fn post_process(self: &Arc<Self>, pos: BlockPos) {
        let (block, state_id) = self.get_block_and_state_id(&pos);
        let fluid = Fluid::of_block_state(state_id);
        if let Some(handler) = self.block_registry.get_puffkin_fluid(fluid.id) {
            handler.on_scheduled_tick(self, fluid, &pos);
        }
        if block == &Block::WATER || block == &Block::LAVA {
            if let Some(handler) = self.block_registry.get_puffkin_block(block.id) {
                handler.on_scheduled_tick(OnScheduledTickArgs {
                    world: self,
                    block,
                    state_id,
                    position: &pos,
                });
            }
            return;
        }
        let updated = self.update_from_neighbor_shapes(state_id, &pos);
        if updated != state_id {
            // Vanilla doesn't tell anyone, because it sends the chunk only after this.
            self.set_block_state(
                &pos,
                updated,
                BlockFlags::NOTIFY_LISTENERS
                    | BlockFlags::UPDATE_KNOWN_SHAPE
                    | BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK,
            );
        }
    }

    /// Keeps a chunk loaded and ticking until [`Self::release_chunk`], without waiting for it.
    /// It starts to tick with the next world tick.
    pub fn hold_chunk(&self, chunk: Vector2<i32>) {
        let mut held = self
            .held_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let holders = held.entry(chunk).or_insert(0);
        *holders += 1;
        if *holders == 1 {
            let mut chunk_loading = self
                .level
                .chunk_loading
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            chunk_loading.add_force_ticket(chunk);
            chunk_loading.send_change();
        }
    }

    /// Ends one [`Self::hold_chunk`].
    pub fn release_chunk(&self, chunk: Vector2<i32>) {
        let mut held = self
            .held_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match held.get_mut(&chunk) {
            Some(holders) if *holders > 1 => *holders -= 1,
            Some(_) => {
                held.remove(&chunk);
                let mut chunk_loading = self
                    .level
                    .chunk_loading
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                chunk_loading.remove_force_ticket(chunk);
                chunk_loading.send_change();
            }
            None => {}
        }
    }

    /// Players no longer keep chunks ticking or mobs spawning. A recording of a few forced chunks
    /// has nothing else around them.
    pub fn ignore_players(&self) {
        self.ignores_players.store(true, Relaxed);
    }

    /// The players that keep chunks ticking and mobs spawning.
    #[expect(clippy::rc_buffer, reason = "shares the list `players` holds")]
    pub(crate) fn chunk_loading_players(&self) -> Arc<Vec<Arc<Player>>> {
        if self.ignores_players.load(Relaxed) {
            return Arc::default();
        }
        self.players.load_full()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "active chunk tracking combines players and force tickets"
    )]
    pub fn update_active_chunks(self: &Arc<Self>) {
        let sim_dist = self.server.upgrade().map_or(16, |s| {
            s.advanced_config.networking.java.simulation_distance.get()
        }) as i32;
        let players = self.chunk_loading_players();
        let mut forced_chunks = self
            .forced_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        self.collect_portal_chunks(&mut forced_chunks);
        forced_chunks.extend(
            self.held_chunks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .keys()
                .copied(),
        );
        if let Some(fight) = &self.dragon_fight {
            let fight = fight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if fight.has_players() {
                forced_chunks.extend(fight.arena_chunks());
            }
        }
        let mut tracker = self
            .active_chunk_tracker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut active_chunks = self
            .active_chunks
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut newly_active = Vec::new();
        let mut migrations = Vec::new();
        let mut loaded = Vec::new();
        let mut current_players = FxHashSet::default();

        let spectators_generate_chunks =
            self.level_info.load().game_rules.spectators_generate_chunks;

        for player in players.iter() {
            if player.is_spectator() && !spectators_generate_chunks {
                continue;
            }
            let id = player.gameprofile.id;
            current_players.insert(id);
            tracker.update_player(
                id,
                ActivePlayerArea {
                    center: player.get_entity().chunk_pos.load(),
                    simulation_distance: sim_dist,
                },
                Arc::make_mut(&mut active_chunks),
                &mut newly_active,
            );
        }
        let removed_players: Vec<_> = tracker
            .players
            .keys()
            .filter(|id| !current_players.contains(id))
            .copied()
            .collect();
        for id in removed_players {
            tracker.remove_player(id, Arc::make_mut(&mut active_chunks));
        }
        tracker.sync_forced_chunks(
            &forced_chunks,
            Arc::make_mut(&mut active_chunks),
            &mut newly_active,
        );

        // An active position can unload and reload between drains. Deduplicate only
        // within this pass so the replacement chunk gets its own migration.
        for change in self.level.loaded_chunk_changes() {
            if let puffkin_world::level::LoadedChunkChange::Loaded(pos) = change {
                newly_active.push(pos);
            }
        }
        let mut seen = FxHashSet::default();
        for pos in newly_active {
            if !seen.insert(pos) {
                continue;
            }
            loaded.push(pos);
            if active_chunks.contains(&pos) && self.level.is_chunk_loaded(&pos) {
                migrations.push(pos);
            }
        }
        let activated = migrations.len();
        let mut pending_migrations = FxHashSet::default();
        while let Some(pos) = self.pending_block_entity_migrations.pop() {
            pending_migrations.insert(pos);
        }
        for pos in pending_migrations {
            if active_chunks.contains(&pos) && self.level.is_chunk_loaded(&pos) {
                migrations.push(pos);
            }
        }
        drop(active_chunks);
        drop(tracker);
        let spawnable_chunks = self.count_natural_spawn_chunks(
            players
                .iter()
                .filter(|player| spectators_generate_chunks || !player.is_spectator())
                .map(|player| player.get_entity().chunk_pos.load()),
        );
        for &pos in &loaded {
            self.index_test_instance_pois(pos);
            self.restore_moving_blocks(pos);
        }
        for pos in &migrations[..activated] {
            let Some((scheduled, unchecked)) = self.level.read_chunk_sync(pos, |chunk| {
                crate::block::entities::creaking_heart::recover_generated_hearts(chunk)
            }) else {
                continue;
            };
            if scheduled {
                self.level.track_scheduled_chunk(*pos);
            }
            // A chunk can unload after the scheduler drained its check but before dispatch.
            for heart in unchecked {
                creaking_heart::restore_support_check(self, heart);
            }
        }
        for pos in migrations {
            self.migrate_pending_block_entities(pos);
        }

        // No tracker or chunk guard may span fluid callbacks.
        self.post_process_chunks(&loaded);
        self.dry_fluids_outside(&loaded);
        for pos in forced_chunks {
            if !self.level.is_chunk_loaded(&pos)
                || self
                    .level
                    .read_entity_chunk_sync(&pos, |chunk| chunk.live.load(Ordering::Acquire))
                    .unwrap_or(false)
            {
                continue;
            }
            let mut pending = self
                .pending_forced_entity_chunks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !pending.insert(pos) {
                continue;
            }
            drop(pending);
            let world = self.clone();
            if self
                .level
                .spawn_task(async move {
                    // TODO: a refused chunk is read and logged again every tick, see
                    // `request_entity_chunk`.
                    let chunk = world.level.get_entity_chunk(pos).await;
                    let still_forced = world
                        .forced_chunks
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .contains(&pos)
                        || world
                            .held_chunks
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .contains_key(&pos)
                        || world.has_portal_ticket(pos)
                        || world.dragon_fight.as_ref().is_some_and(|fight| {
                            let fight = fight
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            fight.has_players() && fight.arena_chunks().any(|chunk| chunk == pos)
                        });
                    if still_forced {
                        world.activate_entity_chunk(&chunk);
                    }
                    world
                        .pending_forced_entity_chunks
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&pos);
                })
                .is_none()
            {
                self.pending_forced_entity_chunks
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&pos);
            }
        }

        self.spawn_state.store(Arc::new(SpawnState::new(
            spawnable_chunks,
            &self.entities,
            self,
        )));
    }

    fn process_poi_chunks(&self) {
        let mut chunks = Vec::new();
        if let Ok(receiver) = self.poi_chunk_receiver.try_lock() {
            for _ in 0..poi_scan::MAX_CHUNKS_PER_TICK {
                let Ok((_, chunk)) = receiver.try_recv() else {
                    break;
                };
                if let Some(chunk) = chunk.upgrade() {
                    chunks.push(chunk);
                }
            }
        }
        if chunks.is_empty() {
            return;
        }
        let mut storage = self
            .portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut unchecked_beds = self
            .unchecked_beds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for chunk in chunks {
            unchecked_beds.extend(poi_scan::scan_chunk(&mut storage, &chunk));
        }
    }

    fn count_natural_spawn_chunks(&self, player_chunks: impl Iterator<Item = Vector2<i32>>) -> i32 {
        self.natural_spawn_chunk_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .count(player_chunks.collect())
    }

    pub fn get_lighting_config(&self) -> LightingEngineConfig {
        self.server
            .upgrade()
            .map(|s| s.advanced_config.world.lighting)
            .unwrap_or_default()
    }

    /// The key the client knows this world by, distinct from the key of every other world.
    #[must_use]
    pub fn world_key(&self) -> &str {
        &self.key
    }

    pub(crate) fn set_world_key(&mut self, key: String) {
        self.key = key;
    }

    /// Get the world folder name (e.g., `world`, `world_nether`, `world_the_end`).
    /// Falls back to "world" if the name cannot be determined.
    pub fn get_world_name(&self) -> &str {
        Self::folder_name(&self.level)
    }

    fn folder_name(level: &Level) -> &str {
        level
            .level_folder
            .root_folder
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("world")
    }

    /// Moves the world's spawn point and saves it.
    pub fn set_spawn(
        self: &Arc<Self>,
        server: &Arc<Server>,
        position: BlockPos,
        yaw: f32,
        pitch: f32,
    ) {
        let current_info = self.level_info.load();
        let previous_position = BlockPos::new(
            current_info.spawn_x,
            current_info.spawn_y,
            current_info.spawn_z,
        );
        let event = SpawnChangeEvent::new(
            self.clone(),
            previous_position,
            current_info.spawn_yaw,
            current_info.spawn_pitch,
            position,
            yaw,
            pitch,
        );
        server.plugin_manager.fire_blocking(server, event);

        let mut new_info = (**current_info).clone();
        new_info.spawn_dimension = self.dimension.minecraft_name.to_string();
        new_info.spawn_x = position.0.x;
        new_info.spawn_y = position.0.y;
        new_info.spawn_z = position.0.z;
        new_info.spawn_yaw = yaw;
        new_info.spawn_pitch = pitch;
        new_info.initialized = true;
        self.level_info.store(Arc::new(new_info));

        // Without this the new spawn point only lives in memory - it looks like it "worked" (the
        // in-session respawn/compass reads the same in-memory value) but silently reverts to the
        // old one on the next restart, since nothing actually reached level.dat.
        if let Err(err) = server.save_world_spawn(self) {
            error!("Failed to save the world spawn: {err}");
        }
    }

    /// Returns the configured shared world spawn block position and rotation.
    #[must_use]
    pub fn get_spawn_location(&self) -> (BlockPos, f32, f32) {
        let level_info = self.level_info.load();
        (
            BlockPos::new(level_info.spawn_x, level_info.spawn_y, level_info.spawn_z),
            level_info.spawn_yaw,
            level_info.spawn_pitch,
        )
    }

    /// Vanilla `WorldBorder.isWithinBounds(BlockPos)`.
    #[must_use]
    pub fn is_inside_border(&self, position: &BlockPos) -> bool {
        self.worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(f64::from(position.0.x), f64::from(position.0.z))
    }

    #[must_use]
    pub fn is_in_spawn_protection(&self, player: &Player, position: &BlockPos) -> bool {
        let level_info = self.level_info.load();
        if level_info.spawn_dimension != self.dimension.minecraft_name {
            return false;
        }

        if player.permission_lvl.load() == puffkin_util::permission::PermissionLvl::Four {
            return false;
        }

        let Some(server) = self.server.upgrade() else {
            return false;
        };

        let radius = server.basic_config.spawn_protection;
        if radius == 0 {
            return false;
        }

        // Vanilla only protects the spawn once there is an operator, and never from one.
        let operators = server
            .data
            .operator_config
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if operators.ops.is_empty() || operators.get_entry(&player.gameprofile.id).is_some() {
            return false;
        }
        drop(operators);

        let radius = i32::try_from(radius).unwrap_or(i32::MAX);
        let dx = (level_info.spawn_x - position.0.x).abs();
        let dz = (level_info.spawn_z - position.0.z).abs();

        dx <= radius && dz <= radius
    }

    pub async fn shutdown(&self) -> Result<(), String> {
        let result = self.save_for_shutdown().await;
        self.close_storage().await;
        result
    }

    pub(crate) async fn save_for_shutdown(&self) -> Result<(), String> {
        self.save_forced_chunks().await;
        // A disabled fight has no state to flush. Preserve its unreadable file on unload.
        self.write_dimension_data().await
    }

    pub(crate) async fn close_storage(&self) {
        let chunks: Vec<Vector2<i32>> = self
            .block_entities
            .iter()
            .map(|chunk_block_entities| *chunk_block_entities.key())
            .collect();
        for chunk_pos in chunks {
            self.save_block_entities(chunk_pos);
        }

        // Save block POIs to disk.
        let save_result = self
            .portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .save_all();
        if let Err(e) = save_result {
            error!("Failed to save POI: {e}");
        }

        self.level.shutdown().await;
    }

    // Java's radius 3 portal ticket keeps the central 3x3 entity-ticking for 300 ticks.
    const PORTAL_TICKET_TIMEOUT: i64 = 300;
    const PORTAL_TICKET_LEVEL: i8 =
        puffkin_world::chunk_system::ChunkLoading::get_level_from_simulation_distance(1);

    pub(crate) fn place_portal_ticket(&self, pos: BlockPos) {
        let center = pos.chunk_position();
        let expires = self
            .get_world_age()
            .saturating_add(Self::PORTAL_TICKET_TIMEOUT);
        let mut tickets = self
            .portal_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if tickets.insert(center, expires).is_none() {
            let mut loading = self
                .level
                .chunk_loading
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            loading.add_ticket(center, Self::PORTAL_TICKET_LEVEL);
            loading.send_change();
        }
    }

    fn portal_chunks(center: Vector2<i32>) -> impl Iterator<Item = Vector2<i32>> {
        puffkin_data::chunk_view_lut::get_chebyshev_square(1)
            .iter()
            .map(move |&(x, z)| center.add_raw(i32::from(x), i32::from(z)))
    }

    fn has_portal_ticket(&self, pos: Vector2<i32>) -> bool {
        let now = self.get_world_age();
        let tickets = self
            .portal_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::portal_chunks(pos)
            .any(|center| tickets.get(&center).is_some_and(|expires| *expires > now))
    }

    fn collect_portal_chunks(&self, active: &mut FxHashSet<Vector2<i32>>) {
        let now = self.get_world_age();
        self.portal_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|center, expires| {
                if now >= *expires {
                    let mut loading = self
                        .level
                        .chunk_loading
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    loading.remove_ticket(*center, Self::PORTAL_TICKET_LEVEL);
                    loading.send_change();
                    return false;
                }
                active.extend(Self::portal_chunks(*center));
                true
            });
    }

    pub(crate) fn queue_portal_teleport(
        &self,
        entity_id: i32,
        cause: TeleportCause,
        transition: portal::PortalDestination,
    ) {
        self.pending_portal_teleports.push(PendingPortalTeleport {
            entity_id,
            cause,
            transition,
        });
    }

    pub(crate) fn queue_pending_mount(&self, vehicle_id: i32, player_uuid: Uuid) {
        self.pending_mounts.push((vehicle_id, player_uuid));
    }

    fn drain_pending_portal_teleports(self: &Arc<Self>) {
        while let Some(pending) = self.pending_portal_teleports.pop() {
            let Some(entity_arc) = self.get_entity_by_id(pending.entity_id) else {
                continue;
            };
            let transition = match pending.transition {
                portal::PortalDestination::Ready(transition) => transition,
                portal::PortalDestination::Gateway(request, exit) => {
                    let entity = entity_arc.get_entity();
                    let accepted = entity
                        .portal_manager
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take_if(|portal| {
                            portal
                                .gateway_request
                                .as_ref()
                                .is_some_and(|active| Arc::ptr_eq(active, &request))
                        });
                    if accepted.is_none() {
                        continue;
                    }
                    if !entity_arc.can_use_portal() {
                        continue;
                    }
                    let Some(position) = exit.and_then(|prepared| prepared.resolve(self)) else {
                        continue;
                    };
                    let angle = (entity.entity_type == &EntityType::ENDER_PEARL).then_some(0.0);
                    portal::TeleportTransition::absolute(self.clone(), position, angle, angle)
                }
            };
            Entity::complete_portal_teleport(self, &entity_arc, pending.cause, transition);
        }
        while let Some((vehicle_id, player_uuid)) = self.pending_mounts.pop() {
            let Some(vehicle) = self.get_entity_by_id(vehicle_id) else {
                continue;
            };
            let Some(player) = self.get_player_by_uuid(player_uuid) else {
                continue;
            };
            if vehicle.get_entity().is_removed()
                || player.get_entity().is_removed()
                || player.get_entity().has_vehicle()
                || !Arc::ptr_eq(&vehicle.get_entity().world.load(), self)
                || !Arc::ptr_eq(&player.get_entity().world.load(), self)
            {
                continue;
            }
            let player_entity: Arc<dyn EntityBase> = player;
            vehicle
                .get_entity()
                .add_passenger_forced(vehicle.clone(), player_entity);
        }
    }

    /// Writes `entities` into the saved data of the chunks they are in. A live chunk is
    /// rebuilt from scratch, so `snapshot_chunks` lists the live chunks that must be rewritten
    /// even when nothing is left in them; a chunk that never went live keeps its records.
    async fn save_entities_by_chunk(
        &self,
        entities: &[Arc<dyn EntityBase>],
        snapshot_chunks: impl IntoIterator<Item = Vector2<i32>>,
        unloading: bool,
    ) {
        let mut groups: FxHashMap<Vector2<i32>, (bool, Vec<NbtCompound>)> = FxHashMap::default();
        for entity in entities {
            let base_entity = entity.get_entity();
            if base_entity.is_removed() || is_saved_as_passenger(entity.as_ref()) {
                continue;
            }
            let mut nbt = NbtCompound::new();
            entity.write_nbt(&mut nbt);
            groups
                .entry(base_entity.chunk_pos.load())
                .or_default()
                .1
                .push(nbt);
        }
        for pos in snapshot_chunks {
            groups.entry(pos).or_default().0 = true;
        }

        for (pos, (was_live, records)) in groups {
            let chunk = if records.is_empty() {
                let Some(chunk) = self.level.get_entity_chunk_sync(&pos) else {
                    continue;
                };
                chunk
            } else {
                self.level.get_entity_chunk(pos).await
            };
            let mut data = chunk
                .data
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let live = chunk.live.load(Relaxed);
            if !live && records.is_empty() {
                continue;
            }
            // Activation during the snapshot can publish entities absent from this list.
            merge_entity_records(&mut data, live && was_live, records);
            chunk.mark_dirty(true);
            if unloading {
                // The records are now authoritative, even while the chunk stays cached for I/O.
                chunk.live.store(false, Ordering::Release);
                self.level.queue_entity_tick_update(pos);
            }
        }
    }

    pub fn attach_level_hooks(self: &Arc<Self>) {
        let hook = Arc::downgrade(self) as Weak<dyn ChunkSaveHook>;
        self.level.chunk_save_hook.store(Arc::new(Some(hook)));
    }

    fn serialize_block_entity_nbt(&self, block_entity: &dyn BlockEntity) -> NbtCompound {
        // Clear dirty before reading live state so a concurrent mutation isn't lost.
        block_entity.clear_dirty();
        let mut nbt = NbtCompound::new();
        block_entity.write_internal(&mut nbt);
        if let Some(custom_data) = self
            .custom_block_entity_data
            .get(&block_entity.get_position())
            && !custom_data.is_empty()
        {
            nbt.put_compound("PuffkinCustomData", custom_data.clone());
        }
        nbt
    }

    fn write_block_entities_to_chunk(
        &self,
        chunk: &ChunkData,
        block_entities: &[impl AsRef<dyn BlockEntity>],
    ) {
        let chunk_pos = Vector2::new(chunk.x, chunk.z);
        loop {
            // Before the entities count as saved, or an unload in between would drop their changes.
            chunk.mark_dirty(true);
            let revision = chunk.block_entity_snapshot_revision.load(Ordering::Acquire);
            let mut serialized: Vec<_> = block_entities
                .iter()
                .map(|entity| {
                    let entity = entity.as_ref();
                    (
                        entity.get_position(),
                        entity,
                        self.serialize_block_entity_nbt(entity),
                    )
                })
                .collect();
            let mut pending = chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // NBT takes live entity locks. Retry outside the pending map lock if another
            // writer published a snapshot while we were reading the live state.
            if chunk.block_entity_snapshot_revision.load(Ordering::Relaxed) != revision {
                continue;
            }
            let Some(live) = self.block_entities.get(&chunk_pos) else {
                return;
            };
            serialized.retain(|(pos, entity, _)| {
                live.get(pos)
                    .is_some_and(|current| std::ptr::addr_eq(current.as_ref(), *entity))
            });
            if serialized.is_empty() {
                return;
            }
            pending.extend(serialized.into_iter().map(|(pos, _, nbt)| (pos, nbt)));
            chunk
                .block_entity_snapshot_revision
                .fetch_add(1, Ordering::Release);
            chunk.mark_dirty(true);
            break;
        }
    }

    /// Notes that live block entities of a chunk changed. Farms change thousands per tick, so
    /// they are only written when somebody needs the data: a save, or a player who gets the chunk.
    fn outdate_saved_block_entities(&self, chunk: &ChunkData) {
        self.outdated_block_entities
            .insert(Vector2::new(chunk.x, chunk.z), ());
        chunk.mark_dirty(true);
    }

    /// Writes the block entities of a chunk that changed since they were last written.
    /// Call this before a chunk packet is made, which only sees the saved data.
    pub fn refresh_saved_block_entities(&self, chunk: &ChunkData) {
        let chunk_pos = Vector2::new(chunk.x, chunk.z);
        // Held until they are written, so another player's packet waits for them.
        let Entry::Occupied(outdated) = self.outdated_block_entities.entry(chunk_pos) else {
            return;
        };
        let mut changed: Vec<Arc<dyn BlockEntity>> = self
            .block_entities
            .get(&chunk_pos)
            .map(|live| live.values().cloned().collect())
            .unwrap_or_default();
        let saved = chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        changed.retain(|entity| entity.is_dirty() || !saved.contains_key(&entity.get_position()));
        drop(saved);
        if !changed.is_empty() {
            self.write_block_entities_to_chunk(chunk, &changed);
        }
        outdated.remove();
    }

    pub fn sync_block_entities_to_chunk(&self, chunk: &ChunkData, remove_from_world: bool) {
        let chunk_pos = Vector2::new(chunk.x, chunk.z);
        let mut block_entities: Vec<Arc<dyn BlockEntity>> = {
            let Some(chunk_block_entities) = self.block_entities.get(&chunk_pos) else {
                return;
            };
            chunk_block_entities.values().cloned().collect()
        };
        if block_entities.is_empty() {
            return;
        }

        let needs_sync = chunk.is_dirty() || {
            let pending = chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            block_entities.iter().any(|be| {
                let pos = be.get_position();
                pending.get(&pos).is_none_or(|saved| {
                    be.has_unsaved_changes(saved) || {
                        let saved_custom_data = saved
                            .get_compound("PuffkinCustomData")
                            .or_else(|| saved.get_compound("BukkitValues"))
                            .filter(|data| !data.is_empty());
                        let custom_data = self.custom_block_entity_data.get(&pos);
                        custom_data.as_deref().filter(|data| !data.is_empty()) != saved_custom_data
                    }
                })
            })
        };
        if needs_sync {
            self.write_block_entities_to_chunk(chunk, &block_entities);
        }
        if remove_from_world {
            self.outdated_block_entities.remove(&chunk_pos);
            if let Some(mut live) = self.block_entities.get_mut(&chunk_pos) {
                // A clean unload also makes saved listeners eligible for promotion again.
                chunk
                    .block_entity_snapshot_revision
                    .fetch_add(1, Ordering::Release);
                block_entities.retain(|entity| {
                    let pos = entity.get_position();
                    if !live
                        .get(&pos)
                        .is_some_and(|current| Arc::ptr_eq(current, entity))
                    {
                        return false;
                    }
                    live.remove(&pos);
                    self.untrack_block_entity(chunk_pos, &pos, entity.as_ref());
                    true
                });
                drop(live);
                for entity in block_entities {
                    entity.set_removed(self);
                }
            }
            self.block_entities
                .remove_if(&chunk_pos, |_, entities| entities.is_empty());
        }
    }

    /// Serializes the live block entities of a chunk back into that chunk's block
    /// entity data. The live map is the source of truth while a chunk is loaded -
    /// `get_block_entity` takes the saved NBT out of the chunk when it wakes an
    /// entity up - so this has to run before the chunk is dropped, or everything
    /// the entity did since it was loaded is lost.
    fn save_block_entities(&self, chunk_pos: Vector2<i32>) {
        self.level.read_chunk_sync(&chunk_pos, |chunk| {
            self.sync_block_entities_to_chunk(chunk, false);
        });
    }

    /// Broadcasts an entity status update / event to all players tracking the specified entity,
    /// and to the entity itself if it is a player.
    /// Matching Vanilla's `ServerLevel.broadcastEntityEvent(entity, event)`.
    pub fn broadcast_entity_event(
        &self,
        entity: &Entity,
        java_status: EntityStatus,
        bedrock_status: ActorEventID,
    ) {
        let je_packet = CEntityStatus::new(entity.entity_id, java_status as i8);
        if bedrock_status == ActorEventID::None {
            self.send_to_tracking_players_and_self(entity, &je_packet);
        } else {
            let be_packet = SActorEvent {
                target_runtime_id: VarULong(entity.entity_id as u64),
                event_id: bedrock_status,
                data: VarInt(0),
                fire_at_position: None,
            };
            self.send_to_tracking_players_and_self_editioned(entity, &je_packet, &be_packet);
        }
    }

    /// Broadcasts a damage event to all players tracking the specified entity,
    /// and to the entity itself if it is a player.
    /// Matching Vanilla's `ServerLevel.broadcastDamageEvent(entity, source)`.
    pub fn broadcast_damage_event(
        &self,
        entity: &Entity,
        damage_type_id: i32,
        source_entity_id: Option<i32>,
        cause_entity_id: Option<i32>,
        position: Option<Vector3<f64>>,
    ) {
        let je_packet = CDamageEvent::new(
            entity.entity_id.into(),
            damage_type_id.into(),
            cause_entity_id.map(Into::into),
            source_entity_id.map(Into::into),
            position,
        );
        self.send_to_tracking_players_and_self(entity, &je_packet);
    }

    /// Sends an entity status update to all players tracking the specified entity.
    pub fn send_entity_status(
        &self,
        entity: &Entity,
        java_status: EntityStatus,
        bedrock_status: ActorEventID,
    ) {
        self.broadcast_entity_event(entity, java_status, bedrock_status);
    }

    pub fn send_remove_mob_effect(&self, entity: &Entity, effect_type: &'static StatusEffect) {
        let je_packet =
            CRemoveMobEffect::new(entity.entity_id.into(), VarInt(i32::from(effect_type.id)));

        let be_packet = puffkin_protocol::bedrock::client::CMobEffect {
            target_runtime_id: VarULong(entity.entity_id as u64),
            event_id: puffkin_protocol::bedrock::client::CMobEffect::EVENT_REMOVE,
            effect_id: VarInt(effect_type.to_bedrock_id()),
            effect_amplifier: VarInt(0),
            show_particles: false,
            effect_duration_ticks: VarInt(0),
            tick: VarULong(0),
            ambient: false,
        };
        self.send_to_tracking_players_and_self_editioned(entity, &je_packet, &be_packet);
    }

    // TODO: unused; use `effect::effect_update_packets` or remove it.
    pub fn send_add_mob_effect(&self, entity: &Entity, effect: &puffkin_data::potion::Effect) {
        let mut flags: i8 = 0;
        if effect.ambient {
            flags |= 0x01;
        }
        if effect.show_particles {
            flags |= 0x02;
        }
        if effect.show_icon {
            flags |= 0x04;
        }

        let je_packet = CUpdateMobEffect::new(
            VarInt(entity.entity_id),
            VarInt(i32::from(effect.effect_type.id)),
            VarInt(i32::from(effect.amplifier)),
            VarInt(effect.duration),
            flags,
        );

        let be_packet = puffkin_protocol::bedrock::client::CMobEffect {
            target_runtime_id: VarULong(entity.entity_id as u64),
            event_id: puffkin_protocol::bedrock::client::CMobEffect::EVENT_ADD,
            effect_id: VarInt(effect.effect_type.to_bedrock_id()),
            effect_amplifier: VarInt(i32::from(effect.amplifier)),
            show_particles: effect.show_particles,
            effect_duration_ticks: VarInt(effect.duration),
            tick: VarULong(0),
            ambient: effect.ambient,
        };

        self.send_to_tracking_players_and_self_editioned(entity, &je_packet, &be_packet);
    }

    pub fn send_to_tracking_players<P: ClientPacket + Sync>(&self, entity: &Entity, packet: &P) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_to_tracking_players(packet, self);
        }
    }

    pub fn send_to_tracking_players_bedrock<P: BClientPacket + Sync>(
        &self,
        entity: &Entity,
        packet: &P,
    ) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_to_tracking_players_bedrock(packet, self);
        }
    }

    /// Like [`Self::send_to_tracking_players_bedrock`] for items, which not all clients know.
    pub fn send_items_to_tracking_players_bedrock<P: BClientPacket + Sync>(
        &self,
        entity: &Entity,
        packet: impl Fn(KnownItems) -> P,
    ) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_items_to_tracking_players_bedrock(packet);
        }
    }

    pub fn send_to_tracking_players_editioned<J: ClientPacket + Sync, B: BClientPacket + Sync>(
        &self,
        entity: &Entity,
        je_packet: &J,
        be_packet: &B,
    ) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_to_tracking_players_editioned(je_packet, be_packet, self);
        }
    }

    pub fn send_to_tracking_players_and_self<P: ClientPacket + Sync>(
        &self,
        entity: &Entity,
        packet: &P,
    ) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_to_tracking_players_and_self(packet, self);
        }
    }

    pub fn send_to_tracking_players_and_self_editioned<
        J: ClientPacket + Sync,
        B: BClientPacket + Sync,
    >(
        &self,
        entity: &Entity,
        je_packet: &J,
        be_packet: &B,
    ) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_to_tracking_players_and_self_editioned(je_packet, be_packet, self);
        } else if let Some(player) = self.get_player_by_id(entity.entity_id) {
            player.try_enqueue_packet_editioned(je_packet, be_packet);
        }
    }

    pub fn send_to_tracking_players_filtered<P: ClientPacket + Sync, F: Fn(&Player) -> bool>(
        &self,
        entity: &Entity,
        packet: &P,
        filter: F,
    ) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_to_tracking_players_filtered(packet, self, filter);
        }
    }

    pub fn send_to_tracking_players_filtered_editioned<
        J: ClientPacket + Sync,
        B: BClientPacket + Sync,
        F: Fn(&Player) -> bool,
    >(
        &self,
        entity: &Entity,
        je_packet: &J,
        be_packet: &B,
        filter: F,
    ) {
        if let Some(tracked) = self.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.send_to_tracking_players_filtered_editioned(je_packet, be_packet, self, filter);
        }
    }

    #[must_use]
    pub fn is_tracked_by_any_player(&self, entity: &Entity) -> bool {
        self.entity_tracker
            .is_tracked_by_any_player(entity.entity_id)
    }

    pub fn set_difficulty(&self, difficulty: Difficulty) {
        self.level_info.rcu(|current_info| {
            let mut new_info = (**current_info).clone();
            new_info.difficulty = difficulty;
            new_info
        });
    }

    pub fn get_game_rule(&self, rule: &GameRule) -> GameRuleValue<i64, bool> {
        let level_info = self.level_info.load();
        match level_info.game_rules.get(rule) {
            GameRuleValue::Int(v) => GameRuleValue::Int(*v),
            GameRuleValue::Bool(v) => GameRuleValue::Bool(*v),
        }
    }

    /// Vanilla `ServerLevel.isAllowedToEnterPortal`.
    pub fn is_allowed_to_enter_portal(&self, to_world: &Self) -> bool {
        to_world.dimension != Dimension::THE_NETHER
            || self
                .level_info
                .load()
                .game_rules
                .allow_entering_nether_using_portals
    }

    /// Vanilla `GameRules.set`. Returns whether `value` was applied.
    pub fn set_game_rule(&self, rule: &GameRule, value: GameRuleValue<i64, bool>) -> bool {
        let current_info = self.level_info.load();
        if !current_info.is_game_rule_enabled(rule) {
            warn!("Tried to set invalid game rule '{rule}' to value '{value}'");
            return false;
        }
        let mut new_info = (**current_info).clone();
        let mut toggled = false;
        match (new_info.game_rules.get_mut(rule), value) {
            (GameRuleValue::Int(target), GameRuleValue::Int(val)) => {
                if rule
                    .int_bounds()
                    .is_some_and(|(min, max)| !(i64::from(min)..=i64::from(max)).contains(&val))
                {
                    warn!("Game rule {rule} value {val} is out of range");
                    return false;
                }
                *target = val;
            }
            (GameRuleValue::Bool(target), GameRuleValue::Bool(val)) => {
                toggled = *target != val;
                *target = val;
            }
            _ => return false,
        }
        self.level_info.store(Arc::new(new_info));
        if *rule == GameRule::AdvanceTime {
            let level_time = self
                .level_time
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            level_time.send_time(self);
        }
        // Worlds share their rules, so a caller that goes through all of them sends this once.
        if toggled {
            self.send_client_game_rule(rule);
        }
        true
    }

    /// Tells clients about a changed rule that they apply themselves, as vanilla
    /// `MinecraftServer.onGameRuleChanged` does.
    fn send_client_game_rule(&self, rule: &GameRule) {
        if !CLIENT_GAME_RULES.contains(rule) {
            return;
        }
        let Some(server) = self.server.upgrade() else {
            return;
        };
        for player in server.player_list() {
            if Arc::ptr_eq(&player.world().level_info, &self.level_info) {
                self.send_client_game_rule_to(&player, rule);
            }
        }
    }

    fn send_client_game_rule_to(&self, player: &Player, rule: &GameRule) {
        let enabled = matches!(self.get_game_rule(rule), GameRuleValue::Bool(true));
        let value = f32::from(u8::from(enabled));
        match rule {
            GameRule::ReducedDebugInfo => {
                let status = if enabled {
                    EntityStatus::ReducedDebugInfo
                } else {
                    EntityStatus::FullDebugInfo
                };
                player
                    .try_send_client_packet(&CEntityStatus::new(player.entity_id(), status as i8));
            }
            GameRule::ImmediateRespawn => player
                .try_send_client_packet(&CGameEvent::new(GameEvent::EnabledRespawnScreen, value)),
            GameRule::LimitedCrafting => {
                player.try_send_client_packet(&CGameEvent::new(GameEvent::LimitedCrafting, value));
            }
            _ => {}
        }
    }

    /// The rules that clients apply themselves, for one that did not get them with a login packet.
    pub(crate) fn send_client_game_rules(&self, player: &Player) {
        for rule in CLIENT_GAME_RULES {
            self.send_client_game_rule_to(player, &rule);
        }
    }

    /// Returns true from the end of packet handling through block events,
    /// matching vanilla `ServerLevel.isHandlingTick`.
    #[must_use]
    pub fn is_handling_tick(&self) -> bool {
        self.handling_tick.load(Ordering::Relaxed)
    }

    pub fn add_synced_block_event(&self, pos: BlockPos, block: &Block, r#type: u8, data: u8) {
        self.synced_block_event_queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(BlockEvent {
                pos,
                block: block.id,
                r#type,
                data,
            });
    }

    pub fn clear_synced_block_events_in_box(&self, min: &BlockPos, max: &BlockPos) {
        let mut events = self
            .synced_block_event_queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        events.retain(|event| {
            let pos = event.pos;
            pos.0.x < min.0.x
                || pos.0.x >= max.0.x
                || pos.0.y < min.0.y
                || pos.0.y >= max.0.y
                || pos.0.z < min.0.z
                || pos.0.z >= max.0.z
        });
    }

    /// Vanilla `ServerLevel.runBlockEvents`.
    pub fn flush_synced_block_events(self: &Arc<Self>) {
        self.run_block_events(false);
    }

    fn run_block_events(self: &Arc<Self>, in_extra_step: bool) {
        let active_chunks = self
            .active_chunks
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let _unloads = self.level.hold_unloads();
        let mut to_reschedule = Vec::new();
        // Events queued by an event run in this same pass. The lock is only held to pop, so
        // handlers can queue new events.
        loop {
            let Some(event) = self
                .synced_block_event_queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .pop_front()
            else {
                break;
            };
            let chunk_pos = event.pos.chunk_position();
            // Vanilla `shouldTickBlocksAt`: the same range as scheduled ticks.
            if !Level::in_block_ticking_range(chunk_pos, &active_chunks)
                || !self.level.is_chunk_loaded(&chunk_pos)
            {
                to_reschedule.push(event);
                continue;
            }
            let block = self.get_block(&event.pos);
            if block.id != event.block {
                continue;
            }
            let run = || {
                self.block_registry.on_synced_block_event(
                    block,
                    self,
                    &event.pos,
                    event.r#type,
                    event.data,
                )
            };
            let is_shown = if in_extra_step {
                self.run_extra_block_event(event.pos, run)
            } else {
                if self.show_arrived_blocks_near(event.pos) {
                    self.flush_block_updates();
                }
                run()
            };
            if !is_shown {
                continue;
            }
            // Vanilla sends it to players within 64 blocks of the block corner, not to every
            // chunk viewer.
            let origin = event.pos.0.to_f64();
            let players = self.players.load();
            Self::broadcast_editioned_to(
                &CBlockEvent::new(
                    event.pos,
                    event.r#type,
                    event.data,
                    VarInt(event.block.base().as_u16() as i32),
                ),
                &CBedrockBlockEvent {
                    block_position: event.pos,
                    event_type: event.r#type.into(),
                    event_value: event.data.into(),
                },
                players.iter().filter(|player| {
                    player
                        .get_entity()
                        .pos
                        .load()
                        .squared_distance_to_vec(&origin)
                        < BLOCK_EVENT_RANGE * BLOCK_EVENT_RANGE
                }),
            );
        }
        self.synced_block_event_queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(to_reschedule);
    }

    pub fn broadcast_java_clients<'a, P: ClientPacket>(
        packet: &P,
        recipients: impl Iterator<Item = &'a JavaClient>,
    ) {
        Self::broadcast_java(packet, recipients, true);
    }

    fn broadcast_tracked<'a, P: ClientPacket>(
        &self,
        packet: &P,
        players: impl Iterator<Item = &'a Arc<Player>>,
    ) {
        // All viewers belong to the same server. Check the live registry once per broadcast.
        let observe = self.server.upgrade().is_none_or(|server| {
            let id = P::to_id(CURRENT_MC_VERSION);
            (server.plugin_manager).wants_packet::<PacketSentEvent>(PacketEdition::Java, id)
        });
        Self::broadcast_java(
            packet,
            players.filter_map(|player| player.client.java()),
            observe,
        );
    }

    fn broadcast_java<'a, P: ClientPacket>(
        packet: &P,
        recipients: impl Iterator<Item = &'a JavaClient>,
        observe: bool,
    ) {
        let mut packet_data = None;
        for recipient in recipients {
            let data = match &packet_data {
                Some(data) => data,
                None => match JavaClient::encode_packet(packet) {
                    Ok(data) => packet_data.insert(data),
                    Err(puffkin_protocol::ser::WritingError::UnsupportedVersion(_)) => return,
                    Err(err) => {
                        error!(
                            "Failed to serialize packet {}: {}",
                            std::any::type_name::<P>(),
                            err
                        );
                        return;
                    }
                },
            };
            if observe {
                recipient.try_enqueue_packet(data.clone());
            } else {
                recipient.enqueue_tracked_broadcast(data);
            }
        }
    }

    pub(crate) fn broadcast_java_players<'a, P: ClientPacket>(
        packet: &P,
        players: impl Iterator<Item = &'a Arc<Player>>,
    ) {
        Self::broadcast_java_clients(
            packet,
            players.filter_map(|player| match player.client.as_ref() {
                ClientPlatform::Java(java_client) => Some(java_client),
                ClientPlatform::Bedrock(_) | ClientPlatform::SimulatedPlayer(_) => None,
            }),
        );
    }

    fn broadcast_bedrock_grouped<'a, P: BClientPacket>(
        packet: &P,
        recipients: impl Iterator<Item = &'a Arc<BedrockClient>>,
    ) {
        for recipient in recipients {
            match recipient.serialize_packet(packet) {
                Ok(packet_data) => recipient.try_enqueue_packet(packet_data),
                Err(err) => {
                    error!(
                        "Failed to serialize bedrock packet {}: {}",
                        std::any::type_name::<P>(),
                        err
                    );
                }
            }
        }
    }

    /// Broadcasts a packet to all connected players within the world.
    /// Please avoid this as we want to replace it with `broadcast_editioned`
    ///
    /// Sends the specified packet to every player currently logged in to the world.
    ///
    /// **Note:** This function acquires a lock on the `current_players` map, ensuring thread safety.
    pub fn broadcast_packet_all<P: ClientPacket>(&self, packet: &P) {
        let players = self.players.load();
        Self::broadcast_java_players(packet, players.iter());
    }

    pub fn broadcast_bedrock_all<P: BClientPacket>(&self, packet: &P) {
        let players = self.players.load();
        Self::broadcast_bedrock_grouped(
            packet,
            players.iter().filter_map(|p| match p.client.as_ref() {
                ClientPlatform::Bedrock(be) => Some(be),
                ClientPlatform::Java(_) | ClientPlatform::SimulatedPlayer(_) => None,
            }),
        );
    }

    pub fn broadcast_system_message(&self, message: &TextComponent, overlay: bool) {
        let je_packet = CSystemChatMessage::new(message, overlay);
        let be_packet =
            Self::component_to_bedrock_text(message, puffkin_util::translation::Locale::EnUs);
        self.broadcast_editioned(&je_packet, &be_packet);
    }

    pub(crate) fn component_to_bedrock_text(
        message: &TextComponent,
        locale: puffkin_util::translation::Locale,
    ) -> SText<'static> {
        match &*message.0.content {
            puffkin_util::text::TextContent::Translate {
                translate,
                bedrock_translate,
                with,
                ..
            } => {
                let key = bedrock_translate.as_deref().unwrap_or(translate.as_ref());
                if puffkin_util::translation::has_bedrock_translation(key) {
                    let parameters = with
                        .iter()
                        .map(puffkin_util::text::TextComponentBase::to_bedrock_string)
                        .collect();
                    SText::translation(message.0.to_bedrock_translation_message(key), parameters)
                } else {
                    SText::system_message(message.0.to_bedrock_legacy(locale))
                }
            }
            _ => SText::system_message(message.0.to_bedrock_legacy(locale)),
        }
    }

    pub fn broadcast_message(
        &self,
        message: &TextComponent,
        sender_name: &TextComponent,
        chat_type: u8,
        target_name: Option<&TextComponent>,
    ) {
        let be_packet = SText::new(message.clone().get_text(), sender_name.clone().get_text());
        let je_packet =
            CDisguisedChatMessage::new(message, (chat_type + 1).into(), sender_name, target_name);

        let players = self.players.load();
        let credits = self.players_in_credits.load();
        Self::broadcast_editioned_to(&je_packet, &be_packet, players.iter().chain(credits.iter()));
    }

    // This should replace broadcast_packet_all at some point
    pub fn broadcast_editioned<J: ClientPacket, B: BClientPacket>(
        &self,
        je_packet: &J,
        be_packet: &B,
    ) {
        Self::broadcast_editioned_to(je_packet, be_packet, self.players.load().iter());
    }

    pub(crate) fn broadcast_editioned_to<'a, J: ClientPacket, B: BClientPacket>(
        je_packet: &J,
        be_packet: &B,
        players: impl Iterator<Item = &'a Arc<Player>> + Clone,
    ) {
        Self::broadcast_java_players(je_packet, players.clone());
        Self::broadcast_bedrock_grouped(
            be_packet,
            players.filter_map(|player| player.client.bedrock()),
        );
    }

    pub fn broadcast_chat_message(
        &self,
        message: &crate::net::chat::PlayerChatMessage,
        is_filtered: impl Fn(&Player) -> bool,
        sender_player: Option<&Arc<Player>>,
        chat_type: VarInt,
        sender_name: &TextComponent,
        target_name: Option<&TextComponent>,
    ) {
        let players = self.players.load();
        let credits = self.players_in_credits.load();
        Self::send_chat_message_to(
            players.iter().chain(credits.iter()),
            message,
            is_filtered,
            sender_player,
            chat_type,
            sender_name,
            target_name,
        );
    }

    pub(crate) fn send_chat_message_to<'a>(
        players: impl Iterator<Item = &'a Arc<Player>>,
        message: &crate::net::chat::PlayerChatMessage,
        is_filtered: impl Fn(&Player) -> bool,
        sender_player: Option<&Arc<Player>>,
        chat_type: VarInt,
        sender_name: &TextComponent,
        target_name: Option<&TextComponent>,
    ) {
        let tracked = crate::net::chat::OutgoingChatMessage::create(message.clone());
        let mut was_fully_filtered = false;

        for player in players {
            let filtered = is_filtered(player);
            tracked.send_to_player(player, filtered, chat_type, sender_name, target_name);
            was_fully_filtered |= filtered && message.is_fully_filtered();
        }

        if was_fully_filtered && let Some(sender) = sender_player {
            let filter_notice =
                TextComponent::translate(puffkin_data::translation::java::CHAT_FILTERED_FULL, [])
                    .color_named(puffkin_util::text::color::NamedColor::Red)
                    .italic();
            sender.send_system_message(&filter_notice);
        }
    }

    pub fn broadcast_secure_player_chat(
        &self,
        sender: &Arc<Player>,
        chat_message: &SChatMessage<'_>,
        decorated_message: &TextComponent,
    ) {
        let messages_sent: i32 = sender
            .chat_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .messages_sent;
        let sender_last_seen = {
            let cache = sender
                .signature_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.last_seen.as_ref().to_vec()
        };

        let link = crate::net::chat::SignedMessageLink::new(
            messages_sent,
            sender.gameprofile.id,
            Uuid::nil(),
        );
        let signed_body = crate::net::chat::SignedMessageBody::new(
            chat_message.message.to_string(),
            chat_message.timestamp,
            chat_message.salt,
            sender_last_seen,
        );
        let player_chat_msg = crate::net::chat::PlayerChatMessage::new(
            link,
            chat_message.signature.map(std::convert::Into::into),
            signed_body,
            Some(decorated_message.clone()),
            crate::net::chat::FilterMask::PassThrough,
        );

        let sender_name = TextComponent::empty();
        if let Some(server) = self.server.upgrade() {
            server.broadcast_chat_message(
                &player_chat_msg,
                Player::is_text_filtering_enabled,
                Some(sender),
                (RAW + 1).into(),
                &sender_name,
                None,
            );
        } else {
            self.broadcast_chat_message(
                &player_chat_msg,
                Player::is_text_filtering_enabled,
                Some(sender),
                (RAW + 1).into(),
                &sender_name,
                None,
            );
        }

        sender
            .chat_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .messages_sent += 1;
    }

    pub fn broadcast_packet_except_editioned<J: ClientPacket, B: BClientPacket>(
        &self,
        except: &[uuid::Uuid],
        je_packet: &J,
        be_packet: &B,
    ) {
        let players = self.players.load();
        Self::broadcast_java_players(
            je_packet,
            players
                .iter()
                .filter(|p| !except.contains(&p.gameprofile.id)),
        );
        Self::broadcast_bedrock_grouped(
            be_packet,
            players.iter().filter_map(|p| {
                if except.contains(&p.gameprofile.id) {
                    return None;
                }
                match p.client.as_ref() {
                    ClientPlatform::Bedrock(be_client) => Some(be_client),
                    ClientPlatform::Java(_) | ClientPlatform::SimulatedPlayer(_) => None,
                }
            }),
        );
    }

    /// Broadcasts the skin layers of a player, encoding the metadata for each Java client's own
    /// protocol version since the tracked data index differs between versions.
    fn broadcast_skin_parts<B: BClientPacket>(
        &self,
        except: &[uuid::Uuid],
        entity_id: i32,
        skin_parts: u8,
        be_packet: &B,
    ) {
        let players = self.players.load();
        let mut java_recipients = Vec::new();
        let mut bedrock_recipients = Vec::new();

        for p in players.iter() {
            if except.contains(&p.gameprofile.id) {
                continue;
            }
            match p.client.as_ref() {
                ClientPlatform::Java(java_client) => java_recipients.push(java_client),
                ClientPlatform::Bedrock(be_client) => bedrock_recipients.push(be_client),
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }

        if !java_recipients.is_empty() {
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
            let packet = CSetEntityMetadata::new(entity_id.into(), buf.into());
            Self::broadcast_java_clients(&packet, java_recipients.into_iter());
        }

        Self::broadcast_bedrock_grouped(be_packet, bedrock_recipients.into_iter());
    }

    /// Broadcasts a packet to all connected players within the world, excluding the specified players.
    ///
    /// Sends the specified packet to every player currently logged in to the world, excluding the players listed in the `except` parameter.
    ///
    /// **Note:** This function acquires a lock on the `current_players` map, ensuring thread safety.
    pub fn broadcast_packet_except<P: ClientPacket>(&self, except: &[uuid::Uuid], packet: &P) {
        let players = self.players.load();
        Self::broadcast_java_players(
            packet,
            players
                .iter()
                .filter(|candidate| !except.contains(&candidate.gameprofile.id)),
        );
    }

    pub fn spawn_particle(
        &self,
        position: Vector3<f64>,
        offset: Vector3<f32>,
        max_speed: f32,
        particle_count: i32,
        particle: Particle,
    ) {
        for player in self.players.load().iter() {
            player.spawn_particle(position, offset, max_speed, particle_count, particle);
        }
    }

    /// Spawns `minecraft:block` particles textured like the given block state.
    pub fn spawn_block_particle(
        &self,
        position: Vector3<f64>,
        offset: Vector3<f32>,
        max_speed: f32,
        particle_count: i32,
        state_id: u16,
    ) {
        let state = BlockStateId::from_raw(state_id).unwrap_or(BlockStateId::AIR);
        let Some((particle, data)) = particle_of(state, Particle::Block) else {
            return;
        };
        let packet = CParticle::new(
            false,
            false,
            position,
            offset,
            max_speed,
            particle_count,
            VarInt(particle.to_id() as i32),
            &data,
        );
        self.broadcast_packet_all(&packet);
    }

    pub fn spawn_block_crumble(
        &self,
        position: Vector3<f64>,
        offset: Vector3<f32>,
        particle_count: i32,
        state: BlockStateId,
    ) {
        let Some((particle, data)) = particle_of(state, Particle::BlockCrumble) else {
            return;
        };
        let packet = CParticle::new(
            false,
            false,
            position,
            offset,
            0.0,
            particle_count,
            VarInt(particle.to_id() as i32),
            &data,
        );
        self.broadcast_particle_in_range(&packet);
    }

    pub fn spawn_trail_particle(
        &self,
        position: Vector3<f64>,
        target: Vector3<f64>,
        color: i32,
        duration: i32,
        force: bool,
    ) {
        let mut data = Vec::with_capacity(33);
        data.extend_from_slice(&target.x.to_be_bytes());
        data.extend_from_slice(&target.y.to_be_bytes());
        data.extend_from_slice(&target.z.to_be_bytes());
        data.extend_from_slice(&color.to_be_bytes());
        if VarInt(duration).encode(&mut data).is_err() {
            return;
        }
        let packet = CParticle::new(
            force,
            force,
            position,
            Vector3::new(0.0, 0.0, 0.0),
            0.0,
            1,
            VarInt(Particle::Trail.to_id() as i32),
            &data,
        );
        self.broadcast_particle_in_range(&packet);
    }

    pub fn broadcast_particle_in_range(&self, packet: &CParticle<'_>) {
        let radius: f64 = if packet.force_spawn { 512.0 } else { 32.0 };
        let players = self.players.load();
        Self::broadcast_java_players(
            packet,
            players.iter().filter(|player| {
                player
                    .get_entity()
                    .block_pos
                    .load()
                    .to_centered_f64()
                    .squared_distance_to_vec(&packet.position)
                    < radius.powi(2)
            }),
        );
    }

    /// Spawns `minecraft:item` particles textured like `stack`.
    pub fn spawn_item_particle(
        &self,
        position: Vector3<f64>,
        offset: Vector3<f32>,
        max_speed: f32,
        particle_count: i32,
        stack: &ItemStack,
    ) {
        let mut data = Vec::new();
        if ItemStackSerializer::from(stack.clone())
            .write_template_with_version(&mut data, &CURRENT_MC_VERSION)
            .is_err()
        {
            return;
        }
        let packet = CParticle::new(
            false,
            false,
            position,
            offset,
            max_speed,
            particle_count,
            (puffkin_data::particle::Particle::Item.to_id() as i32).into(),
            &data,
        );
        self.broadcast_packet_all(&packet);
    }

    pub fn play_sound(&self, sound: Sound, category: SoundCategory, position: &Vector3<f64>) {
        self.play_sound_raw(sound as u16, category, position, 1.0, 1.0);
    }

    pub fn play_sound_event(
        &self,
        sound: &puffkin_data::data_component_impl::IdOr<
            puffkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
    ) {
        self.play_sound_event_fine(sound, category, position, 1.0, 1.0);
    }

    pub fn play_sound_event_fine(
        &self,
        sound: &puffkin_data::data_component_impl::IdOr<
            puffkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rng().random::<i64>();
        self.play_sound_event_with_seed(sound, category, position, volume, pitch, seed);
    }

    pub fn play_sound_event_with_seed(
        &self,
        sound: &puffkin_data::data_component_impl::IdOr<
            puffkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) {
        let packet = CSoundEffect::new(
            data_to_proto_sound(sound),
            category,
            position,
            volume,
            pitch,
            seed,
        );
        self.broadcast_packet_all(&packet);
    }

    pub fn play_sound_event_expect(
        &self,
        player: &Player,
        sound: &puffkin_data::data_component_impl::IdOr<
            puffkin_data::data_component_impl::SoundEvent,
        >,
        category: SoundCategory,
        position: &Vector3<f64>,
    ) {
        let seed = rng().random::<i64>();
        let packet = CSoundEffect::new(
            data_to_proto_sound(sound),
            category,
            position,
            1.0,
            1.0,
            seed,
        );
        self.broadcast_packet_except(&[player.gameprofile.id], &packet);
    }

    pub fn play_sound_fine(
        &self,
        sound: Sound,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        self.play_sound_raw(sound as u16, category, position, volume, pitch);
    }

    /// Plays a custom sound event by identifier for all players in range.
    pub fn play_custom_sound(
        &self,
        sound_name: &str,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rand::random::<i64>();
        let packet = CSoundEffect::new(
            puffkin_protocol::IdOr::Value(puffkin_protocol::SoundEvent {
                sound_name: sound_name.into(),
                range: None,
            }),
            category,
            position,
            volume,
            pitch,
            seed,
        );
        self.broadcast_sound(&packet, position, volume);
    }

    /// Spawns a cluster of particles in the world for all players in range.
    pub fn spawn_particles(
        &self,
        particle: puffkin_data::particle::Particle,
        pos: Vector3<f64>,
        count: u32,
        offset: Vector3<f32>,
        max_speed: f32,
    ) {
        // The client disconnects when options are missing.
        let Some(options) = particle.default_options() else {
            debug!("Skipped {} particles without options", particle.to_name());
            return;
        };
        let packet = CParticle::new(
            false,
            false,
            pos,
            offset,
            max_speed,
            count as i32,
            (particle.to_id() as i32).into(),
            options,
        );
        self.broadcast_packet_all(&packet);
    }

    /// Plays a Bedrock level sound for players close enough to hear it.
    pub fn play_bedrock_level_sound(
        &self,
        sound_id: &str,
        position: &Vector3<f64>,
        extra_data: i32,
    ) {
        self.broadcast_bedrock_level_sound(sound_id, position, |_| extra_data, "");
    }

    /// Plays a Bedrock level sound that the client resolves from the sounds of a block.
    pub fn play_bedrock_block_sound(
        &self,
        sound_id: &str,
        position: &Vector3<f64>,
        state: BlockStateId,
    ) {
        let data = |client: &BedrockClient| {
            let id = client.known_blocks().network_id(state);
            id.cast_signed()
        };
        self.broadcast_bedrock_level_sound(sound_id, position, data, "");
    }

    /// Plays a Bedrock level sound that the client resolves from the actor's sound definitions.
    pub fn play_bedrock_actor_sound(
        &self,
        sound_id: &str,
        position: &Vector3<f64>,
        actor_identifier: &str,
    ) {
        self.broadcast_bedrock_level_sound(sound_id, position, |_| -1, actor_identifier);
    }

    fn broadcast_bedrock_level_sound(
        &self,
        sound_id: &str,
        position: &Vector3<f64>,
        extra_data: impl Fn(&BedrockClient) -> i32,
        actor_identifier: &str,
    ) {
        let mut packet = CLevelSoundEvent {
            sound_event: sound_id.to_string(),
            position: Vector3::new(position.x as f32, position.y as f32, position.z as f32),
            data: VarInt(0),
            actor_identifier: actor_identifier.to_string(),
            is_baby: false,
            is_global: false,
            actor_unique_id: 0,
            fire_at_position: None,
        };
        let chunk_pos = BlockPos::floored_v(*position).chunk_position();

        for player in self.players.load().iter() {
            if is_within_chebyshev_distance(chunk_pos, player.get_entity().chunk_pos.load(), 1)
                && let ClientPlatform::Bedrock(client) = player.client.as_ref()
            {
                packet.data = VarInt(extra_data(client));
                if let Ok(data) = client.serialize_packet(&packet) {
                    client.try_enqueue_packet(data);
                }
            }
        }
    }

    pub fn play_sound_expect(
        &self,
        player: &Player,
        sound: Sound,
        category: SoundCategory,
        position: &Vector3<f64>,
    ) {
        self.play_sound_raw_expect(player, sound as u16, category, position, 1.0, 1.0);
    }

    pub fn play_sound_raw(
        &self,
        sound_id: u16,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rand::rng().random::<i64>();
        self.play_sound_raw_with_seed(sound_id, category, position, volume, pitch, seed);
    }

    pub fn play_sound_raw_with_seed(
        &self,
        sound_id: u16,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
        seed: i64,
    ) {
        if !self
            .extra_steps
            .may_play(sound_id, BlockPos::floored_v(*position))
        {
            return;
        }
        let packet = CSoundEffect::new(IdOr::Id(sound_id), category, position, volume, pitch, seed);
        self.broadcast_sound(&packet, position, volume);
    }

    /// Sends a sound to the players who can hear it.
    fn broadcast_sound(&self, packet: &CSoundEffect, position: &Vector3<f64>, volume: f32) {
        // Calculate the number of chunks the sound can be heard from based on its volume.
        let audible_chunks = f64::from(volume.max(1.0)).ceil() as i32;
        let chunk_pos = BlockPos::floored_v(*position).chunk_position();

        let players = self.players.load();
        let recipients = players.iter().filter(|p| {
            let center = p.get_entity().chunk_pos.load();
            // If the sound reaches their chunk, send it!
            is_within_chebyshev_distance(chunk_pos, center, audible_chunks)
        });

        Self::broadcast_java_players(packet, recipients);
    }

    pub fn play_sound_raw_expect(
        &self,
        player: &Player,
        sound_id: u16,
        category: SoundCategory,
        position: &Vector3<f64>,
        volume: f32,
        pitch: f32,
    ) {
        let seed = rand::rng().random::<i64>();
        let packet = CSoundEffect::new(IdOr::Id(sound_id), category, position, volume, pitch, seed);

        let audible_chunks = f64::from(volume.max(1.0)).ceil() as i32;
        let chunk_pos = BlockPos::floored_v(*position).chunk_position();

        let players = self.players.load();
        let recipients = players.iter().filter(|p| {
            // Skip the expected player
            if p.gameprofile.id == player.gameprofile.id {
                return false;
            }

            let center = p.get_entity().chunk_pos.load();
            is_within_chebyshev_distance(chunk_pos, center, audible_chunks)
        });

        Self::broadcast_java_players(&packet, recipients);
    }

    pub fn play_block_toggle_sound(&self, sound: Sound, position: BlockPos) {
        let sample = self.random().next_f32();
        self.play_sound_fine(
            sound,
            SoundCategory::Blocks,
            &position.to_centered_f64(),
            1.0,
            sample * 0.1 + 0.9,
        );
    }

    pub fn play_block_sound(&self, sound: Sound, category: SoundCategory, position: BlockPos) {
        let new_vec = Vector3::new(
            f64::from(position.0.x) + 0.5,
            f64::from(position.0.y) + 0.5,
            f64::from(position.0.z) + 0.5,
        );
        self.play_sound(sound, category, &new_vec);
    }

    pub fn play_block_sound_expect(
        &self,
        player: &Player,
        sound: Sound,
        category: SoundCategory,
        position: BlockPos,
    ) {
        let new_vec = Vector3::new(
            f64::from(position.0.x) + 0.5,
            f64::from(position.0.y) + 0.5,
            f64::from(position.0.z) + 0.5,
        );
        self.play_sound_expect(player, sound, category, &new_vec);
    }

    pub fn tickable_entities<'a>(
        &self,
        entities: &'a [Arc<dyn EntityBase>],
        active_chunks: &FxHashSet<Vector2<i32>>,
    ) -> Vec<&'a Arc<dyn EntityBase>> {
        let tag = Tag::current();
        entities
            .par_iter()
            // Every part makes its own list first.
            .with_min_len(256)
            .filter(|entity| {
                let _scope = tag.enter();
                let base = entity.get_entity();
                let chunk = base.chunk_pos.load();
                if active_chunks.contains(&chunk) && self.level.is_chunk_loaded(&chunk) {
                    return true;
                }

                if let Some(mob) = entity.get_mob()
                    && Arc::ptr_eq(&base.world.load().level, &self.level)
                {
                    mob.release_chunk_tickets();
                }
                false
            })
            .collect()
    }

    /// The block entities to tick: all in `active_chunks`, and the moving blocks in the ring
    /// around them, where block events already start pistons. None tick outside the world border.
    // TODO: vanilla also ticks other block entities in the ring.
    pub fn block_entities_to_tick(
        self: &Arc<Self>,
        active_chunks: &FxHashSet<Vector2<i32>>,
    ) -> Vec<Arc<dyn BlockEntity>> {
        let mut block_entities =
            Self::active_block_entities(&self.ticking_block_entities, active_chunks, |entity| {
                entity.has_work()
            });
        let in_ring = |chunk| {
            !active_chunks.contains(&chunk) && Level::in_block_ticking_range(chunk, active_chunks)
        };
        block_entities.extend(self.live_moving_blocks(in_ring));
        self.retain_tickable(&mut block_entities);
        block_entities
    }

    fn live_moving_blocks(
        &self,
        in_chunk: impl Fn(Vector2<i32>) -> bool,
    ) -> impl Iterator<Item = Arc<dyn BlockEntity>> {
        self.moving_blocks
            .in_chunks(in_chunk)
            .into_iter()
            .filter_map(|pos| self.get_live_block_entity(&pos))
    }

    fn retain_tickable(self: &Arc<Self>, block_entities: &mut Vec<Arc<dyn BlockEntity>>) {
        let border = self
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        block_entities.retain(|entity| {
            let pos = entity.get_position().0;
            border.contains(f64::from(pos.x), f64::from(pos.z))
        });
        drop(border);
        // Moving pistons must see saved entities before their first collision pass.
        if !self.moving_blocks.is_empty() {
            block_entities.retain(|entity| {
                if !MovingBlocks::is_moving_block(entity.as_ref()) {
                    return true;
                }
                let chunk = entity.get_position().chunk_position();
                if self.level.are_entities_loaded(chunk) {
                    return true;
                }
                self.request_entity_chunk(chunk);
                false
            });
        }
    }

    /// Handles what the clients of all players sent, for most of them in parallel.
    ///
    /// Players with an open container come last and one after the other. A click reads a slot before
    /// it changes it, so two players could take the same items out of a chest otherwise.
    pub(crate) fn process_inbound_packets(&self, players: &[Arc<Player>]) {
        let is_parallel = !self.random.is_in_order();
        self.random.for_each(players, |player| {
            player.process_inbound_packets(is_parallel);
        });
        if is_parallel {
            for player in players.iter().filter(|player| player.has_open_container()) {
                player.handle_inbound_packets(false);
            }
        }
        for player in self.players_in_credits.load().iter() {
            player.process_inbound_packets(false);
        }
    }

    #[expect(clippy::too_many_lines)]
    pub fn tick(self: &Arc<Self>, server: &Arc<Server>) {
        let start = std::time::Instant::now();
        let mut phase = scope::time(self.profiler_id, Phase::Environment);

        self.flush_block_updates();
        // Scan newly loaded chunks for POIs before the packets, so `/locate poi` finds them.
        self.process_poi_chunks();
        self.free_abandoned_beds();
        // Vanilla `processPacketsAndTick` handles every player's queued packets before the level
        // tick advances time and runs scheduled ticks, and so before any player ticks.
        phase.switch(Phase::Packets);
        let t_packets = std::time::Instant::now();
        self.process_inbound_packets(&self.players.load());
        let packet_elapsed = t_packets.elapsed();
        phase.switch(Phase::Environment);
        self.level.set_fast_machines(self.has_fast_machines());
        // Vanilla `ServerLevel.tick` is handling the tick from its start through `runBlockEvents`.
        self.handling_tick.store(true, Ordering::Relaxed);
        self.update_active_chunks();
        self.tick_environment();
        // Vanilla `ThreadedLevelLightEngine` drains on the light thread between ticks, so
        // random ticks and precipitation read light from the last tick's changes. One
        // tick-thread slice here; leftover lighting can lag a few ticks behind the blocks.
        phase.switch(Phase::Lighting);
        self.level.light_engine.drain_queued(&self.level);
        drop(phase);
        let t_chunks = std::time::Instant::now();
        self.tick_chunks();
        let chunk_elapsed = t_chunks.elapsed();
        let mut phase = scope::time(self.profiler_id, Phase::ScheduledTicks);
        // After player packets and scheduled ticks, before entities, like vanilla: a block
        // placed by a packet is already there when an event queued last tick runs.
        let age = self.get_world_age();
        self.show_arrived_blocks(|_, until| until <= age);
        self.flush_block_updates();
        self.flush_synced_block_events();
        self.handling_tick.store(false, Ordering::Relaxed);

        let players = self.players.load();
        let player_count = players.len();

        phase.switch(Phase::Players);
        let t_players = std::time::Instant::now();
        self.random.for_each(&players, |player| player.tick());
        let mut player_elapsed = t_players.elapsed();

        phase.switch(Phase::Entities);
        let tag = Tag::current();
        let entities_to_tick = self.entities.load();
        let entity_count = entities_to_tick.len();
        let active_chunks = self
            .active_chunks
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let t_entities = std::time::Instant::now();
        let tickable = self.tickable_entities(&entities_to_tick, &active_chunks);

        let despawns_in_peaceful = |entity: &dyn EntityBase| {
            !entity.get_entity().entity_type.allowed_in_peaceful && entity.get_mob().is_some()
        };
        let needs_ordered_entity_ticks = self.random.is_in_order() || {
            let info = self.level_info.load();
            tickable.iter().any(|entity| {
                let base = entity.get_entity();
                // Command block minecarts can do anything during their turn.
                (info.game_rules.command_blocks_work
                    && base.entity_type == &EntityType::COMMAND_BLOCK_MINECART)
                    || (info.difficulty == Difficulty::Peaceful
                        && despawns_in_peaceful(entity.as_ref()))
            })
        };
        // Discarding a mob can dismount riders and release a leash at a saved position.
        // Entities that can affect each other tick in list order, the others in parallel.
        let graph = if needs_ordered_entity_ticks {
            None
        } else {
            self.plan_entity_ticks(
                &server.plugin_manager,
                &server.advanced_config.world.entity_islands,
                &entities_to_tick,
                &tickable,
                &players,
            )
        };
        let first_order = self.level.reserve_entity_tick_orders(tickable.len());
        let set_turn_order = |index: usize| {
            order::set_entity_order(Some(first_order + index as u64 * order::ORDERS_PER_ENTITY));
        };

        let discard_peaceful_mob = |index: usize| {
            // Use the mob's original turn order for spawns and scheduled block or fluid ticks.
            let entity = tickable[index];
            set_turn_order(index);
            if self.discard_entity(entity.as_ref()) {
                let base = entity.get_entity();
                // Java advances the tick count and handles the leash after discarding the mob.
                base.tick_count.fetch_add(1, Relaxed);
                base.tick_leash(entity.as_ref());
                // Release the holder even when a plugin vetoes the lead drop.
                base.remove_leash();
            }
        };
        let should_discard = |index: usize| {
            despawns_in_peaceful(tickable[index].as_ref())
                && self.level_info.load().difficulty == Difficulty::Peaceful
        };
        let ticking = std::sync::OnceLock::new();
        let take_turn = |index: usize| {
            let entity = tickable[index];
            let base = entity.get_entity();
            // Vanilla still checks despawn at the rider's own slot. Its gameplay
            // tick happens when its vehicle reaches the passenger tree.
            if base.get_vehicle().is_some_and(|vehicle| {
                // A plugin can mount an entity on a player. A root player runs in
                // the player phase, so its passenger still needs a list turn.
                let vehicle_can_tick_passengers =
                    vehicle.get_player().is_none() || vehicle.is_passenger();
                let vehicle = vehicle.get_entity();
                vehicle_can_tick_passengers
                    && !vehicle.is_removed()
                    && vehicle.has_passenger(base.entity_id)
            }) {
                return;
            }
            set_turn_order(index);
            tick_entity(entity.as_ref(), server);
            if !base.is_removed() && base.has_passengers() {
                let ticking = ticking.get_or_init(|| {
                    tickable
                        .iter()
                        .map(|entity| entity.get_entity().entity_id)
                        .collect()
                });
                tick_passengers(entity.as_ref(), ticking, server);
            }
            order::set_entity_order(None);
        };
        if let Some(graph) = graph {
            // A late switch to Peaceful can require removals with unbounded effects.
            // Skip the mob's turn. Other entities can still find, damage, or kill it
            // before the serial discard runs.
            let deferred = std::sync::Mutex::new(Vec::new());
            let postponed = self.random.in_parallel(|| {
                graph.run(&|| self.level.hold_unloads(), &|index| {
                    if tickable[index].get_entity().is_removed() {
                        return;
                    }
                    let _scope = tag.enter();
                    if should_discard(index) {
                        deferred
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push(index);
                    } else {
                        take_turn(index);
                    }
                })
            });
            for (index, action) in postponed {
                set_turn_order(index);
                action();
            }
            let mut deferred = deferred
                .into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            deferred.sort_unstable();
            for index in deferred {
                discard_peaceful_mob(index);
            }
            order::set_entity_order(None);
        } else {
            let _unloads = self.level.hold_unloads();
            for (index, entity) in tickable.iter().enumerate() {
                if entity.get_entity().is_removed() {
                    continue;
                }
                if should_discard(index) {
                    discard_peaceful_mob(index);
                    order::set_entity_order(None);
                } else {
                    take_turn(index);
                }
            }
        }
        self.order_tick_spawns();
        let entity_elapsed = t_entities.elapsed();

        phase.switch(Phase::BlockEntities);
        let ticking_block_entities = self.block_entities_to_tick(&active_chunks);
        let block_entity_count = ticking_block_entities.len();

        let t_be = std::time::Instant::now();
        self.tick_block_entities(&ticking_block_entities);
        self.tick_containers_on_entities(&active_chunks);
        if self.level.chunk_save_hook.load().is_none() {
            self.attach_level_hooks();
        }
        let block_entity_elapsed = t_be.elapsed();

        phase.switch(Phase::EntityTracking);
        for player in players.iter() {
            player.send_velocity_changes();
        }
        if server.tick_rate_manager.runs_normally() {
            self.walkers.tick(self);
        }
        self.entity_tracker.move_shown_riders(self);
        self.entity_tracker.update_all(self);
        self.waypoints.tick(self);

        // Vanilla ticks the connections after the worlds.
        phase.switch(Phase::Players);
        let t_players = std::time::Instant::now();
        self.random
            .for_each(&players, |player| player.do_tick(server));
        self.encoded_chunk_cache.end_tick();
        // Vanilla `ServerPlayer.pushEntities`: one player after another, not while frozen
        if server.tick_rate_manager.runs_normally() {
            for player in players.iter() {
                player.push_entities();
            }
        }
        // One player after another, like vanilla.
        for player in players.iter() {
            touch_entities(self, player);
        }
        player_elapsed += t_players.elapsed();

        self.drain_pending_portal_teleports();

        phase.switch(Phase::ChunkSending);

        self.level
            .chunk_loading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send_change();

        if let Some(ref fight_mutex) = self.dragon_fight {
            phase.switch(Phase::Entities);
            dragon_fight::DragonFight::tick(fight_mutex, self);
        }
        drop(phase);

        let total_elapsed = start.elapsed();
        if total_elapsed.as_millis() > 50 {
            debug!(
                "Slow Tick [{}ms]: Packets: {:?} | Chunks: {:?} | Players({}): {:?} | Entities({}): {:?} | Block Entities({}): {:?}",
                total_elapsed.as_millis(),
                packet_elapsed,
                chunk_elapsed,
                player_count,
                player_elapsed,
                entity_count,
                entity_elapsed,
                block_entity_count,
                block_entity_elapsed,
            );
        }
    }

    /// Ticks these block entities, and lets comparators see what changed.
    fn tick_block_entities(self: &Arc<Self>, ticking_block_entities: &[Arc<dyn BlockEntity>]) {
        // Snapshots keep chunk entries contiguous. Splitting a chunk across workers
        // would race inventory transfers even when iteration order is stable.
        let same_chunk = |a: &Arc<dyn BlockEntity>, b: &Arc<dyn BlockEntity>| {
            a.get_position().chunk_position() == b.get_position().chunk_position()
        };
        let tick_batch = |batch: &[Arc<dyn BlockEntity>]| {
            let _unloads = self.level.hold_unloads();
            for be in batch {
                if be.game_event_listener().is_none() && !MovingBlocks::is_moving_block(be.as_ref())
                {
                    self.tick_block_entity(be);
                }
            }
        };
        let has_moving_blocks = !self.moving_blocks.is_empty();
        let batches: Vec<_> = ticking_block_entities.chunk_by(same_chunk).collect();
        self.random.for_each(&batches, |batch| tick_batch(batch));
        let unloads = self.level.hold_unloads();
        if has_moving_blocks {
            // Moving blocks push entities, so they tick one at a time like vanilla.
            let moving_blocks = ticking_block_entities
                .iter()
                .filter(|be| MovingBlocks::is_moving_block(be.as_ref()));
            self.moving_blocks.tick(self, moving_blocks.collect());
        }
        for be in ticking_block_entities {
            if be.game_event_listener().is_some() {
                self.tick_block_entity(be);
            }
        }
        drop(unloads);
        // Drained after all ticks, so changes (hopper -> chest) land in the same tick.
        self.flush_block_entities();
    }

    fn tick_block_entity(self: &Arc<Self>, block_entity: &Arc<dyn BlockEntity>) {
        cost::measure(
            CostKind::BlockEntity,
            block_entity.resource_location(),
            || profiled_chunk(block_entity.get_position().chunk_position()),
            || block_entity.tick(self),
        );
    }

    /// The order in which entities can tick in parallel, or `None` if they have to tick one after
    /// another.
    pub fn plan_entity_ticks(
        &self,
        plugins: &crate::plugin::PluginManager,
        islands_config: &puffkin_config::world::EntityIslandsConfig,
        entities_to_tick: &[Arc<dyn EntityBase>],
        tickable: &[&Arc<dyn EntityBase>],
        players: &[Arc<Player>],
    ) -> Option<TickGraph> {
        let mut schedule = self
            .island_schedule
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let plans = !entity_islands::plugins_observe_entity_ticks(plugins, players)
            && !tickable.iter().any(|entity| {
                entity
                    .get_mob()
                    .is_some_and(|mob| mob.requires_serial_tick(plugins))
            })
            && schedule.should_plan(tickable.len());
        if plans {
            let graph = (|| {
                let mut passive_writes = Vec::new();
                let observes_block_writes =
                    entity_islands::plugins_observe_passive_block_writes(plugins);
                for entity in entities_to_tick {
                    if let Some(mob) = entity.get_mob()
                        && let Some(reach) = mob.passive_block_writes()
                    {
                        if observes_block_writes || mob.requires_serial_tick(plugins) {
                            return None;
                        }
                        passive_writes.push((entity.get_entity().entity_id, reach));
                    }
                }
                let tag = Tag::current();
                let (mut reports, mut block_write_checks) = (Vec::new(), Vec::new());
                tickable
                    .par_iter()
                    .map(|entity| {
                        let _scope = tag.enter();
                        let report =
                            entity_islands::EntityReach::of(entity.as_ref(), islands_config);
                        let check = report.block_write_check(entity.as_ref());
                        (report, check)
                    })
                    .unzip_into_vecs(&mut reports, &mut block_write_checks);
                let mut reaches = entity_islands::resolve(reports, islands_config)?;
                entity_islands::prune_block_writes(
                    self,
                    &mut reaches,
                    &block_write_checks,
                    &passive_writes,
                )?;
                entity_islands::include_riders(self, tickable, &mut reaches)?;
                let ids: Vec<_> = tickable
                    .iter()
                    .map(|entity| entity.get_entity().entity_id)
                    .collect();
                // Both lists have the same order.
                let mut ticking = tickable.iter().peekable();
                let idle_entities: Vec<_> = entities_to_tick
                    .iter()
                    .filter(|entity| {
                        ticking
                            .next_if(|ticking| Arc::ptr_eq(ticking, entity))
                            .is_none()
                    })
                    .map(|entity| entity.get_entity())
                    .map(|entity| IdleEntity {
                        id: entity.entity_id,
                        body: entity.bounding_box.load(),
                        entity_type: entity.entity_type,
                    })
                    .collect();
                // Includes the vehicle, like the pickup area.
                let player_bodies: Vec<_> = players
                    .iter()
                    .map(|player| (player.get_entity().entity_id, pickup_body(player).0))
                    .collect();
                TickGraph::new(
                    &ids,
                    &reaches,
                    &idle_entities,
                    &player_bodies,
                    &passive_writes,
                    &mut schedule.buffers,
                )
            })();
            let parallel = schedule.record_plan(
                graph
                    .as_ref()
                    .map_or(tickable.len(), TickGraph::longest_chain),
            );
            graph.filter(|_| parallel)
        } else {
            None
        }
    }

    fn send_block_updated(
        &self,
        position: &BlockPos,
        old_state: BlockStateId,
        new_state: BlockStateId,
    ) {
        self.register_block_change(*position, new_state);
        // Extracted collision lists are canonical VoxelShape.toAabbs() geometry.
        if old_state.to_state().collision_shapes == new_state.to_state().collision_shapes {
            return;
        }
        let ticking = {
            let active = self
                .active_chunks
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            active.contains(&position.chunk_position())
        };
        if !ticking {
            return;
        }
        let sequence = self
            .navigation_change_sequence
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        // Only mobs navigate: walk the index's mob list, not every entity.
        for entity in self.entity_index.mobs(&self.entities) {
            let Some(mob) = entity.get_mob().map(Mob::get_mob_entity) else {
                continue;
            };
            // Means nothing to a mob without a path. A busy one sorts it out itself later.
            let is_on_its_way = mob
                .navigator
                .try_lock()
                .map_or(true, |navigator| navigator.is_in_progress());
            if is_on_its_way {
                mob.on_navigation_block_changed(*position, self.uuid, sequence);
            }
        }
        self.walkers.on_block_changed(*position);
    }

    pub fn register_block_change(&self, position: BlockPos, block_state_id: BlockStateId) {
        // Plugins write to the chunk themselves and only call this.
        self.count_block_change(&position);
        self.lock_unsent_changes().insert(&position, block_state_id);
    }

    fn lock_unsent_changes(&self) -> std::sync::MutexGuard<'_, BlockChanges> {
        self.unsent_block_changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Vanilla sends a changed block as it is by then, also if it changed again without notice.
    fn update_unsent_change(&self, position: &BlockPos, block_state_id: BlockStateId) {
        self.lock_unsent_changes().update(position, block_state_id);
    }

    pub(crate) fn take_unsent_change(&self, position: &BlockPos) -> Option<BlockStateId> {
        self.lock_unsent_changes().remove(position)
    }

    /// Queues block state changes for broadcast to nearby players.
    ///
    /// Call [`flush_block_updates`](Self::flush_block_updates) afterward to send the packets.
    pub fn queue_block_updates(&self, changes: &[(BlockPos, BlockStateId)]) {
        let mut guard = self.lock_unsent_changes();
        for (pos, state_id) in changes {
            guard.insert(pos, *state_id);
        }
    }

    /// Sends the queued block changes, one packet per chunk section.
    pub fn flush_block_updates(&self) {
        let changes = self.lock_unsent_changes().take();
        let players = self.players.load();
        if !changes.is_empty() && !players.is_empty() {
            self.send_block_changes(&players, &changes);
        }
        self.update_block_displays();
    }

    fn send_block_changes(
        &self,
        players: &[Arc<Player>],
        changes: &[(Vector3<i32>, Box<SectionChanges>)],
    ) {
        let mut updates = Vec::new();
        let has_bedrock = players
            .iter()
            .any(|player| matches!(player.client.as_ref(), ClientPlatform::Bedrock(_)));

        // TODO: only send packet to players who have the chunks loaded
        // TODO: Send light updates to update the wire directly next to a broken block
        for (section, changes) in changes {
            updates.clear();
            updates.extend(changes.iter(*section));
            let updates = updates.as_slice();
            let chunk_pos = Vector2::new(section.x, section.z);
            let in_range = |player: &&Arc<Player>| {
                player
                    .watched_section
                    .load()
                    .is_within_distance(chunk_pos.x, chunk_pos.y)
            };

            if let [(block_pos, block_state_id)] = updates {
                self.broadcast_to_chunk(
                    chunk_pos,
                    &CBlockUpdate::new(*block_pos, i32::from(block_state_id.as_u16()).into()),
                );
                if has_bedrock {
                    self.broadcast_blocks_to_chunk_bedrock(chunk_pos, |known| {
                        CUpdateBlock::new(*block_pos, known.network_id(*block_state_id))
                    });
                }
            } else {
                Self::broadcast_java_players(
                    &CMultiBlockUpdate::new(updates),
                    players.iter().filter(in_range),
                );
                if has_bedrock {
                    for player in players.iter().filter(in_range) {
                        if let ClientPlatform::Bedrock(client) = player.client.as_ref() {
                            let known = client.known_blocks();
                            for (block_pos, block_state_id) in updates {
                                let packet = CUpdateBlock::new(
                                    *block_pos,
                                    known.network_id(*block_state_id),
                                );
                                if let Ok(data) = client.serialize_packet(&packet) {
                                    client.try_enqueue_packet(data);
                                }
                            }
                        }
                    }
                }
            }

            // Vanilla `broadcastBlockEntityIfNeeded`: only states with a block entity.
            for (block_pos, block_state_id) in updates {
                if has_bedrock && let Some(data) = build_state_actor(*block_pos, *block_state_id) {
                    self.broadcast_to_chunk_bedrock(
                        chunk_pos,
                        &CBlockActorData::new(*block_pos, data),
                    );
                }
                if !block_state_id.to_block().has_block_entity() {
                    continue;
                }
                let Some(block_entity) = self.get_block_entity(block_pos) else {
                    continue;
                };
                self.broadcast_block_entity_update(chunk_pos, *block_pos, block_entity.as_ref());
                if has_bedrock
                    && let Some(data) = block_entity.bedrock_block_actor_data(*block_state_id)
                {
                    self.broadcast_bedrock_block_actor(*block_pos, *block_state_id, data);
                }
            }

            if has_bedrock {
                for player in players.iter().filter(in_range) {
                    if let ClientPlatform::Bedrock(client) = player.client.as_ref() {
                        for (block_pos, block_state_id) in updates {
                            let packet = CUpdateBlock::with_layer(
                                *block_pos,
                                BlockState::to_be_network_id(bedrock_water_state(*block_state_id)),
                                1,
                            );
                            if let Ok(data) = client.serialize_packet(&packet) {
                                client.try_enqueue_packet(data);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn tick_environment(self: &Arc<Self>) {
        let fluid_limits = {
            let mut border = self
                .worldborder
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            border.tick();
            border.fluid_limits()
        };
        self.move_fluid_limits(fluid_limits);
        let time_of_day = {
            let mut level_time = self
                .level_time
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let advance_time = self.level_info.load().game_rules.advance_time;
            // Vanilla `ServerLevel.tickTime`. Periodic `CUpdateTime` is
            // `forceGameTimeSynchronization` in `Server::tick_worlds`, *before*
            // this increment.
            level_time.tick(advance_time);

            // Auto-save logic
            if level_time.world_age % 100 == 0 {
                self.level.should_unload.store(true, Relaxed);
                let mut cleaned_chunks = self.entity_chunks_to_clean();
                if !cleaned_chunks.is_empty() {
                    let world_clone = self.clone();
                    if let Some(server) = self.server.upgrade() {
                        server.spawn_task(async move {
                            world_clone.retain_active_raid_entity_chunks(&mut cleaned_chunks);
                            if !cleaned_chunks.is_empty() {
                                world_clone.remove_entities_in_chunks(&cleaned_chunks).await;
                                world_clone.level.clean_entity_chunks(&cleaned_chunks);
                            }
                        });
                    }
                }
                // If autosave is configured and this tick will trigger an autosave, don't double notify
                if self.level.autosave_ticks == 0 {
                    self.level.level_channel.notify();
                } else {
                    let autosave = self.level.autosave_ticks as i64;
                    if autosave == 0 || level_time.world_age % autosave != 0 {
                        self.level.level_channel.notify();
                    }
                }
            }
            if self.level.autosave_ticks > 0 && self.level.save_enabled.load(Relaxed) {
                let autosave = self.level.autosave_ticks as i64;
                if autosave > 0 && level_time.world_age % autosave == 0 {
                    self.level.should_save.store(true, Relaxed);
                    self.level.level_channel.notify();
                    let world = self.clone();
                    self.level.spawn_task(async move {
                        if let Err(error) = world.write_dimension_data().await {
                            error!("Failed to autosave dimension: {error}");
                        }
                    });
                }
            }
            level_time.time_of_day
        };

        let should_reset_weather = {
            let mut weather = self
                .weather
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            weather.tick_weather(self);
            self.can_have_weather()
                && weather.should_advance_cycle(self)
                && (weather.raining || weather.thundering)
        };

        if self.should_skip_night() {
            let level_time = {
                let mut guard = self
                    .level_time
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let time = time_of_day + 24000;
                guard.set_time(time - time % 24000);
                guard.clone()
            };
            level_time.send_time(self);

            self.wake_up_all_players();

            if should_reset_weather {
                let mut weather = self
                    .weather
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                weather.reset_weather_cycle(self);
            }
        }
    }

    fn tick_raids(self: &Arc<Self>) {
        let _raids_tick = self
            .raids_tick_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut raids = {
            let mut guard = self
                .raids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        raids.tick(self);
        {
            let mut guard = self
                .raids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (id, raid) in guard.raid_map.drain() {
                raids.raid_map.insert(id, raid);
            }
            raids.next_id = raids.next_id.max(guard.next_id);
            *guard = raids;
        }
    }

    fn lock_tick_data(&self) -> std::sync::MutexGuard<'_, puffkin_world::level::TickData> {
        self.tick_data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Runs collected block ticks one at a time, in their order.
    fn run_block_ticks(self: &Arc<Self>, ticks: &mut Vec<OrderedTick<&'static Block>>) {
        self.look_for_neighbor_update_listeners();
        self.lock_block_ticks_this_tick().start(ticks);
        loop {
            // The lock must be released before the tick runs.
            let next = self.lock_block_ticks_this_tick().next();
            let Some((pos, scheduled_block)) = next else {
                break;
            };
            let (block, state_id) = self.get_block_and_state_id(&pos);
            if block.id != scheduled_block.id {
                continue;
            }
            if let Some(puffkin_block) = self.block_registry.get_puffkin_block(block.id) {
                cost::measure(
                    CostKind::ScheduledBlock,
                    block.name,
                    || profiled_chunk(pos.chunk_position()),
                    || {
                        puffkin_block.on_scheduled_tick(OnScheduledTickArgs {
                            world: self,
                            block,
                            state_id,
                            position: &pos,
                        });
                    },
                );
            }
        }
        self.lock_block_ticks_this_tick().finish(ticks);
    }

    /// Scheduled ticks, raids and chunks in the order of vanilla's `ServerLevel.tick`.
    pub fn tick_chunks(self: &Arc<Self>) {
        let mut phase = scope::time(self.profiler_id, Phase::ScheduledTicks);
        let random_tick_speed = self.level_info.load().game_rules.random_tick_speed;

        let active_chunks = self
            .active_chunks
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let mut tick_data = std::mem::take(&mut *self.lock_tick_data());
        // Collected ticks leave their chunk, so it must stay loaded until they ran.
        let unloads = self.level.hold_unloads();
        self.level.get_tick_data(&mut tick_data, &active_chunks);

        // 1. Block ticks, then fluid ticks, one at a time in collected order (vanilla
        // `ServerLevel.tick`). Redstone depends on this order.
        // TODO: run independent redstone islands in parallel.
        self.run_block_ticks(&mut tick_data.block_ticks);

        // 2. Fluid ticks, collected only now (vanilla `ServerLevel.tick`)
        self.level
            .collect_fluid_ticks(&mut tick_data, &active_chunks);
        for &pos in &tick_data.chunks_waiting_for_entities {
            self.request_entity_chunk(pos);
        }
        for scheduled_tick in &tick_data.fluid_ticks {
            let pos = scheduled_tick.position;
            let fluid = self.get_fluid(&pos);
            // Vanilla `tickFluid`: a stale tick must not run on a replacement fluid.
            // TODO: Puffkin has no flowing fluid types, so flowing and source still match.
            if fluid.id != scheduled_tick.value.id {
                continue;
            }
            if let Some(puffkin_fluid) = self.block_registry.get_puffkin_fluid(fluid.id) {
                puffkin_fluid.on_scheduled_tick(self, fluid, &pos);
            }
        }
        self.tick_generators(&active_chunks);
        drop(unloads);

        self.tick_raids();

        // 3. Chunks near players: inhabited time, thunder and spawning, in shuffled order
        phase.switch(Phase::Spawning);
        let spawn_state = self.spawn_state.load();
        let (spawn_mobs, spawn_monsters) = {
            let lock = self.level_info.load();
            (lock.game_rules.spawn_mobs, lock.game_rules.spawn_monsters)
        };
        // Peaceful doesn't matter here: monsters are tried and `check_spawn_rules` refuses them.
        let spawn_enemies = spawn_monsters && spawn_mobs;
        let spawn_list = spawn_list_for_tick(self, &spawn_state, spawn_mobs, spawn_enemies);
        let spawner = NaturalSpawner::new(self, &spawn_state, &spawn_list, &active_chunks);
        if self.random.is_in_order() {
            let mut chunks = self.spawning_chunks_in_order(&spawn_state, &active_chunks);
            self.random().shuffle(&mut chunks);
            for (pos, chunk) in &chunks {
                self.tick_spawning_chunk(*pos, chunk, &spawner);
            }
        } else {
            let chunks = spawn_state.local_mob_cap_calculator.chunks_around_players();
            self.tick_spawning_chunks(&chunks, &spawner);
        }

        // 4. Ice, snow and random ticks
        phase.switch(Phase::Environment);
        if self.random.is_in_order() {
            for chunk_pos in tick_order::ticking_order(&active_chunks) {
                self.pick_precipitation(chunk_pos, random_tick_speed, |pos| {
                    self.tick_precipitation(pos);
                });
                self.collect_random_ticks(
                    chunk_pos,
                    random_tick_speed,
                    &mut tick_data.random_ticks,
                );
                for random_tick in tick_data.random_ticks.drain(..) {
                    self.random_tick(random_tick);
                }
            }
        } else {
            let chunks: Vec<_> = active_chunks.iter().copied().collect();
            self.tick_precipitation_in_any_order(&chunks, random_tick_speed);
            self.collect_from_chunks(&chunks, &mut tick_data.random_ticks, |chunk_pos, ticks| {
                self.collect_random_ticks(chunk_pos, random_tick_speed, ticks);
            });
        }
        // Not in vanilla's order, which observers on crops can see.
        phase.switch(Phase::RandomTicks);
        self.random.in_parallel(|| {
            random_ticks::run(&mut tick_data.random_ticks, |random_tick| {
                self.random_tick(random_tick);
            });
        });
        *self.lock_tick_data() = tick_data;

        phase.switch(Phase::Spawning);
        if spawn_mobs && self.dimension == Dimension::OVERWORLD {
            self.phantom_spawner.tick(self, spawn_enemies);
            self.patrol_spawner.tick(self, spawn_enemies);
            self.cat_spawner.tick(self);
            self.village_siege.tick(self, spawn_enemies);
            self.wandering_trader_spawner.tick(self);
        }
    }

    /// Lets `visit` add what it finds in each chunk. Several chunks do this at once.
    fn collect_from_chunks<T: Send>(
        &self,
        chunks: &[Vector2<i32>],
        found: &mut Vec<T>,
        visit: impl Fn(Vector2<i32>, &mut Vec<T>) + Sync,
    ) {
        const BATCH_SIZE: usize = 64;
        let tag = Tag::current();
        let batches = chunks.par_chunks(BATCH_SIZE).flat_map_iter(|chunks| {
            let _scope = tag.enter();
            let mut found = Vec::new();
            for &chunk_pos in chunks {
                visit(chunk_pos, &mut found);
            }
            found
        });
        self.random.in_parallel(|| found.par_extend(batches));
    }

    fn collect_random_ticks(
        &self,
        chunk_pos: Vector2<i32>,
        samples: i64,
        ticks: &mut Vec<RandomTickSample>,
    ) {
        let pick = |min| self.random.next_block_pos(min, 15);
        self.level
            .collect_random_ticks(&chunk_pos, samples, pick, ticks);
    }

    fn random_tick(self: &Arc<Self>, sample: RandomTickSample) {
        let pos = sample.position;
        let state_id = self.get_block_state_id(&pos);
        let block = state_id.to_block();
        if sample.tick_block
            && let Some(puffkin_block) = self.block_registry.get_puffkin_block(block.id)
        {
            puffkin_block.random_tick(RandomTickArgs {
                world: self,
                block,
                state_id,
                position: &pos,
            });
        }
        if sample.tick_fluid {
            let fluid = Fluid::of_block_state(state_id);
            if let Some(puffkin_fluid) = self.block_registry.get_puffkin_fluid(fluid.id) {
                puffkin_fluid.random_tick(fluid, self, &pos);
            }
        }
    }

    /// Restarts the random numbers of this world. It ticks in one fixed order from now on.
    pub fn seed_random(&self, seed: i64) {
        self.random.seed(seed);
    }

    /// New entities of this world get their random numbers from `seeds`.
    pub fn set_entity_seeds(&self, seeds: Arc<random::EntitySeeds>) {
        self.random.set_entity_seeds(seeds);
    }

    /// Vanilla `Level.getRandom`. Workers that tick in parallel each get their own source.
    pub fn random(&self) -> &Arc<RandomSource> {
        self.random.get()
    }

    pub fn contains_any_liquid(&self, bounding_box: BoundingBox) -> bool {
        let min_x = bounding_box.min.x.floor() as i32;
        let max_x = bounding_box.max.x.ceil() as i32;
        let min_y = bounding_box.min.y.floor() as i32;
        let max_y = bounding_box.max.y.ceil() as i32;
        let min_z = bounding_box.min.z.floor() as i32;
        let max_z = bounding_box.max.z.ceil() as i32;

        for x in min_x..max_x {
            for y in min_y..max_y {
                for z in min_z..max_z {
                    let pos = BlockPos::new(x, y, z);
                    if self.get_fluid_and_fluid_state(&pos).0.id != Fluid::EMPTY.id {
                        return true;
                    }
                }
            }
        }

        false
    }

    // FlowingFluid.getFlow()
    pub fn get_fluid_velocity(
        &self,
        pos0: BlockPos,
        fluid0: &Fluid,
        state0: &FluidState,
    ) -> Vector3<f64> {
        let mut velo = Vector3::default();

        for dir in BlockDirection::horizontal() {
            let offset = dir.to_offset();
            let pos = pos0.offset(offset);

            let (neighbor_fluid, neighbor_state) = self.get_fluid_and_fluid_state(&pos);

            if neighbor_fluid.matches_type(fluid0) {
                let mut neighbor_height = neighbor_state.height;
                let mut amplitude = 0.0;

                if neighbor_height == 0.0 {
                    let state_id = self.get_block_state_id(&pos);
                    let block_id = state_id.to_block_id();
                    let block_state = state_id.to_state();

                    let blocks_movement = blocks_movement(block_state, block_id);

                    if !blocks_movement {
                        let down_pos = pos.down();
                        let (down_fluid, down_state) = self.get_fluid_and_fluid_state(&down_pos);

                        if down_fluid.matches_type(fluid0) {
                            neighbor_height = down_state.height;
                            if neighbor_height > 0.0 {
                                amplitude = f64::from(state0.height)
                                    - (f64::from(neighbor_height) - 0.888_888_9);
                            }
                        }
                    }
                } else if neighbor_height > 0.0 {
                    amplitude = f64::from(state0.height) - f64::from(neighbor_height);
                }

                if amplitude != 0.0 {
                    velo.x += f64::from(offset.x) * amplitude;
                    velo.z += f64::from(offset.z) * amplitude;
                }
            }
        }

        if state0.falling {
            for dir in BlockDirection::horizontal() {
                let pos = pos0.offset(dir.to_offset());

                if self.is_solid_face(fluid0.id, pos, dir.to_block_direction())
                    || self.is_solid_face(fluid0.id, pos.up(), dir.to_block_direction())
                {
                    if velo.length_squared() != 0.0 {
                        velo = velo.normalize();
                    }

                    velo.y -= 6.0;
                    break;
                }
            }
        }

        if velo.length_squared() == 0.0 {
            velo
        } else {
            velo.normalize()
        }
    }

    // FlowingFluid.isSolidFace()
    fn is_solid_face(&self, fluid0_id: u16, pos: BlockPos, direction: BlockDirection) -> bool {
        let id = self.get_block_state_id(&pos);

        let fluid = Fluid::from_state_id(id).unwrap_or(&Fluid::EMPTY);

        if Fluid::same_fluid_type(fluid.id, fluid0_id) {
            return false;
        }

        if direction == BlockDirection::Up {
            return true;
        }

        let block = Block::from_state_id(id);
        let state = BlockState::from_id(id);

        // Doesn't count blue ice or packed ice

        if block.works_like(&Block::ICE) || block == &Block::FROSTED_ICE {
            return false;
        }

        state.is_side_solid(direction)
    }

    pub fn check_outline<F>(
        bounding_box: &BoundingBox,
        pos: BlockPos,
        state: &BlockState,
        use_outline_shape: bool,
        mut using_outline_shape: F,
    ) -> bool
    where
        F: FnMut(&BoundingBox),
    {
        if state.outline_shapes.is_empty() {
            // Apparently we need this for air and moving pistons

            return true;
        }

        let mut inside = false;
        'shapes: for shape in state.get_block_outline_shapes_at(&pos) {
            let outline_shape = shape.at_pos(pos);

            if outline_shape.intersects(bounding_box) {
                inside = true;

                if !use_outline_shape {
                    break 'shapes;
                }

                using_outline_shape(&outline_shape);
            }
        }

        inside
    }

    pub fn check_collision<F>(
        bounding_box: &BoundingBox,
        pos: BlockPos,
        state: &BlockState,
        use_collision_shape: bool,
        mut on_collision: F,
    ) -> bool
    where
        F: FnMut(&BoundingBox),
    {
        if state.is_air() || !state.is_solid() {
            return false;
        }

        let mut shapes = state
            .get_block_collision_shapes_at(&pos)
            .map(|shape| shape.at_pos(pos));

        if use_collision_shape {
            let mut collided = false;
            for collision_shape in shapes {
                if collision_shape.intersects(bounding_box) {
                    collided = true;
                    // Convert to BB and trigger the callback
                    on_collision(&collision_shape);
                }
            }
            collided
        } else {
            shapes.any(|s| s.intersects(bounding_box))
        }
    }

    // For adjusting movement
    pub fn get_block_collisions(
        &self,
        bounding_box: BoundingBox,
        entity: &dyn EntityBase,
    ) -> (Vec<BoundingBox>, Vec<(usize, BlockPos)>) {
        let mut collisions = Vec::new();

        let mut positions = Vec::new();

        let min = BlockPos::floored_v(bounding_box.min.add_raw(0.0, -0.50001, 0.0));
        let max = bounding_box.max_block_pos();
        let ignored = entity.ignored_block_collisions();

        for (pos, state_id) in self.read_box(min, max).without_air() {
            if ignored.is_some_and(|(below, slope)| pos == below || slope == Some(pos)) {
                continue;
            }
            let state = state_id.to_state();

            let block = Block::from_state_id(state.id);
            let mut collided = false;
            let mut collide = |shape: BoundingBox| {
                let shape = shape.at_pos(pos);
                if shape.intersects(&bounding_box) {
                    collided = true;
                    collisions.push(shape);
                }
            };

            if block == &Block::MOVING_PISTON {
                // Added from the moving block below, its shape can leave the cell.
                continue;
            }
            if block.works_like(&Block::POWDER_SNOW) {
                if let Some(shape) =
                    crate::block::common::powder_snow::collision_shape_for_entity(entity, &pos)
                {
                    collide(shape);
                }
            } else if block == &Block::LAVA || block == &Block::WATER {
                if let Some(shape) =
                    Self::liquid_collision_shape_for_entity(entity, self, &pos, state.id)
                {
                    collide(shape);
                }
            } else if block.works_like(&Block::SCAFFOLDING) {
                crate::block::common::scaffolding::collision_shapes_for_entity(entity, state, &pos)
                    .for_each(&mut collide);
            } else {
                state
                    .get_block_collision_shapes_at(&pos)
                    .for_each(&mut collide);
            }

            if collided {
                positions.push((collisions.len(), pos));
            }
        }

        // TODO: a saved moving block is indexed only once its chunk turns active and restores
        // it, so a loaded but inactive chunk gives no moving block collisions until then.
        for pos in self.moving_blocks.near(&bounding_box) {
            let mut collided = false;
            for shape in self.moving_piston_collision_shapes(&pos) {
                let shape = shape.at_pos(pos);
                if shape.intersects(&bounding_box) {
                    collided = true;
                    collisions.push(shape);
                }
            }
            if collided {
                positions.push((collisions.len(), pos));
            }
        }

        (collisions, positions)
    }

    fn liquid_collision_shape_for_entity(
        entity: &dyn EntityBase,
        world: &Self,
        position: &BlockPos,
        state_id: BlockStateId,
    ) -> Option<BoundingBox> {
        if puffkin_data::block_properties::WaterLikeProperties::from_state_id(state_id).level != 0 {
            return None;
        }
        let mob = entity.get_mob()?;
        let shape = mob.liquid_collision_shape()?;
        let fluid = puffkin_data::fluid::Fluid::from_state_id(state_id)?;
        (entity.get_entity().is_above_shape(&shape, position)
            && mob.can_stand_on_fluid(fluid)
            && !world.get_fluid(&position.up()).matches_type(fluid))
        .then_some(shape)
    }

    /// Vanilla `findFreePosition`: the point in `allowed_centers` closest to `preferred_center`
    /// where a box of `size` touches no block inside the world border.
    pub fn find_free_position(
        &self,
        source: &dyn EntityBase,
        allowed_centers: &BoundingBox,
        preferred_center: Vector3<f64>,
        size: Vector3<f64>,
    ) -> Option<Vector3<f64>> {
        let (collisions, _) =
            self.get_block_collisions(allowed_centers.expand(size.x, size.y, size.z), source);
        let mut free_spots = vec![*allowed_centers];
        {
            let border = self
                .worldborder
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for shape in collisions {
                if !border.contains(shape.min.x, shape.min.z)
                    || !border.contains(shape.max.x - 1.0E-5, shape.max.z - 1.0E-5)
                {
                    continue;
                }
                let blocked = shape.expand(size.x / 2.0, size.y / 2.0, size.z / 2.0);
                free_spots = free_spots
                    .iter()
                    .flat_map(|spot| spot.subtract(&blocked))
                    .collect();
            }
        }
        free_spots
            .iter()
            .map(|spot| spot.closest_point_to(preferred_center))
            .min_by(|a, b| {
                (*a - preferred_center)
                    .length_squared()
                    .total_cmp(&(*b - preferred_center).length_squared())
            })
    }

    pub fn is_space_empty(&self, bounding_box: BoundingBox) -> bool {
        let min = bounding_box.min_block_pos();
        let max = bounding_box.max_block_pos();

        let is_free = self.read_box(min, max).without_air().all(|(pos, state)| {
            !Self::check_collision(&bounding_box, pos, state.to_state(), false, |_| ())
        });
        is_free && !self.collides_with_moving_block(&bounding_box)
    }

    /// Whether a block a piston is moving reaches into `bounding_box`. Its shape comes from the
    /// block entity and can leave its cell.
    fn collides_with_moving_block(&self, bounding_box: &BoundingBox) -> bool {
        self.moving_blocks.near(bounding_box).iter().any(|pos| {
            self.moving_piston_collision_shapes(pos)
                .iter()
                .any(|shape| shape.at_pos(*pos).intersects(bounding_box))
        })
    }

    /// Vanilla `CollisionGetter.noBlockCollision` for `bounding_box`.
    pub fn no_block_collision(&self, bounding_box: BoundingBox) -> bool {
        // Vanilla scans one block past the box so shapes that overhang their block are found.
        let min = bounding_box
            .min_block_pos()
            .offset(Vector3::new(-1, -1, -1));
        let max = bounding_box.max_block_pos().offset(Vector3::new(1, 1, 1));
        BlockPos::iterate(min, max).all(|position| {
            self.get_block_state(&position)
                .get_block_collision_shapes_at(&position)
                .all(|shape| !shape.at_pos(position).intersects(&bounding_box))
        }) && !self.collides_with_moving_block(&bounding_box)
    }

    /// No other entity that blocks building overlaps `entity`, ignoring its own vehicle group.
    pub fn is_unobstructed(&self, entity: &Entity) -> bool {
        let bounds = entity.bounding_box.load();
        let root_vehicle = entity.root_vehicle_id();
        let unobstructed = |other: &dyn EntityBase| {
            let other = other.get_entity();
            !other.is_alive() || !other.blocks_building || other.root_vehicle_id() == root_vehicle
        };
        self.get_entities_at_box(&bounds)
            .iter()
            .all(|other| unobstructed(other.as_ref()))
            && self
                .get_players_at_box(&bounds)
                .iter()
                .all(|player| player.is_spectator() || unobstructed(player.as_ref()))
    }

    /// A living, non-spectator player is within `range` of `pos`; a negative range matches any.
    pub fn has_nearby_alive_player(&self, pos: Vector3<f64>, range: f64) -> bool {
        self.players.load().iter().any(|player| {
            !player.is_spectator()
                && player.get_entity().is_alive()
                && (range < 0.0
                    || player.get_entity().pos.load().squared_distance_to_vec(&pos) < range * range)
        })
    }

    pub fn loaded_and_entity_can_stand_on_face(
        &self,
        pos: &BlockPos,
        entity: &dyn EntityBase,
        face: BlockDirection,
    ) -> bool {
        let Some(state) = self.get_block_state_if_loaded(pos) else {
            return false;
        };
        if state.id.to_block().works_like(&Block::POWDER_SNOW) {
            crate::block::common::powder_snow::collision_shape_for_entity(entity, pos).is_some_and(
                |shape| BlockState::collision_shape_is_face_full(std::iter::once(shape), face),
            )
        } else {
            state.is_collision_face_full(face)
        }
    }

    pub fn no_collision(&self, source: &dyn EntityBase, bounding_box: BoundingBox) -> bool {
        self.is_space_empty(bounding_box)
            && self.no_entity_collision(Some(source), bounding_box)
            && self.no_border_collision(source, bounding_box)
    }

    pub fn no_entity_collision(
        &self,
        source: Option<&dyn EntityBase>,
        bounding_box: BoundingBox,
    ) -> bool {
        let average_size = ((bounding_box.max.x - bounding_box.min.x)
            + (bounding_box.max.y - bounding_box.min.y)
            + (bounding_box.max.z - bounding_box.min.z))
            / 3.0;
        if average_size < 1.0E-7 {
            return true;
        }

        let area = bounding_box.expand_all(1.0E-7);
        if self.solid_boxes.any(&area, |_| true) {
            return false;
        }
        !self.get_collidable_at_box(&area).iter().any(|entity| {
            let other = entity.get_entity();
            !entity.is_spectator()
                && source.is_none_or(|source| other.entity_id != source.get_entity().entity_id)
                && entity.is_collidable(source)
                && source
                    .is_none_or(|source| !source.get_entity().is_passenger_of_same_vehicle(other))
        })
    }

    pub fn no_border_collision(&self, source: &dyn EntityBase, bounding_box: BoundingBox) -> bool {
        let border = self
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        !border.is_inside_close_to_border(source.get_entity(), &bounding_box)
            || border.collision_shape_contains(&bounding_box)
    }

    /// Vanilla's `BlockView.getDismountHeight()`.
    /// Returns the Y surface height for dismounting at the given block position,
    /// or `f64::NEG_INFINITY` if no valid surface exists.
    pub fn get_dismount_height(&self, pos: &BlockPos) -> f64 {
        let state = self.get_block_state(pos);
        let max_y = state
            .get_block_collision_shapes_at(pos)
            .map(|s| s.max.y)
            .fold(f64::NEG_INFINITY, f64::max);
        if max_y != f64::NEG_INFINITY {
            return max_y;
        }
        // No collision at pos — check block below
        let below = BlockPos(Vector3::new(pos.0.x, pos.0.y - 1, pos.0.z));
        let below_state = self.get_block_state(&below);
        let below_max_y = below_state
            .get_block_collision_shapes_at(&below)
            .map(|s| s.max.y)
            .fold(f64::NEG_INFINITY, f64::max);
        if below_max_y >= 1.0 {
            below_max_y - 1.0
        } else {
            f64::NEG_INFINITY
        }
    }

    /// The chunks where mobs can spawn, in vanilla's order.
    fn spawning_chunks_in_order(
        &self,
        spawn_state: &SpawnState,
        active_chunks: &FxHashSet<Vector2<i32>>,
    ) -> Vec<(Vector2<i32>, Arc<ChunkData>)> {
        let players = &spawn_state.local_mob_cap_calculator;
        let mut positions = FxHashSet::default();
        players.collect_spawning_chunks(active_chunks, &mut positions);
        let in_order = players.chunks_around_players_in_order();
        let chunks = in_order.iter().filter(|pos| positions.contains(pos));
        chunks
            .filter_map(|pos| Some((*pos, self.level.read_chunk_sync(pos, Arc::clone)?)))
            .collect()
    }

    /// Runs [`Self::tick_spawning_chunk`] for those of `chunks` that are near players. Nearly all
    /// attempts to spawn a mob fail, so the chunks look for places in parallel. Only those that
    /// found one then take turns.
    fn tick_spawning_chunks(self: &Arc<Self>, chunks: &[Vector2<i32>], spawner: &NaturalSpawner) {
        const BATCH_SIZE: usize = 64;
        let is_stormy = self.is_raining() && self.is_thundering();
        let tag = Tag::current();
        let mut found: Vec<_> = self.random.in_parallel(|| {
            chunks
                .par_chunks(BATCH_SIZE)
                .flat_map_iter(|chunks| {
                    let _scope = tag.enter();
                    let _unloads = self.level.hold_unloads();
                    let found = chunks.iter().filter_map(|&pos| {
                        let (chunk, spawns) = spawner.find_spawns(pos)?;
                        chunk.inhabited_time.fetch_add(1, Relaxed);
                        let lightning = is_stormy && self.is_struck_by_lightning();
                        (lightning || !spawns.is_empty()).then_some((pos, lightning, spawns))
                    });
                    found.collect::<Vec<_>>()
                })
                .collect()
        });
        // Vanilla shuffles all chunks, but the order of the others doesn't matter.
        self.random().shuffle(&mut found);
        for (pos, lightning, spawns) in found {
            if lightning {
                self.strike_chunk(pos);
            }
            spawner.spawn_found(spawns);
        }
    }

    fn tick_spawning_chunk(
        self: &Arc<Self>,
        chunk_pos: Vector2<i32>,
        chunk: &ChunkData,
        spawner: &NaturalSpawner,
    ) {
        chunk.inhabited_time.fetch_add(1, Relaxed);
        self.tick_thunder(chunk_pos);
        spawner.spawn_for_chunk(chunk_pos, chunk);
    }

    /// Passes on the columns of a chunk where [`Self::tick_precipitation`] runs in this tick.
    fn pick_precipitation(
        &self,
        chunk_pos: Vector2<i32>,
        samples: i64,
        mut pick: impl FnMut(BlockPos),
    ) {
        if !self.level.is_chunk_loaded(&chunk_pos) {
            return;
        }
        let min = BlockPos::new(chunk_pos.x << 4, 0, chunk_pos.y << 4);
        for _ in 0..samples {
            if self.random().next_bounded_i32(48) == 0 {
                pick(self.random.next_block_pos(min, 15));
            }
        }
    }

    /// Only picks the columns in parallel. Ice and snow also update blocks in other chunks, so
    /// they form one after another.
    fn tick_precipitation_in_any_order(self: &Arc<Self>, chunks: &[Vector2<i32>], samples: i64) {
        let mut columns = Vec::new();
        self.collect_from_chunks(chunks, &mut columns, |chunk_pos, columns| {
            self.pick_precipitation(chunk_pos, samples, |pos| {
                if self.is_raining() || self.freezes_at_top(pos) {
                    columns.push(pos);
                }
            });
        });
        for pos in columns {
            self.tick_precipitation(pos);
        }
    }

    /// Where rain and snow land in the column of `pos`.
    fn precipitation_top(&self, pos: BlockPos) -> BlockPos {
        let height = self.get_heightmap_height(MotionBlocking, pos.0.x, pos.0.z);
        BlockPos::new(pos.0.x, height + 1, pos.0.z)
    }

    fn freezes_at_top(&self, pos: BlockPos) -> bool {
        let top_pos = self.precipitation_top(pos);
        self.should_freeze_at(self.get_biome(&top_pos), &top_pos.down())
    }

    pub fn tick_precipitation(self: &Arc<Self>, pos: BlockPos) {
        let top_pos = self.precipitation_top(pos);
        let below_pos = top_pos.down();
        let biome = self.get_biome(&top_pos);

        if self.should_freeze_at(biome, &below_pos) {
            crate::block::fluid::form_from_fluid(self, &below_pos, &Block::WATER, &Block::ICE);
        }

        if !self.is_raining() {
            return;
        }

        let max_snow_height = self
            .level_info
            .load()
            .game_rules
            .max_snow_accumulation_height;
        if max_snow_height > 0 && self.should_snow_at(biome, &top_pos) {
            let (top_block, top_state_id) = self.get_block_and_state_id(&top_pos);
            let next_snow_state = if top_block.works_like(&Block::SNOW) {
                let mut props =
                    puffkin_data::block_properties::SnowLikeProperties::from_state_id(top_state_id);
                let cap = max_snow_height.min(8) as u8;
                (props.layers < cap).then(|| {
                    props.layers += 1;
                    props.to_state_id(top_block)
                })
            } else {
                Some(Block::SNOW.default_state.id)
            };
            if let Some(new_state_id) = next_snow_state {
                let event = crate::plugin::api::events::block::block_form::BlockFormEvent::new(
                    self.clone(),
                    top_pos,
                    &Block::SNOW,
                );
                if self.fire_block_event(&top_pos, top_block, event).is_some() {
                    self.set_block_state_if(&top_pos, new_state_id, BlockFlags::NOTIFY_ALL, |id| {
                        id == top_state_id
                    });
                }
            }
        }

        let below_biome = self.get_biome(&below_pos);
        if below_biome.weather.has_precipitation() {
            let is_rain = below_biome.weather.warm_enough_to_rain(
                below_pos.0.x,
                below_pos.0.y,
                below_pos.0.z,
                self.sea_level,
            );
            let (below_block, below_state_id) = self.get_block_and_state_id(&below_pos);
            if let Some(behaviour) = self.block_registry.get_puffkin_block(below_block.id) {
                behaviour.handle_precipitation(HandlePrecipitationArgs {
                    world: self,
                    block: below_block,
                    position: &below_pos,
                    state_id: below_state_id,
                    is_rain,
                });
            }
        }
    }

    fn should_freeze_at(&self, biome: &puffkin_data::biome::Biome, pos: &BlockPos) -> bool {
        if biome
            .weather
            .warm_enough_to_rain(pos.0.x, pos.0.y, pos.0.z, self.sea_level)
        {
            return false;
        }
        let max_y = self.dimension.min_y + self.dimension.height;
        if pos.0.y < self.dimension.min_y || pos.0.y >= max_y {
            return false;
        }
        if self.get_block_light_level(pos).unwrap_or(0) >= 10 {
            return false;
        }
        if self.get_block_state_id(pos) != Block::WATER.default_state.id {
            return false;
        }
        let is_water = |neighbor: BlockPos| {
            !self.level.is_chunk_loaded(&neighbor.chunk_position())
                || puffkin_data::tag::Taggable::has_tag(
                    self.get_fluid(&neighbor),
                    &puffkin_data::tag::Fluid::MINECRAFT_WATER,
                )
        };
        !(is_water(pos.west())
            && is_water(pos.east())
            && is_water(pos.north())
            && is_water(pos.south()))
    }

    fn should_snow_at(&self, biome: &puffkin_data::biome::Biome, pos: &BlockPos) -> bool {
        if !biome.weather.has_precipitation()
            || biome
                .weather
                .warm_enough_to_rain(pos.0.x, pos.0.y, pos.0.z, self.sea_level)
        {
            return false;
        }
        let max_y = self.dimension.min_y + self.dimension.height;
        if pos.0.y < self.dimension.min_y || pos.0.y >= max_y {
            return false;
        }
        if self.get_block_light_level(pos).unwrap_or(0) >= 10 {
            return false;
        }
        let (block, state) = self.get_block_and_state(pos);
        (state.is_air() || block.works_like(&Block::SNOW))
            && crate::block::common::snow::can_place_at(self, pos)
    }

    fn tick_thunder(self: &Arc<Self>, chunk_pos: Vector2<i32>) {
        if self.is_raining() && self.is_thundering() && self.is_struck_by_lightning() {
            self.strike_chunk(chunk_pos);
        }
    }

    /// Whether lightning strikes a chunk in this tick, given a thunderstorm.
    fn is_struck_by_lightning(&self) -> bool {
        self.random().next_bounded_i32(100_000) == 0
    }

    fn strike_chunk(self: &Arc<Self>, chunk_pos: Vector2<i32>) {
        let min = BlockPos::new(chunk_pos.x << 4, 0, chunk_pos.y << 4);
        self.strike_lightning_around(self.random.next_block_pos(min, 15));
    }

    /// The part of vanilla's `ServerLevel.tickThunder` after the random column is drawn.
    pub fn strike_lightning_around(self: &Arc<Self>, column: BlockPos) {
        let pos = self.find_lightning_target_around(column);
        if !self.is_raining_at(&pos) {
            return;
        }
        let difficulty = crate::entity::mob::equipment::RegionalDifficulty::at(self, pos.to_f64());
        let is_trap = self.level_info.load().game_rules.spawn_mobs
            && self.random().next_f64() < f64::from(difficulty.effective_difficulty) * 0.01
            && !puffkin_data::tag::Taggable::has_tag(
                self.get_block(&pos.down()),
                &puffkin_data::tag::Block::MINECRAFT_LIGHTNING_RODS,
            );
        if is_trap {
            let horse = crate::entity::r#type::from_type(
                &EntityType::SKELETON_HORSE,
                Vector3::new(f64::from(pos.0.x), f64::from(pos.0.y), f64::from(pos.0.z)),
                self,
                uuid::Uuid::new_v4(),
            );
            if let Some(mob) = horse.get_mob() {
                mob.set_trap(true);
                if let Some(ageable) = mob.as_ageable() {
                    ageable.set_age(0);
                }
            }
            self.spawn_entity(horse);
        }
        let bolt = crate::entity::r#type::from_type(
            &EntityType::LIGHTNING_BOLT,
            pos.to_f64(),
            self,
            uuid::Uuid::new_v4(),
        );
        if let Some(lightning) = bolt
            .cast_any()
            .downcast_ref::<crate::entity::lightning::LightningBoltEntity>()
        {
            lightning.set_visual_only(is_trap);
        }
        self.spawn_entity(bolt);
    }

    fn find_lightning_target_around(&self, pos: BlockPos) -> BlockPos {
        let mut center = BlockPos(Vector3::new(
            pos.0.x,
            self.get_heightmap_height(MotionBlocking, pos.0.x, pos.0.z) + 1,
            pos.0.z,
        ));
        if let Some(rod) = self.find_lightning_rod(center) {
            return rod;
        }
        let max_y = self.dimension.min_y + self.dimension.height - 1;
        let search = BoundingBox::new(
            Vector3::new(
                f64::from(center.0.x),
                f64::from(center.0.y),
                f64::from(center.0.z),
            ),
            Vector3::new(
                f64::from(center.0.x + 1),
                f64::from(max_y + 2),
                f64::from(center.0.z + 1),
            ),
        )
        .expand(3.0, 3.0, 3.0);
        let mut targets: Vec<BlockPos> = self
            .get_entities_at_box(&search)
            .iter()
            .filter_map(|entity| entity.get_living_entity().map(|_| entity.get_entity()))
            .chain(
                self.get_players_at_box(&search)
                    .iter()
                    .map(|player| &player.living_entity.entity),
            )
            .filter(|entity| entity.is_alive() && self.can_see_sky(&entity.block_pos.load()))
            .map(|entity| entity.block_pos.load())
            .collect();
        if !targets.is_empty() {
            return targets.swap_remove(self.random().next_index(targets.len()));
        }
        if center.0.y == self.dimension.min_y - 1 {
            center = center.up_height(2);
        }
        center
    }

    pub fn sections_to_village(&self, section: SectionPos) -> i32 {
        self.portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sections_to_village(section)
    }

    pub fn is_close_to_village(&self, pos: &BlockPos, section_distance: i32) -> bool {
        section_distance <= PoiStorage::MAX_VILLAGE_DISTANCE
            && self.sections_to_village(SectionPos::of(pos)) <= section_distance
    }

    pub fn is_village(&self, pos: &BlockPos) -> bool {
        self.is_close_to_village(pos, 1)
    }

    fn find_lightning_rod(&self, center: BlockPos) -> Option<BlockPos> {
        let (rod, _) = self
            .portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .find_closest_where(center, LIGHTNING_ROD_SEARCH_RADIUS, |poi_type, rod_pos| {
                PoiType::from_name(poi_type) == Some(PoiType::LightningRod)
                    && rod_pos.squared_distance(&center)
                        <= LIGHTNING_ROD_SEARCH_RADIUS * LIGHTNING_ROD_SEARCH_RADIUS
                    && rod_pos.0.y
                        == self.get_heightmap_height(WorldSurface, rod_pos.0.x, rod_pos.0.z)
            })?;
        Some(rod.up())
    }

    pub fn get_world_age(&self) -> i64 {
        self.level_time.published().world_age.load(Relaxed)
    }

    /// Vanilla `MinecraftServer.forceGameTimeSynchronization`.
    ///
    /// Broadcasts current overworld `getGameTime()` with an empty clock map.
    /// Must run before [`crate::world::time::LevelTime::tick`]: the client
    /// already advanced to this number in `ClientLevel.tickTime()`. Sending the
    /// post-increment value, or a clock snapshot, makes `getGameTime()` hold
    /// for two client ticks, so `Entity.limitPistonMovement` does not reset
    /// `pistonDeltas` and clips the second honey/piston step at ±0.51.
    pub fn force_game_time_synchronization(&self, server: &Server) {
        let level_time = self
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        level_time.send_game_time_sync(server);
    }

    pub fn get_time_of_day(&self) -> i64 {
        self.level_time.published().time_of_day.load(Relaxed)
    }

    pub fn set_time_of_day(&self, time: i64) {
        let level_time = {
            let mut guard = self
                .level_time
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.set_time(time);
            guard.clone()
        };
        level_time.send_time(self);
    }

    /// Whether the rain is strong enough to count, which lags behind the weather flag.
    pub fn is_raining(&self) -> bool {
        self.can_have_weather() && self.weather.published().raining.load(Relaxed)
    }

    /// The raining and thundering flags as set, which `/weather` and plugins change.
    pub fn weather_flags(&self) -> (bool, bool) {
        let weather = self
            .weather
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (weather.raining, weather.thundering)
    }

    pub fn is_raining_at(&self, pos: &BlockPos) -> bool {
        if !self.is_raining() {
            return false;
        }
        if self.get_heightmap_height(MotionBlocking, pos.0.x, pos.0.z) + 1 > pos.0.y {
            return false;
        }
        self.can_see_sky(pos)
            && self
                .get_biome(pos)
                .weather
                .is_rain_at(pos.0.x, pos.0.y, pos.0.z, self.sea_level)
    }

    pub fn has_precipitation_at(&self, pos: &BlockPos) -> bool {
        if !self.is_raining() {
            return false;
        }
        if self.get_heightmap_height(MotionBlocking, pos.0.x, pos.0.z) + 1 > pos.0.y {
            return false;
        }
        self.can_see_sky(pos) && self.get_biome(pos).weather.has_precipitation()
    }

    /// Block check matches vanilla `ServerGamePacketListenerImpl.noBlocksAround` (inflated by
    /// `0.0625`, expanded `0.55` downward). The entity scan below the subject's feet stands in
    /// for vanilla's server-side `verticalCollisionBelow` on collidable entities (boats, shulkers,
    /// happy ghasts) and on solid boxes.
    #[must_use]
    pub fn no_blocks_around(&self, subject: &dyn EntityBase, bb: BoundingBox) -> bool {
        let inflated = bb.expand_all(0.0625);
        let check_box = BoundingBox::new(
            Vector3::new(inflated.min.x, inflated.min.y - 0.55, inflated.min.z),
            inflated.max,
        );
        let min = BlockPos::floored_v(check_box.min);
        let max = BlockPos::floored_v(check_box.max);
        if !self.has_chunks_at(min.0.x, min.0.z, max.0.x, max.0.z) {
            return false;
        }
        for pos in BlockPos::iterate(min, max) {
            if !self.get_block_state(&pos).is_air() {
                return false;
            }
        }
        let support_top = bb.min.y + 0.0625;
        let support_box = BoundingBox::new(
            Vector3::new(bb.min.x, check_box.min.y, bb.min.z),
            Vector3::new(bb.max.x, support_top, bb.max.z),
        );
        if (self.solid_boxes).any(&support_box, |bounds| bounds.max.y <= support_top) {
            return false;
        }
        let subject_id = subject.get_entity().entity_id;
        for other in self
            .entity_index
            .query_collidable(&self.entities, &support_box)
        {
            if other.get_entity().entity_id != subject_id && other.is_collidable(Some(subject)) {
                let other_bb = other.get_entity().bounding_box.load();
                if other_bb.max.y <= support_top && other_bb.intersects(&support_box) {
                    return false;
                }
            }
        }
        true
    }

    pub fn set_raining(&self, raining: bool) {
        if let Some(server) = self.server.upgrade() {
            let world_arc = server.get_world_from_dimension(&self.dimension);
            let mut event =
                crate::plugin::api::events::world::weather_change::WeatherChangeEvent::new(
                    world_arc, raining,
                );
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
        }
        let mut weather = self
            .weather
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if weather.raining != raining {
            let thunder = weather.thundering;
            weather.set_weather_parameters(self, 0, 0, raining, thunder);
        }
    }

    /// Whether the thunderstorm is strong enough to count. Thunder only does while it rains.
    pub fn is_thundering(&self) -> bool {
        self.can_have_weather() && self.weather.published().thundering.load(Relaxed)
    }

    fn can_have_weather(&self) -> bool {
        dimension_has_weather(&self.dimension)
    }

    pub fn set_thundering(&self, thundering: bool) {
        if let Some(server) = self.server.upgrade() {
            let world_arc = server.get_world_from_dimension(&self.dimension);
            let mut event =
                crate::plugin::api::events::world::weather_change::ThunderChangeEvent::new(
                    world_arc, thundering,
                );
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
        }
        let mut weather = self
            .weather
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if weather.thundering != thundering {
            let raining = weather.raining;
            weather.set_weather_parameters(self, 0, 0, raining, thundering);
        }
    }

    /// Lets plugins choose where the player spawns. Keeps `position` when they cancel the event
    /// or choose a position outside the world.
    async fn fire_spawn_location_event(
        server: &Arc<Server>,
        player: &Arc<Player>,
        position: Vector3<f64>,
    ) -> Vector3<f64> {
        let event = PlayerSpawnLocationEvent::new(player.clone(), position);
        let event = server.plugin_manager.fire(server, event).await;
        if event.cancelled {
            return position;
        }
        let chosen = event.spawn_pos;
        if chosen.x.is_finite()
            && chosen.y.is_finite()
            && chosen.z.is_finite()
            && Self::is_valid(BlockPos::floored_v(chosen))
        {
            return chosen;
        }
        warn!(
            "Ignoring invalid spawn position {chosen:?} from a plugin for {}",
            player.gameprofile.name
        );
        position
    }

    /// Gets the y position of the first non air block from the top down
    pub fn get_top_block(&self, position: Vector2<i32>) -> i32 {
        let chunk_pos = Vector2::new(position.x >> 4, position.y >> 4);
        let relative_x = (position.x & 15) as usize;
        let relative_z = (position.y & 15) as usize;

        self.level
            .read_chunk_sync(&chunk_pos, |chunk| {
                let height = chunk
                    .heightmap
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(
                        ChunkHeightmapType::WorldSurface,
                        position.x,
                        position.y,
                        self.dimension.min_y,
                    );

                if height >= self.dimension.min_y {
                    return height;
                }

                for y in (self.dimension.min_y..self.dimension.min_y + self.dimension.height).rev()
                {
                    if let Some(block_id) = chunk
                        .section
                        .get_block_absolute_y(relative_x, y, relative_z)
                        && !is_air(block_id)
                    {
                        return y;
                    }
                }
                self.dimension.min_y
            })
            .unwrap_or(self.dimension.min_y)
    }

    /// Vanilla `Level.getHeight`: the Y above the highest block of the column that counts for
    /// `height_map`, or the bottom of the world if no block does. `None` if the chunk isn't loaded.
    #[must_use]
    pub fn get_height(&self, height_map: HeightMap, x: i32, z: i32) -> Option<i32> {
        let ocean_floor = matches!(height_map, HeightMap::OceanFloor | HeightMap::OceanFloorWg);
        let stored_type = match height_map {
            HeightMap::WorldSurface | HeightMap::WorldSurfaceWg => WorldSurface,
            HeightMap::MotionBlockingNoLeaves => ChunkHeightmapType::MotionBlockingNoLeaves,
            // OCEAN_FLOOR isn't stored. It is MOTION_BLOCKING without fluids, so never above it.
            HeightMap::MotionBlocking | HeightMap::OceanFloor | HeightMap::OceanFloorWg => {
                MotionBlocking
            }
        };
        let min_y = self.dimension.min_y;

        self.level
            .read_chunk_sync(&Vector2::new(x >> 4, z >> 4), |chunk| {
                let stored = chunk
                    .heightmap
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(stored_type, x, z, min_y);
                // A missing heightmap reads as an empty column, so look at all of it.
                let top = if stored < min_y {
                    min_y + self.dimension.height - 1
                } else {
                    stored
                };
                (min_y..=top)
                    .rev()
                    .find(|&y| {
                        chunk
                            .section
                            .get_block_absolute_y((x & 15) as usize, y, (z & 15) as usize)
                            .is_some_and(|id| {
                                let state = BlockState::from_id(id);
                                if ocean_floor {
                                    ProtoChunk::counts_for_heightmap(
                                        height_map,
                                        state,
                                        state.id.to_block_id(),
                                    )
                                } else {
                                    stored_type.is_opaque(state)
                                }
                            })
                    })
                    .map_or(min_y, |y| y + 1)
            })
    }

    pub fn get_heightmap_height(&self, height_map: ChunkHeightmapType, x: i32, z: i32) -> i32 {
        let chunk_pos = Vector2::new(x >> 4, z >> 4);
        self.level
            .read_chunk_sync(&chunk_pos, |chunk| {
                chunk
                    .heightmap
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(height_map, x, z, self.min_y)
            })
            .unwrap_or(self.min_y)
    }

    #[allow(clippy::too_many_lines)]
    pub async fn spawn_bedrock_player(
        &self,
        base_config: &BasicConfiguration,
        player: Arc<Player>,
        server: &Arc<Server>,
    ) {
        static CREATIVE_CONTENT: std::sync::OnceLock<(
            Vec<CreativeGroupInfoPayload>,
            Vec<CreativeItemEntryPayload>,
        )> = std::sync::OnceLock::new();

        let level_info = server.level_info.load();
        let (rain_level, lightning_level) = {
            let weather = self
                .weather
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (weather.rain_level, weather.thunder_level)
        };
        let runtime_id = player.entity_id() as u64;
        let (position, yaw, pitch) = if player.has_played_before.load(Ordering::Relaxed) {
            let position = player.position();
            let yaw = player.get_entity().yaw.load(); //info.spawn_angle;
            let pitch = player.get_entity().pitch.load();

            (position, yaw, pitch)
        } else {
            self.find_world_spawn().await
        };
        let position = Self::fire_spawn_location_event(server, &player, position).await;

        // Keep the server-side transform aligned with the StartGame position. In
        // particular, this ensures an early disconnect persists the real spawn.
        player.living_entity.entity.set_pos(position);
        player.living_entity.entity.set_rotation(yaw, pitch);
        player.living_entity.entity.last_pos.store(position);
        player.has_played_before.store(true, Ordering::Release);

        // Todo make the data less spread
        let level_settings = LevelSettings {
            seed: self.level.seed.0,
            spawn_biome_type: 0,
            custom_biome_name: String::new(),
            dimension: VarInt(self.dimension.bedrock_id()),
            generator_type: VarInt(1),
            world_gamemode: server
                .defaultgamemode
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .gamemode
                .into(),
            hardcore: base_config.hardcore,
            difficulty: VarInt(level_info.difficulty as i32),
            spawn_position: BlockPos::new(
                level_info.spawn_x,
                level_info.spawn_y,
                level_info.spawn_z,
            ),
            has_achievements_disabled: false,
            editor_world_type: VarInt(0),
            is_created_in_editor: false,
            is_exported_from_editor: false,
            editor_level_migration_version: 0,
            day_cycle_stop_time: VarInt(-1),
            education_edition_offer: VarUInt(0),
            has_education_features_enabled: false,
            education_product_id: String::new(),
            rain_level,
            lightning_level,
            has_confirmed_platform_locked_content: false,
            was_multiplayer_intended: true,
            was_lan_broadcasting_intended: true,
            xbox_live_broadcast_setting: GamePublishSetting::Public,
            platform_broadcast_setting: GamePublishSetting::Public,
            // "Allow Cheats" of a world is for somebody who plays alone, and without it a client
            // sends no command at all. On a server, the permission of each command decides.
            commands_enabled: true,
            is_texture_packs_required: false,
            rule_data: Vec::new(),
            experiments: Experiments {
                toggles: Vec::new(),
                experiments_ever_toggled: false,
            },
            bonus_chest: false,
            has_start_with_map_enabled: false,
            // TODO Bedrock permission level are different
            permission_level: 2,
            server_simulation_distance: server
                .advanced_config
                .networking
                .bedrock
                .simulation_distance
                .get()
                .into(),
            has_locked_behavior_pack: false,
            has_locked_resource_pack: false,
            is_from_locked_world_template: false,
            is_using_msa_gamertags_only: false,
            is_from_world_template: false,
            is_world_template_option_locked: false,
            is_only_spawning_v1_villagers: false,
            is_disabling_personas: false,
            is_disabling_custom_skins: false,
            emote_chat_muted: false,
            game_version: CURRENT_BEDROCK_MC_VERSION.into(),
            limited_world_width: 0,
            limited_world_height: 0,
            new_nether: true,
            edu_shared_uri_button_name: String::new(),
            edu_shared_uri_link_uri: String::new(),
            override_force_experimental_gameplay_has_value: false,
            chat_restriction_level: 0,
            disable_player_interactions: false,
            server_editor_connection_policy: VarInt(0),
            allow_anonymous_block_drops_in_editor_worlds: false,
        };
        drop(level_info);

        let Some(client) = player.client.bedrock() else {
            return;
        };

        let pack = client.built_in_pack.load_full();
        let own_blocks = (pack.iter())
            .flat_map(|pack| custom_blocks::in_language(&pack.block_definitions, player.locale()));
        let start_game = CStartGame {
            entity_id: VarLong(runtime_id as _),
            runtime_entity_id: VarULong(runtime_id),
            player_gamemode: player.gamemode.load().into(),
            // Bedrock represents the local player at eye height; Puffkin stores feet position.
            position: Vector3::new(
                position.x as f32,
                position.y as f32 + player.get_entity().entity_type.eye_height,
                position.z as f32,
            ),
            pitch,
            yaw,
            level_settings,
            level_id: String::new(),
            level_name: "Puffkin world".to_string(),
            premium_world_template_id: String::new(),
            is_trial: false,
            // Vanilla rewind window so a tick-tagged `SetActorMotion` can replay a jump
            rewind_history_size: VarInt(40),
            server_authoritative_block_breaking: true,
            current_level_time: self.get_world_age() as _,
            enchantment_seed: VarInt(0),
            block_properties: custom_blocks::BLOCKS_OF_THE_GAME
                .iter()
                .cloned()
                .chain(own_blocks)
                .collect(),
            // TODO Make this unique
            multiplayer_correlation_id: Uuid::default().to_string(),
            enable_itemstack_net_manager: true,
            server_version: "Puffkin Rust Server".to_string(),
            compound_id: 10,
            compound_len: VarUInt(0),
            compound_end: 0,
            block_registry_checksum: 0,
            world_template_id: Uuid::nil(),
            enable_clientside_generation: false,
            blocknetwork_ids_are_hashed: true,
            server_auth_sounds: true,
            server_join_information: None,
            telemetry: ServerTelemetryData {
                server_id: String::new(),
                scenario_id: String::new(),
                world_id: String::new(),
                owner_id: String::new(),
            },
        };
        client.send_packet(&CJigsawStructureData).await;
        client.send_packet(&CVoxelShapes).await;
        if let Ok(data) = client.serialize_packet(&start_game) {
            client.send_game_packet(data).await;
        }

        for schema in [
            CActorPropertySchema::creaking(),
            DisplayEntity::property_schema(),
        ] {
            if let Ok(data) = client.serialize_packet(&schema) {
                client.send_game_packet(data).await;
            }
        }
        let mobs = pack.as_ref().map_or(&[][..], |pack| &pack.mobs);
        if let Some(actors) = actor_identifiers(mobs)
            && let Ok(data) = client.serialize_packet(&actors)
        {
            client.send_game_packet(data).await;
        }

        if let Ok(data) = client.serialize_packet(&CBiomeDefinitionList) {
            client.send_game_packet(data).await;
        }
        if let Ok(data) = client.serialize_packet(&crate::entity::player::camera::presets()) {
            client.send_game_packet(data).await;
        }

        let custom_items = pack.as_ref().map_or(&[][..], |pack| &pack.items);
        let mapped_items = client.offered_packs.load().items;
        let custom_items = custom_items::definitions(custom_items, mapped_items, player.locale());
        let item_registry = CItemRegistry {
            items: BedrockItem::ALL_BEDROCK_ITEMS
                .iter()
                .map(|b| ItemData {
                    item_name: b.registry_key.into(),
                    item_id: b.id,
                    is_component_based: b.component_based,
                    item_version: VarInt::from(match b.version {
                        BedrockItemVersion::Legacy => 0,
                        BedrockItemVersion::DataDriven => 1,
                        BedrockItemVersion::None => 2,
                    }),
                    component_data: b.definition_components.into(),
                })
                .chain(custom_items)
                .chain(
                    pack.iter()
                        .flat_map(|pack| custom_blocks::items(&pack.blocks)),
                )
                .collect::<Vec<_>>(),
        };
        if let Ok(data) = client.serialize_packet(&item_registry) {
            client.send_game_packet(data).await;
        }

        let (groups, entries) = CREATIVE_CONTENT.get_or_init(|| {
            let groups = puffkin_data::bedrock_creative::CREATIVE_GROUPS
                .iter()
                .map(|g| {
                    let creative_category = match g.category {
                        1 => CreativeCategory::Construction,
                        2 => CreativeCategory::Nature,
                        3 => CreativeCategory::Equipment,
                        4 => CreativeCategory::Items,
                        5 => CreativeCategory::ItemCommandOnly,
                        _ => CreativeCategory::Undefined,
                    };
                    let icon_item = if g.icon_item_id != 0 {
                        NetworkItemDescriptor {
                            id: VarInt::from(g.icon_item_id),
                            stack_size: 1,
                            aux_value: VarUInt(g.icon_item_aux_value),
                            block_runtime_id: VarInt(0),
                            nbt_data: puffkin_nbt::Nbt::default(),
                            place_on_blocks: Vec::new(),
                            destroy_blocks: Vec::new(),
                            shield_blocking_tick: 0,
                        }
                    } else {
                        NetworkItemDescriptor::default()
                    };

                    CreativeGroupInfoPayload {
                        creative_category,
                        name: g.name.to_string(),
                        group_icon_item: icon_item,
                    }
                })
                .collect::<Vec<_>>();

            let entries = puffkin_data::bedrock_creative::CREATIVE_ENTRIES
                .iter()
                .enumerate()
                .map(|(i, e)| CreativeItemEntryPayload {
                    id: VarUInt((i + 1) as u32),
                    item: NetworkItemDescriptor {
                        id: VarInt::from(e.item_id),
                        stack_size: 1,
                        aux_value: VarUInt(e.item_aux_value),
                        block_runtime_id: VarInt(0),
                        nbt_data: puffkin_nbt::Nbt::default(),
                        place_on_blocks: Vec::new(),
                        destroy_blocks: Vec::new(),
                        shield_blocking_tick: 0,
                    },
                    group_index: VarUInt(e.group_index),
                })
                .collect::<Vec<_>>();

            (groups, entries)
        });
        let creative_content = CCreativeContent { groups, entries };
        if let Ok(data) = client.serialize_packet(&creative_content) {
            client.send_game_packet(data).await;
        }

        if let Some(data) = client.serialize_recipes(&server.recipe_manager.recipes()) {
            client.send_game_packet(data).await;
        }

        player.on_screen_handler_opened(&player.player_screen_handler);

        {
            let mut abilities = player
                .abilities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            abilities.set_for_gamemode(player.gamemode.load());
        };

        let entity = &player.get_entity();
        let metadata = entity.bedrock_metadata();

        let actor_data = CSetActorData {
            target_runtime_id: VarULong(runtime_id),
            actor_data: metadata,
            synced_properties: PropertySyncData {
                int_entries_list: HashMap::new(),
                float_entries_list: HashMap::new(),
            },
            tick: VarULong(0),
        };
        if let Ok(data) = client.serialize_packet(&actor_data) {
            client.send_game_packet(data).await;
        }
        player.send_abilities_update();

        {
            let command_dispatcher = server.command_dispatcher.load();
            client_suggestions::send_bedrock_commands_packet(&player, server, &command_dispatcher);
        };

        client
            .enqueue_client_packet(&CUpdateAttributes {
                target_runtime_id: VarULong(runtime_id),
                attribute_list: vec![
                    AttributeData {
                        min_value: 0.0,
                        max_value: 3.402_823_5E38,
                        current_value: 0.1,
                        default_min_value: 0.0,
                        default_max_value: 3.402_823_5E38,
                        default_value: 0.1,
                        name: "minecraft:movement".to_string(),
                        modifiers: Vec::new(),
                    },
                    AttributeData {
                        min_value: 0.0,
                        max_value: 3.402_823_5E38,
                        current_value: 0.02,
                        default_min_value: 0.0,
                        default_max_value: 3.402_823_5E38,
                        default_value: 0.02,
                        name: "minecraft:underwater_movement".to_string(),
                        modifiers: Vec::new(),
                    },
                    AttributeData {
                        min_value: 0.0,
                        max_value: 1.0,
                        current_value: 0.08,
                        default_min_value: 0.0,
                        default_max_value: 1.0,
                        default_value: 0.08,
                        name: "minecraft:gravity".to_string(),
                        modifiers: Vec::new(),
                    },
                    AttributeData {
                        min_value: 0.0,
                        max_value: 400.0,
                        current_value: 400.0,
                        default_min_value: 0.0,
                        default_max_value: 400.0,
                        default_value: 400.0,
                        name: "minecraft:air".to_string(),
                        modifiers: Vec::new(),
                    },
                    AttributeData {
                        min_value: 0.0,
                        max_value: 20.0,
                        current_value: player.living_entity.health.load(),
                        default_min_value: 0.0,
                        default_max_value: 20.0,
                        default_value: 20.0,
                        name: "minecraft:health".to_string(),
                        modifiers: Vec::new(),
                    },
                    AttributeData {
                        min_value: 0.0,
                        max_value: 20.0,
                        current_value: player.hunger_manager.level.load().into(),
                        default_min_value: 0.0,
                        default_max_value: 20.0,
                        default_value: 20.0,
                        name: "minecraft:player.hunger".to_string(),
                        modifiers: Vec::new(),
                    },
                ],
                tick: VarULong(0),
            })
            .await;

        let gameprofile = &player.gameprofile;
        self.broadcast_new_player(&player, Some(gameprofile.id));

        // Vanilla `level.addNewPlayer`: in-range viewers get the spawn from the tracker.
        self.entity_tracker
            .add_entity(&(player.clone() as Arc<dyn EntityBase>), self);

        self.send_player_equipment(&player);
        player
            .living_entity
            .send_current_equipment_attribute_modifiers();

        // Broadcast metadata to Java players so they can correctly interact with the new player
        let skin_parts = player.config.load().skin_parts;

        self.broadcast_skin_parts(
            &[gameprofile.id],
            runtime_id as i32,
            skin_parts,
            &actor_data,
        );

        let players = server.player_list();
        for existing in players.iter().filter(|p| {
            p.gameprofile.id != gameprofile.id && p.tab_list_listed.load(Ordering::Relaxed)
        }) {
            Self::enqueue_bedrock_player_list_entry(
                server,
                client,
                existing,
                &existing.bedrock_player_list(),
            );
        }
        // Actors come from the tracker, in range only.
        self.pair_new_player_with_tracked_entities(&player);

        self.announce_player_join(&player, server, true).await;
    }

    /// Fires the join event after a player has entered this world. Without `show_message` nobody
    /// is told, because the player never left for them.
    pub async fn announce_player_join(
        &self,
        player: &Arc<Player>,
        server: &Arc<Server>,
        show_message: bool,
    ) {
        if let Some(voice_chat) = server.voice_chat.get() {
            voice_chat.player_joined(player);
        }
        let msg_comp = TextComponent::translate_cross(
            translation::java::MULTIPLAYER_PLAYER_JOINED,
            translation::bedrock::MULTIPLAYER_PLAYER_JOINED,
            [TextComponent::text(player.gameprofile.name.clone())],
        )
        .color_named(NamedColor::Yellow);

        let mut event = PlayerJoinEvent::new(player.clone(), msg_comp);
        event = server.plugin_manager.fire(server, event).await;

        if show_message && !event.cancelled {
            server.broadcast_editioned(
                &CSystemChatMessage::new(&event.join_message, false),
                &Self::component_to_bedrock_text(
                    &event.join_message,
                    puffkin_util::translation::Locale::EnUs,
                ),
            );
            info!("{}", event.join_message.to_pretty_console());
        }
    }

    /// Returns `false` if a new player left before they had a position that can be saved.
    #[expect(clippy::too_many_lines)]
    pub async fn spawn_java_player(
        &self,
        base_config: &BasicConfiguration,
        player: &Arc<Player>,
        server: &Arc<Server>,
    ) -> bool {
        let mut dimensions: Vec<ResourceLocation> = server
            .dimensions
            .iter()
            .map(|d| ResourceLocation::from(d.minecraft_name))
            .collect();
        for world in server.worlds.load().iter() {
            let key = world.world_key();
            if !dimensions.iter().any(|known| known == key) {
                dimensions.push(key.to_string());
            }
        }

        // This code follows the vanilla packet order
        let entity_id = player.entity_id();
        let gamemode = player.gamemode.load();
        debug!(
            "spawning player {}, entity id {}",
            player.gameprofile.name, entity_id
        );

        let Some(client) = player.client.java() else {
            return true;
        };
        let last_death_location = player
            .last_death_location
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let session = client
            .resumed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        // After a hot restart, the client still shows this world
        let stays = (session.as_ref()).is_some_and(|session| session.shown_world.is_none());
        let has_new_world = session.as_ref().is_none_or(|session| session.starts_over);
        if let Some(session) = &session
            && !has_new_world
        {
            player.continue_play_session(client, server, session);
            // A plugin may have set them before
            player.send_own_dialog_tags();
        } else {
            if let Some(session) = &session {
                player.start_over(client, session).await;
            }
            let (reduced_debug_info, immediate_respawn, limited_crafting) = {
                let level_info = self.level_info.load();
                let rules = &level_info.game_rules;
                (
                    rules.reduced_debug_info,
                    rules.immediate_respawn,
                    rules.limited_crafting,
                )
            };
            // Send the login packet for our new player
            client
                .send_login(&CLogin::new(
                    entity_id,
                    base_config.hardcore,
                    &dimensions,
                    server
                        .advanced_config
                        .networking
                        .java
                        .max_players
                        .try_into()
                        .unwrap_or(u16::MAX.into()),
                    server
                        .advanced_config
                        .networking
                        .java
                        .view_distance
                        .get()
                        .into(), //  TODO: view distance
                    server
                        .advanced_config
                        .networking
                        .java
                        .simulation_distance
                        .get()
                        .into(), // TODO: sim view dinstance
                    reduced_debug_info,
                    !immediate_respawn,
                    limited_crafting,
                    PlayerSpawnData::new(
                        self.dimension.clone(),
                        biome::hash_seed(self.level.seed.0), // seed
                        gamemode as u8,
                        player
                            .previous_gamemode
                            .load()
                            .map_or(-1, |gamemode| gamemode as i8),
                        false,
                        self.is_flat(),
                        last_death_location,
                        VarInt(player.get_entity().portal_cooldown.load(Ordering::Relaxed) as i32),
                        self.sea_level.into(),
                    )
                    .with_world_name(self.world_key()),
                    server.advanced_config.networking.java.online_mode,
                    // This should stay true even when reports are disabled.
                    // It prevents the annoying popup when joining the server.
                    true,
                ))
                .await;
            if session.is_some() {
                // The client keeps its player on another login and puts them into the new world
                // only with this
                let respawn = CRespawn::new(player.spawn_data(self), CRespawn::KEEP_NOTHING);
                if let Ok(data) = client.serialize_packet(&respawn) {
                    client.send_packet_now(data).await;
                }
                client.send_server_identity(server);
            }
        }
        if server.voice_chat.get().is_some() {
            client
                .send_packet(&CCustomPayload::new(
                    "minecraft:register",
                    voice_chat::channel_registration().as_bytes(),
                ))
                .await;
        }

        // tab list before `level.addNewPlayer`.
        // Java drops a player spawn whose info entry is missing and never retries,
        // so this must precede entity tracking and the first chunks.
        self.broadcast_new_player(player, None);

        let mut players = server.player_list();
        players.retain(|p| p.gameprofile.id != player.gameprofile.id);
        Self::enqueue_java_player_list_snapshot(
            server,
            client,
            &players,
            base_config.allow_chat_reports,
        );

        // Send the current ticking state to the new player so they are in sync.
        server.tick_rate_manager.update_joining_player(player).await;

        // Permissions
        player.send_permission_lvl_update();

        // Difficulty of the world
        player.send_difficulty_update();
        {
            let command_dispatcher = server.command_dispatcher.load();

            client_suggestions::send_c_commands_packet(player, server, &command_dispatcher);
        };
        if client.version.load() < JavaMinecraftVersion::V_1_20_2
            && client.version.load() >= JavaMinecraftVersion::V_1_13
        {
            let tags = puffkin_data::loaded_tags::snapshot();
            let packet = puffkin_protocol::java::client::play::CUpdateTagsPlay::new(&tags);
            client.send_packet(&packet).await;
        }

        let (position, yaw, pitch) = if player.has_played_before.load(Ordering::Relaxed) {
            let position = player.position();
            let yaw = player.get_entity().yaw.load(); //info.spawn_angle;
            let pitch = player.get_entity().pitch.load();

            (position, yaw, pitch)
        } else {
            tokio::select! {
                spawn = self.find_world_spawn() => spawn,
                () = client.await_close_interrupt() => return false,
            }
        };
        let position = if stays {
            position
        } else {
            Self::fire_spawn_location_event(server, player, position).await
        };

        // Load chunks around the real spawn position before teleporting the client there.
        player.living_entity.entity.set_pos(position);
        player.living_entity.entity.set_rotation(yaw, pitch);
        player.living_entity.entity.last_pos.store(position);
        player.has_played_before.store(true, Ordering::Release);
        if !stays
            && !has_new_world
            && let Some(session) = &session
        {
            let center_chunk = player.get_entity().chunk_pos.load();
            tokio::select! {
                _ = self.level.try_get_or_fetch_chunk(center_chunk, |_| ()) => {}
                () = client.await_close_interrupt() => return true,
            }
            Player::unload_shown_world(client, session);
        }
        chunker::update_position(player);
        if !self.send_center_chunk(player).await {
            return true;
        }

        if !stays {
            debug!("Sending player teleport to {}", player.gameprofile.name);
            player.request_teleport(position, yaw, pitch);
        }

        // Vanilla pairs after the teleport; range, watched section and chunk readiness need the spawn position.
        self.pair_new_player_with_tracked_entities(player);

        // Vanilla `level.addNewPlayer`: in-range viewers get the spawn from the tracker.
        self.entity_tracker
            .add_entity(&(player.clone() as Arc<dyn EntityBase>), self);

        // Broadcast metadata to Java players so they can correctly interact with the new player
        let skin_parts = player.config.load().skin_parts;

        self.broadcast_skin_parts(
            &[player.gameprofile.id],
            entity_id,
            skin_parts,
            &CSetActorData {
                target_runtime_id: VarULong(entity_id as u64),
                actor_data: player.get_entity().bedrock_metadata(),
                synced_properties: PropertySyncData {
                    int_entries_list: HashMap::new(),
                    float_entries_list: HashMap::new(),
                },
                tick: VarULong(0),
            },
        );

        // Sync existing players' world-local entity data.
        let id = player.gameprofile.id;
        for existing_player in self
            .players
            .load()
            .iter()
            .filter(|c| c.gameprofile.id != id)
        {
            let config = existing_player.config.load();
            let mut buf = Vec::new();
            {
                let meta = Metadata::new(
                    puffkin_data::tracked_data::player::PLAYER_MODE_CUSTOMISATION,
                    config.skin_parts,
                );
                let _ = meta.write(&mut buf, &CURRENT_MC_VERSION);
            };
            {
                let meta = Metadata::new(
                    puffkin_data::tracked_data::player::PLAYER_MODE_CUSTOMIZATION_ID,
                    config.skin_parts,
                );
                let _ = meta.write(&mut buf, &CURRENT_MC_VERSION);
            };
            drop(config);
            // END
            buf.put_u8(255);
            client
                .enqueue_client_packet(&CSetEntityMetadata::new(
                    existing_player.get_entity().entity_id.into(),
                    buf.into(),
                ))
                .await;

            {
                let held_item = existing_player.inventory.held_item();
                let equipment_list = {
                    let mut equipment_list =
                        vec![(EquipmentSlot::MAIN_HAND.discriminant(), held_item.clone())];

                    let equipment_guard = existing_player
                        .inventory
                        .entity_equipment
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    for (slot, item_stack) in &equipment_guard.equipment {
                        equipment_list.push((slot.discriminant(), item_stack.clone()));
                    }
                    equipment_list
                };

                let equipment: Vec<(i8, ItemStackSerializer)> = equipment_list
                    .iter()
                    .map(|(slot, stack)| (*slot, ItemStackSerializer::from(stack.clone())))
                    .collect();

                let je_packet = CSetEquipment::new(existing_player.entity_id().into(), equipment);

                let known_items = player.client.known_bedrock_items();
                let be_mob_equipment = puffkin_protocol::bedrock::client::CMobEquipment {
                    target_runtime_id: (existing_player.entity_id() as u64).into(),
                    item: known_items.stack(&held_item),
                    slot: 0,
                    selected_slot: 0,
                    container_id: 0,
                };

                player
                    .client
                    .enqueue_packet_editioned(&je_packet, &be_mob_equipment)
                    .await;
            }
        }
        player.send_client_information();

        // A resumed client may have changed these meanwhile and already sees its chunks.
        if !stays {
            player.send_abilities_update();

            // Sync selected slot
            player.enqueue_set_held_item_packet(&CSetSelectedSlot::new(
                player.get_inventory().get_selected_slot() as i8,
            ));

            if has_new_world && client.version.load() >= JavaMinecraftVersion::V_1_20_2 {
                // Start waiting for level chunks. Sets the "Loading Terrain" screen (Added in 1.20.2)
                debug!("Sending waiting chunks to {}", player.gameprofile.name);
                client
                    .send_packet(&CGameEvent::new(GameEvent::StartWaitingChunks, 0.0))
                    .await;
            }
        }

        self.worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .init_client(client);

        // Sends initial time
        player.send_time(self);

        // Sends initial scoreboard state
        server.initialize_scoreboard(player);

        let (spawn_block_pos, yaw, pitch, spawn_dimension) = {
            let level_info_lock = self.level_info.load();
            (
                BlockPos::new(
                    level_info_lock.spawn_x,
                    level_info_lock.spawn_y,
                    level_info_lock.spawn_z,
                ),
                level_info_lock.spawn_yaw,
                level_info_lock.spawn_pitch,
                level_info_lock.spawn_dimension.clone(),
            )
        };

        client
            .send_packet(&CPlayerSpawnPosition::new(
                spawn_block_pos,
                yaw,
                pitch,
                spawn_dimension,
            ))
            .await;

        // A resumed client still shows the weather of the previous process or server.
        self.send_weather(player, session.is_some());

        // Clients without a configuration phase, and packs that changed since then
        client.update_resource_packs(server).await;

        let player_bossbars = server
            .bossbars
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_player_bars(&player.gameprofile.id)
            .map(|bars| bars.into_iter().cloned().collect::<Vec<_>>());
        if let Some(bossbars) = player_bossbars {
            for bossbar in &bossbars {
                player.send_bossbar(bossbar);
            }
        }

        player.on_screen_handler_opened(&player.player_screen_handler);

        player.send_active_effects();
        player.breath_manager.send_air_supply(player);
        self.send_player_equipment(player);
        player
            .living_entity
            .send_current_equipment_attribute_modifiers();
        send_all_attributes_for_living(&player.living_entity);

        if let crate::net::ClientPlatform::Java(java_client) = player.client.as_ref()
            && java_client.version.load() >= JavaMinecraftVersion::V_1_21_2
        {
            let all_recipes = server.recipe_manager.recipes();
            if stays {
                player.note_open_recipe_book(server);
            }
            // Menus need this packet even when the recipe book is turned off.
            if let Ok(recipes) = crate::server::recipe::encode_update_recipes(&all_recipes)
                && let Ok(data) = java_client.serialize_packet(&CUpdateRecipes::new(&recipes))
            {
                java_client.send_packet_now(data).await;
            }
            if server.advanced_config.recipe.send_recipes {
                if !stays
                    && let Ok(data) =
                        java_client.serialize_packet(&CRecipeBookSettings::default_closed())
                {
                    java_client.send_packet_now(data).await;
                }
                let add_packet = CRecipeBookGive::all(&all_recipes, true);
                if let Ok(data) = java_client.serialize_packet(&add_packet) {
                    java_client.send_packet_now(data).await;
                }
            }
        }
        let voice_chat = session.as_ref().is_some_and(|session| session.voice_chat);
        self.announce_player_join(player, server, !stays).await;
        client.remove_packs_of_previous_server().await;
        if let Some(session) = session {
            player.finish_resuming(client, server, *session);
        }
        if voice_chat && let Some(voice) = server.voice_chat.get() {
            voice.connect(server, player);
        }
        true
    }

    fn send_player_equipment(&self, from: &Player) {
        let held_item = from.inventory.held_item();
        let mut equipment_list = vec![(EquipmentSlot::MAIN_HAND.discriminant(), held_item.clone())];

        let equipment_guard = from
            .inventory
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (slot, item_stack) in &equipment_guard.equipment {
            equipment_list.push((slot.discriminant(), item_stack.clone()));
        }
        drop(equipment_guard);

        let equipment: Vec<(i8, ItemStackSerializer)> = equipment_list
            .iter()
            .map(|(slot, stack)| (*slot, ItemStackSerializer::from(stack.clone())))
            .collect();
        let je_packet = CSetEquipment::new(from.entity_id().into(), equipment);

        let off_hand_item = from
            .inventory
            .get_slot(puffkin_inventory::player::player_inventory::PlayerInventory::OFF_HAND_SLOT);
        let living = &from.living_entity;
        self.send_to_tracking_players(from.get_entity(), &je_packet);
        for (stack, container_id) in [(&held_item, 0), (&off_hand_item, 119)] {
            self.send_items_to_tracking_players_bedrock(from.get_entity(), |known_items| {
                living.bedrock_hand_packet(stack, container_id, known_items)
            });
        }
        self.send_items_to_tracking_players_bedrock(from.get_entity(), |known_items| {
            living.bedrock_armor_packet(&[], known_items)
        });
    }

    pub fn send_world_info(&self, player: &Arc<Player>) {
        if let ClientPlatform::Java(client) = player.client.as_ref() {
            self.worldborder
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .init_client(client);
        }

        player.send_time(self);
        self.send_weather(player, false);

        // TODO: World spawn (compass stuff)

        if let ClientPlatform::Java(client) = player.client.as_ref()
            && client.version.load() >= JavaMinecraftVersion::V_1_20_2
        {
            player.try_send_client_packet(&CGameEvent::new(GameEvent::StartWaitingChunks, 0.0));
        }

        player.send_client_information();
        // The client just re-created the player entity (respawn or dimension change), so
        // it dropped its entity data; push it again or things like the second skin layer
        // stay hidden until the next change.
        player.get_entity().refresh_synced_data();

        chunker::update_position(player);
        // Update commands
    }

    /// The weather part of vanilla `PlayerList.sendLevelInfo`.
    fn send_weather(&self, player: &Player, even_if_clear: bool) {
        let (is_raining, rain_level, thunder_level) = {
            let weather = self
                .weather
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                self.can_have_weather() && weather.raining,
                weather.rain_level.clamp(0.0, 1.0),
                weather.thunder_level.clamp(0.0, 1.0),
            )
        };
        if !is_raining && !even_if_clear {
            return;
        }
        let event = if is_raining {
            GameEvent::BeginRaining
        } else {
            GameEvent::EndRaining
        };
        player.try_send_client_packet(&CGameEvent::new(event, 0.0));
        // After the event, which sets the level to the start of a transition.
        player.try_send_client_packet(&CGameEvent::new(GameEvent::RainLevelChange, rain_level));
        player.try_send_client_packet(&CGameEvent::new(
            GameEvent::ThunderLevelChange,
            thunder_level,
        ));
    }

    pub fn explode(
        self: &Arc<Self>,
        position: Vector3<f64>,
        power: f32,
        interaction: ExplosionInteraction,
    ) {
        let explosion = Explosion::new(power, position, self.get_block_interaction(interaction));
        self.run_explosion(&explosion);
    }

    /// Explodes at `position` with `source` as the entity that exploded.
    pub fn explode_from(
        self: &Arc<Self>,
        source: &dyn EntityBase,
        position: Vector3<f64>,
        power: f32,
        interaction: ExplosionInteraction,
    ) {
        let explosion = Explosion::new(power, position, self.get_block_interaction(interaction))
            .with_source(source);
        self.run_explosion(&explosion);
    }

    pub fn explode_with_calculator(
        self: &Arc<Self>,
        position: Vector3<f64>,
        power: f32,
        interaction: ExplosionInteraction,
        damage_calculator: Option<Arc<dyn ExplosionDamageCalculator>>,
    ) {
        let mut explosion =
            Explosion::new(power, position, self.get_block_interaction(interaction));
        if let Some(calc) = damage_calculator {
            explosion = explosion.with_damage_calculator(calc);
        }
        self.run_explosion(&explosion);
    }

    #[must_use]
    pub fn get_block_interaction(&self, interaction: ExplosionInteraction) -> BlockInteraction {
        let game_rules = &self.level_info.load().game_rules;
        match interaction {
            ExplosionInteraction::None => BlockInteraction::Keep,
            ExplosionInteraction::Block => {
                Self::get_destroy_type(game_rules.block_explosion_drop_decay)
            }
            ExplosionInteraction::Mob => {
                if game_rules.mob_griefing {
                    Self::get_destroy_type(game_rules.mob_explosion_drop_decay)
                } else {
                    BlockInteraction::Keep
                }
            }
            ExplosionInteraction::Tnt => {
                Self::get_destroy_type(game_rules.tnt_explosion_drop_decay)
            }
            ExplosionInteraction::Trigger => BlockInteraction::TriggerBlock,
        }
    }

    #[must_use]
    pub const fn get_destroy_type(drop_decay: bool) -> BlockInteraction {
        if drop_decay {
            BlockInteraction::DestroyWithDecay
        } else {
            BlockInteraction::Destroy
        }
    }

    pub fn run_explosion(self: &Arc<Self>, explosion: &Explosion<'_>) {
        let position = explosion.center();
        let power = explosion.power();
        let Some(block_count) = explosion.explode_inner(self) else {
            return;
        };
        let particle = explosion.particle();
        let sound = IdOr::<SoundEvent>::Id(explosion.sound() as u16);
        for player in self.players.load().iter() {
            if player.position().squared_distance_to_vec(&position) > 4096.0 {
                continue;
            }
            player.try_send_client_packet(&CExplosion::new(
                position,
                power,
                block_count as i32,
                None,
                VarInt(particle as i32),
                sound.clone(),
            ));
        }
    }

    pub(crate) fn despawn_dead_java_player_for_bedrock(&self, subject: &Entity) {
        let Some(player) = self.get_player_by_id(subject.entity_id) else {
            return;
        };
        if matches!(player.client.as_ref(), ClientPlatform::Java(_)) {
            self.broadcast_to_chunk_bedrock(
                subject.chunk_pos.load(),
                &CRemoveActor::new(VarLong(subject.entity_id.into())),
            );
        }
    }

    async fn refresh_java_player_for_bedrock(&self, subject: &Player) {
        if !matches!(subject.client.as_ref(), ClientPlatform::Java(_)) {
            return;
        }

        let remove = CRemoveActor::new(VarLong(subject.entity_id().into()));

        let Some(tracked) = self.entity_tracker.get_tracked_entity(subject.entity_id()) else {
            return;
        };
        for recipient in self.players.load().iter() {
            if tracked.is_seen_by(&recipient.gameprofile.id)
                && let ClientPlatform::Bedrock(client) = recipient.client.as_ref()
            {
                let (player_list, add_player) = subject.bedrock_spawn_packets(client.known_items());
                client.send_packet(&remove).await;
                client.send_packet(&player_list).await;
                client.send_packet(&add_player).await;
                if !subject.tab_list_listed.load(Ordering::Relaxed)
                    && let Ok(data) =
                        client.serialize_packet(&subject.bedrock_player_list_removal())
                {
                    let id = subject.gameprofile.id;
                    client.try_enqueue_packet_data_filtering(
                        data,
                        |_| {
                            let visibility = subject
                                .tab_list_visibility
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            (!subject.tab_list_listed.load(Ordering::Relaxed)).then_some(visibility)
                        },
                        |extra| {
                            entity_tracker::TrackedEntity::without_list_entry(
                                extra,
                                id,
                                CPlayerList::ACTION_REMOVE,
                            )
                        },
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    pub async fn respawn_player(self: &Arc<Self>, player: &Arc<Player>, alive: bool) {
        let last_death_location = player
            .last_death_location
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let data_kept = u8::from(alive);

        let server = self.server.upgrade();
        let default_world = server
            .as_ref()
            .map_or_else(|| self.clone(), |s| s.find_respawn_dimension());

        let keep_inventory = default_world.level_info.load().game_rules.keep_inventory;

        // Get respawn position and dimension
        let (position, yaw, pitch, respawn_dimension) = if let Some(respawn) =
            player.calculate_respawn_point(true).await
        {
            (
                respawn.position,
                respawn.yaw,
                respawn.pitch,
                respawn.dimension,
            )
        } else {
            // No valid respawn point - send notification if player had one set.
            // One in a world that is not loaded counts as none and is kept.
            if player
                .respawn_point
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .is_some_and(|point| {
                    server
                        .as_ref()
                        .is_some_and(|s| s.get_loaded_world(&point.dimension).is_some())
                })
            {
                player
                    .send_client_packet(&CGameEvent::new(GameEvent::NoRespawnBlockAvailable, 0.0))
                    .await;
                let mut guard = player
                    .respawn_point
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(point) = guard.as_ref()
                    && !point.force
                {
                    *guard = None;
                }
            }

            let (position, yaw, pitch) = default_world.find_world_spawn().await;
            (position, yaw, pitch, default_world.dimension.clone())
        };

        let position = match &server {
            Some(server) => Self::fire_spawn_location_event(server, player, position).await,
            None => position,
        };

        // Candidate destination world for a cross-dimension respawn.
        let candidate_world = if respawn_dimension == self.dimension {
            None
        } else {
            server.as_ref().map_or_else(
                || {
                    warn!("Could not get server for cross-dimension respawn");
                    None
                },
                |s| {
                    let worlds = s.worlds.load();
                    worlds
                        .iter()
                        .find(|w| w.dimension == respawn_dimension)
                        .cloned()
                },
            )
        };

        // Fire PlayerChangeWorldEvent (cancellable) before the transfer; it runs before
        // the non-cancellable PlayerRespawnEvent, which observes the resolved world.
        let (resolved_world, position, yaw, pitch) = if let Some(new_world) = candidate_world {
            if let Some(ref s) = server {
                let mut event = PlayerChangeWorldEvent {
                    player: player.clone(),
                    previous_world: self.clone(),
                    new_world: new_world.clone(),
                    position,
                    yaw,
                    pitch,
                    cancelled: false,
                };
                event = s.plugin_manager.fire(s, event).await;

                if event.cancelled {
                    (None, position, yaw, pitch)
                } else {
                    let destination = event.new_world;
                    let position = event.position;
                    let yaw = event.yaw;
                    let pitch = event.pitch;

                    // Skip the transfer if redirected back to the current world.
                    if destination.uuid != self.uuid {
                        if !destination.can_enter_chunk(player, position).await {
                            return;
                        }
                        debug!(
                            "Cross-dimension respawn: {} -> {}",
                            self.dimension.minecraft_name, destination.dimension.minecraft_name
                        );

                        // Detach from the old world before publishing into the new one, so no
                        // observer sees the player in a world whose chunk manager doesn't match.
                        if self.remove_player(player, false).await.is_none() {
                            return;
                        }
                        player.unload_watched_chunks(self).await;
                        player.change_world_chunks(&self.level, &destination);
                        player.living_entity.entity.set_world(destination.clone());
                        destination.players.rcu(|current_list| {
                            let mut new_list = (**current_list).clone();
                            new_list.push(player.clone());
                            new_list
                        });
                        destination.update_sleeping_player_list();
                    }

                    (Some(destination), position, yaw, pitch)
                }
            } else {
                warn!("Server dropped during cross-dimension respawn");
                (None, position, yaw, pitch)
            }
        } else {
            if respawn_dimension != self.dimension {
                warn!(
                    "Target world {:?} not found, using world spawn in {:?}",
                    respawn_dimension, self.dimension
                );
            }
            (None, position, yaw, pitch)
        };

        // Cancelled or unresolved cross-dimension respawns fall back to the current
        // world's spawn below; otherwise the resolved values from the event apply.
        let (target_world, position, yaw, pitch) = resolved_world.as_ref().map_or_else(
            || (self.clone(), position, yaw, pitch),
            |new_world| (new_world.clone(), position, yaw, pitch),
        );

        if target_world.uuid == self.uuid && !target_world.can_enter_chunk(player, position).await {
            return;
        }

        // Notify plugins that the player has respawned (non-cancellable).
        if let Some(server) = self.server.upgrade() {
            server
                .plugin_manager
                .fire(
                    &server,
                    PlayerRespawnEvent::new(
                        player.clone(),
                        self.clone(),
                        target_world.clone(),
                        position,
                        yaw,
                        pitch,
                        alive,
                    ),
                )
                .await;
        }

        // No await until the player stands in the target world: a teleport or change of world
        // in between would be undone.
        player.try_send_client_packet(&CRespawn::new(
            PlayerSpawnData::new(
                target_world.dimension.clone(),
                biome::hash_seed(target_world.level.seed.0),
                player.gamemode.load() as u8,
                player.gamemode.load() as i8,
                false,
                target_world.is_flat(),
                last_death_location,
                VarInt(player.get_entity().portal_cooldown.load(Ordering::Relaxed) as i32),
                target_world.sea_level.into(),
            )
            .with_world_name(target_world.world_key()),
            data_kept,
        ));

        // Inform the client of the default spawn position so the client doesn't
        // fall back to (0, 2, 0) while the world reloads (fixes rubberbanding).
        // This must be sent after the CRespawn packet for proper client positioning.
        let spawn_block_pos = BlockPos(Vector3::new(
            position.x.round() as i32,
            position.y.round() as i32,
            position.z.round() as i32,
        ));
        let bedrock_dimension = target_world.dimension.bedrock_id();
        player.try_enqueue_packet_editioned(
            &CPlayerSpawnPosition::new(
                spawn_block_pos,
                yaw,
                pitch,
                target_world.world_key().to_string(),
            ),
            &puffkin_protocol::bedrock::client::CSetSpawnPosition {
                spawn_position_type:
                    puffkin_protocol::bedrock::client::SpawnPositionType::WorldRespawn,
                block_position: spawn_block_pos,
                dimension_type: bedrock_dimension.into(),
                spawn_block_pos,
            },
        );

        // Vanilla `restartClientLoadTimerAfterRespawn`: invulnerable and still until loaded
        player.set_client_loaded(false);
        let epoch = player.chunk_send_epoch.load(Ordering::Relaxed);
        let kept_inventory = player.kept_inventory.take();
        if !keep_inventory && kept_inventory != Some(true) {
            player.set_experience(0, 0.0, 0);
            // Whoever logged in dead only has what the death left them
            if kept_inventory.is_some() {
                player.inventory.clear();
            }
        }

        player.get_entity().set_pos(position);
        player.get_entity().set_rotation(yaw, pitch);
        player.get_entity().last_pos.store(position);
        // Restore health last so pickups only resume at the respawn position.
        player.living_entity.reset_state();
        // A client that respawns in the tick it died never had its 0 health recorded
        player.last_sent_health.store(-1, Ordering::Relaxed);

        player.send_permission_lvl_update();

        player.hunger_manager.restart();

        // TODO: difficulty, exp bar, status effect

        // Registered after positioning; a same-dimension respawn keeps its client entities.
        if target_world.uuid == self.uuid {
            // Clients never remove a dead entity themselves, so viewers would keep the corpse.
            target_world
                .entity_tracker
                .respawn_entity(&(player.clone() as Arc<dyn EntityBase>), &target_world);
            // Nothing rides the new player entity of the client yet
            let riders = player.get_entity().current_passenger_ids();
            if !riders.is_empty() {
                let vehicle = VarInt(player.entity_id());
                player.try_send_client_packet(&CSetPassengers::new(vehicle, &riders));
            }
        } else {
            target_world.add_arriving_player(player);
            target_world
                .entity_tracker
                .repair_respawned_player(player, &target_world);
        }

        player
            .living_entity
            .send_current_equipment_attribute_modifiers();
        player
            .living_entity
            .apply_and_send_equipment_attribute_modifiers(&[(
                puffkin_data::data_component_impl::EquipmentSlot::MAIN_HAND,
                player.inventory.held_item(),
            )]);
        send_all_attributes_for_living(&player.living_entity);

        // Load chunks and send world info FIRST (before teleport packet)
        target_world.send_world_info(player);
        if target_world.uuid != self.uuid
            && let Some(server) = target_world.server.upgrade()
        {
            // The client keeps the tick state per level, and it rebuilt its level on `Respawn`.
            server.tick_rate_manager.update_joining_player(player).await;
        }
        // A later teleport or change of world decides where the player ends up.
        let superseded = || player.chunk_send_epoch.load(Ordering::Relaxed) != epoch;
        if !superseded() && !target_world.send_center_chunk(player).await {
            return;
        }

        // Send teleport packet after at least the center chunk was delivered
        if !superseded() {
            player.request_teleport(position, yaw, pitch);
        }

        target_world.refresh_java_player_for_bedrock(player).await;
    }

    /// Returns true if enough players are sleeping and we should skip the night.
    pub fn should_skip_night(&self) -> bool {
        let percentage = self.players_sleeping_percentage();
        let status = self
            .sleep_status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        status.are_enough_sleeping(percentage)
            && status.are_enough_deep_sleeping(percentage, &self.players.load())
    }

    fn players_sleeping_percentage(&self) -> i64 {
        self.level_info
            .load()
            .game_rules
            .players_sleeping_percentage
    }

    /// Vanilla `ServerLevel.wakeUpAllPlayers`.
    fn wake_up_all_players(&self) {
        self.sleep_status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove_all_sleepers();
        for player in self.players.load().iter() {
            if player.is_sleeping() {
                player.stop_sleep_in_bed(false, false);
            }
        }
    }

    #[must_use]
    pub fn can_sleep_through_nights(&self) -> bool {
        self.players_sleeping_percentage() <= 100
    }

    /// Recounts sleeping players and announces the change, as vanilla
    /// `ServerLevel.updateSleepingPlayerList` does.
    pub fn update_sleeping_player_list(&self) {
        let players = self.players.load();
        if players.is_empty() {
            return;
        }
        let percentage = self.players_sleeping_percentage();
        let message = {
            let mut status = self
                .sleep_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !status.update(&players) || !self.can_sleep_through_nights() {
                return;
            }
            if status.are_enough_sleeping(percentage) {
                TextComponent::translate(translation::java::SLEEP_SKIPPING_NIGHT, [])
            } else {
                TextComponent::translate(
                    translation::java::SLEEP_PLAYERS_SLEEPING,
                    [
                        TextComponent::text(status.amount_sleeping().to_string()),
                        TextComponent::text(status.sleepers_needed(percentage).to_string()),
                    ],
                )
            }
        };
        for player in players.iter() {
            player.send_system_message_raw(&message, true);
        }
    }

    // NOTE: This function doesn't actually await on anything, it just spawns two tokio tasks
    /// IMPORTANT: Chunks have to be non-empty
    fn spawn_world_entity_chunks(self: &Arc<Self>, player: Arc<Player>, chunks: Vec<Vector2<i32>>) {
        #[cfg(debug_assertions)]
        let inst = std::time::Instant::now();

        // Note: `chunks` originates from `Cylindrical::changed_chunks`, which is
        // already ordered from closest to farthest from center by the precompiled
        // cylindrical chunk view LUT. No re-sorting needed.

        let mut entity_receiver = self.level.receive_entity_chunks(chunks);
        let level = self.level.clone();
        let world = self.clone();

        player.clone().spawn_task(async move {
            'main: loop {
                let recv_result = tokio::select! {
                    () = player.client.await_close_interrupt() => {
                        debug!("Canceling player packet processing");
                        None
                    },
                    recv_result = entity_receiver.recv() => {
                        recv_result
                    }
                };

                let Some((chunk_weak, _first_load)) = recv_result else {
                    break;
                };

                let Some(chunk) = chunk_weak.upgrade() else {
                    continue;
                };

                let position = Vector2::new(chunk.x, chunk.z);

                if !level.is_chunk_watched(&position) {
                    // No longer watched: don't make its entities live. Leave the
                    // serialized data untouched so the normal unload path persists
                    // it as-is (nothing went live, so there is nothing to save).
                    trace!(
                        "Received entity chunk {:?}, but it is no longer watched; leaving it for the unload path",
                        &position
                    );
                    continue 'main;
                }

                if let Some(entities) = world.activate_entity_chunk(&chunk) {
                    for entity in entities {
                        player.try_restore_vehicle(&entity);
                    }
                } else {
                    // Already live for other watchers: pair this player now so
                    // spawn packets and vehicle restore do not wait on a tracker tick.
                    world
                        .entity_tracker
                        .update_player_chunks(&player, &world, &[position]);
                }
            }

            #[cfg(debug_assertions)]
            debug!("Chunks queued after {}ms", inst.elapsed().as_millis());
        });
    }

    /// Keeps loaded entity chunks in range of non-stopped raids from being evicted while
    /// simulation distance holds their block chunks open outside player view distance.
    pub(crate) fn retain_active_raid_entity_chunks(&self, chunks_to_clean: &mut Vec<Vector2<i32>>) {
        if chunks_to_clean.is_empty() {
            return;
        }
        let centers: Vec<Vector2<i32>> = {
            let _raids_tick = self
                .raids_tick_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let raids = self
                .raids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            raids
                .raid_map
                .values()
                .filter(|raid| !raid.is_stopped())
                .map(|raid| raid.center.chunk_position())
                .collect()
        };
        if centers.is_empty() {
            return;
        }
        chunks_to_clean.retain(|pos| {
            let retained = self.level.is_chunk_loaded(pos)
                && centers.iter().any(|center| {
                    (pos.x - center.x).abs() <= raid::RAID_CHUNK_RADIUS
                        && (pos.y - center.y).abs() <= raid::RAID_CHUNK_RADIUS
                });
            if retained {
                // Flush block-entity state into the loaded chunk before tickets can release it.
                self.save_block_entities(*pos);
            }
            !retained
        });
    }

    /// Raids and scheduled ticks can need entities beyond player view distance.
    /// Load asynchronously to avoid re-entering `raids_tick_lock`.
    pub(crate) fn request_entity_chunk(self: &Arc<Self>, pos: Vector2<i32>) {
        if self
            .level
            .get_entity_chunk_sync(&pos)
            .is_some_and(|chunk| chunk.live.load(Ordering::Acquire))
        {
            return;
        }
        {
            let mut pending = self
                .pending_entity_chunks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !pending.insert(pos) {
                return;
            }
        }
        let world = self.clone();
        if self
            .level
            .spawn_task(async move {
                // A refused chunk stays pending: like a failed read in vanilla, it isn't tried
                // again and its scheduled ticks wait.
                let Some(chunk) = world.level.load_entity_chunk(pos).await else {
                    return;
                };
                if world.level.is_chunk_loaded(&pos) {
                    world.activate_entity_chunk(&chunk);
                }
                world
                    .pending_entity_chunks
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&pos);
            })
            .is_none()
        {
            self.pending_entity_chunks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&pos);
        }
    }

    /// Makes saved entities in a loaded chunk live once.
    // TODO: vanilla adds loaded entities between ticks (`processPendingLoads`). Here a task
    // adds them at once, so code running mid-tick, like entity ticks or block ticks in a
    // neighboring chunk, can see them a tick early. Scheduled ticks wait for the next tick.
    pub fn activate_entity_chunk(
        self: &Arc<Self>,
        chunk: &puffkin_world::level::SyncEntityChunk,
    ) -> Option<Vec<Arc<dyn EntityBase>>> {
        let mut data = chunk
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if chunk.live.load(Ordering::Acquire) {
            return None;
        }

        let mut entity_nbts = std::mem::take(&mut *data);
        // Mobs whose pack is gone wait in the records for it to come back.
        let mut missing = Vec::new();
        entity_nbts.retain_mut(|record| !take_missing(record, &mut missing));
        let mut entities = Vec::new();
        for entity_nbt in &entity_nbts {
            let Some(root) = load_entity_from_nbt(entity_nbt, Vector3::default(), self) else {
                continue;
            };
            for entity in self_and_passengers(&root) {
                entity.init_data_tracker();

                entity.clear_motion_on_chunk_load();
                let is_restored_raider = entity
                    .get_mob()
                    .and_then(|mob| mob.as_raider())
                    .is_some_and(|raider| raider.get_raider_data().raid_id.load().is_some());
                if is_restored_raider {
                    let _raids_tick = self
                        .raids_tick_lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if self.add_entity_silent(entity.clone()) {
                        if let Some(raider) = entity.get_mob().and_then(|mob| mob.as_raider()) {
                            raider.register_restored_raid_membership();
                        }
                        entities.push(entity);
                    }
                } else if self.add_entity_silent(entity.clone()) {
                    entities.push(entity);
                }
            }
        }
        chunk.live.store(true, Ordering::Release);
        self.level
            .queue_entity_tick_update(Vector2::new(chunk.x, chunk.z));
        // An in-flight save may still need the dormant records or be flushing them.
        if self.dimension_data_save_lock.try_lock().is_err() {
            *data = entity_nbts;
        }
        data.extend(missing);
        Some(entities)
    }

    /// Gets a `Player` by an entity id
    pub fn get_player_by_id(&self, id: i32) -> Option<Arc<Player>> {
        self.entity_index
            .player_by_id(&self.players.load(), id)
            .inspect(|_| tick_graph::check_reached(id))
    }

    /// Whether a plugin listens to the event.
    pub fn is_observed<E: Payload + 'static>(&self) -> bool {
        has_handlers::<E>(&self.plugin_handlers)
    }

    /// Fires the event built by `event`, or returns `None` without building it when no plugin listens.
    pub fn plugin_event<E: Payload + 'static>(&self, event: impl FnOnce() -> E) -> Option<E> {
        if !self.is_observed::<E>() {
            return None;
        }
        let server = self.server.upgrade()?;
        Some(server.plugin_manager.fire_blocking(&server, event()))
    }

    /// Whether a plugin cancelled the event, see [`Self::plugin_event`].
    pub fn cancelled_by_plugin<E: Payload + Cancellable + 'static>(
        &self,
        event: impl FnOnce() -> E,
    ) -> bool {
        self.plugin_event(event)
            .is_some_and(|event| event.cancelled())
    }

    pub fn get_entity_or_part(&self, id: i32) -> Option<Arc<dyn EntityBase>> {
        self.get_entity_by_id(id)
            .or_else(|| self.entity_index.part_by_id(&self.entities, id))
    }

    /// Gets an entity by an entity id
    pub fn get_entity_by_id(&self, id: i32) -> Option<Arc<dyn EntityBase>> {
        if let Some(entity) = self.entity_index.by_id(&self.entities, id) {
            tick_graph::check_reached(id);
            return Some(entity);
        }
        if let Some(player) = self.entity_index.player_by_id(&self.players.load(), id) {
            tick_graph::check_reached(id);
            return Some(player as Arc<dyn EntityBase>);
        }
        None
    }

    /// Gets a `Player` by a username
    pub fn get_player_by_name(&self, name: &str) -> Option<Arc<Player>> {
        for player in self.players.load().iter() {
            if player.gameprofile.name.eq_ignore_ascii_case(name) {
                return Some(player.clone());
            }
        }
        None
    }

    // Gets all entities at a Box
    pub fn get_all_at_box(&self, aabb: &BoundingBox) -> Vec<Arc<dyn EntityBase>> {
        let mut found = self.get_entities_at_box(aabb);
        let players = self.get_players_at_box(aabb);
        found.extend(
            players
                .into_iter()
                .map(|player| player as Arc<dyn EntityBase>),
        );
        found
    }

    /// [`Self::get_all_at_box`] without `entity`, which mostly is the only one there.
    pub fn get_others_at_box(
        &self,
        entity: &Entity,
        aabb: &BoundingBox,
    ) -> Vec<Arc<dyn EntityBase>> {
        let id = entity.entity_id;
        let mut found = self.entity_index.query_others(&self.entities, aabb, id);
        tick_graph::check_all_reached(&found);
        let players = self.get_players_at_box(aabb).into_iter();
        let others = players.filter(|player| player.entity_id() != id);
        found.extend(others.map(|player| player as Arc<dyn EntityBase>));
        found
    }

    // Gets all non Player entities at a Box
    pub fn get_entities_at_box(&self, aabb: &BoundingBox) -> Vec<Arc<dyn EntityBase>> {
        let found = self.entity_index.query(&self.entities, aabb);
        tick_graph::check_all_reached(&found);
        found
    }

    /// Entities at a box that can block the way of others.
    pub fn get_collidable_at_box(&self, aabb: &BoundingBox) -> Vec<Arc<dyn EntityBase>> {
        let found = self.entity_index.query_collidable(&self.entities, aabb);
        tick_graph::check_all_reached(&found);
        found
    }

    /// Non-player entities at a box whose type passes `matches`, in list order.
    pub fn get_entities_of_type_at_box(
        &self,
        aabb: &BoundingBox,
        matches: impl Fn(&'static EntityType) -> bool,
    ) -> Vec<Arc<dyn EntityBase>> {
        let found = self.entity_index.query_types(&self.entities, aabb, matches);
        tick_graph::check_all_reached(&found);
        found
    }

    // Gets all Player entities at a Box
    pub fn get_players_at_box(&self, aabb: &BoundingBox) -> Vec<Arc<Player>> {
        let found = self.entity_index.query_players(&self.players.load(), aabb);
        for player in &found {
            tick_graph::check_reached(player.entity_id());
        }
        found
    }

    /// Retrieves a player by their unique UUID.
    ///
    /// This function searches the world's active player list for a player with the specified UUID.
    /// If found, it returns an `Arc<Player>` reference to the player. Otherwise, it returns `None`.
    ///
    /// # Arguments
    ///
    /// * `id`: The UUID of the player to retrieve.
    ///
    /// # Returns
    ///
    /// An `Option<Arc<Player>>` containing the player if found, or `None` if not.
    pub fn get_player_by_uuid(&self, id: uuid::Uuid) -> Option<Arc<Player>> {
        self.entity_index
            .player_by_uuid(&self.players.load(), id)
            .inspect(|player| tick_graph::check_reached(player.entity_id()))
    }

    /// Retrieves an entity by their unique UUID.
    ///
    /// This function searches the world's entities for one with the specified UUID.
    /// If found, it returns an `Arc<dyn EntityBase>` reference to that entity. Otherwise, it returns `None`.
    ///
    /// # Arguments
    ///
    /// * `id`: The UUID of the entity to retrieve.
    ///
    /// # Returns
    ///
    /// An `Option<Arc<dyn EntityBase>>` containing the player if found, or `None` if not.
    pub fn get_entity_by_uuid(&self, id: uuid::Uuid) -> Option<Arc<dyn EntityBase>> {
        self.entity_index
            .by_uuid(&self.entities, id)
            .inspect(|entity| tick_graph::check_reached(entity.get_entity().entity_id))
            .or_else(|| {
                self.get_player_by_uuid(id)
                    .map(|player| player as Arc<dyn EntityBase>)
            })
    }

    /// Gets a list of players whose location equals the given position in the world.
    ///
    /// It iterates through the players in the world and checks their location. If the player's location matches the
    /// given position, it will add this to a `Vec` which it later returns. If no
    /// player was found in that position, it will just return an empty `Vec`.
    ///
    /// # Arguments
    ///
    /// * `position`: The position the function will check.
    pub fn get_players_by_pos(&self, position: BlockPos) -> Vec<Arc<Player>> {
        self.players
            .load()
            .iter()
            .filter_map(|player| {
                let player_block_pos = player.get_entity().block_pos.load().0;
                (position.0.x == player_block_pos.x
                    && position.0.y == player_block_pos.y
                    && position.0.z == player_block_pos.z)
                    .then(|| Arc::clone(player))
            })
            .collect::<_>()
    }

    /// Gets the nearby players around a given world position.
    /// It "creates" a sphere and checks if whether players are inside
    /// and returns a `HashMap` where the UUID is the key and the `Player`
    /// object is the value.
    ///
    /// # Arguments
    /// * `pos`: The center of the sphere.
    /// * `radius`: The radius of the sphere. The higher the radius, the more area will be checked (in every direction).
    pub fn get_nearby_players(&self, pos: Vector3<f64>, radius: f64) -> Vec<Arc<Player>> {
        let radius_squared = radius.powi(2);

        self.players
            .load()
            .iter()
            .filter_map(|player| {
                let player_pos = player.get_entity().pos.load();
                (player_pos.squared_distance_to_vec(&pos) <= radius_squared).then(|| {
                    tick_graph::check_reached(player.entity_id());
                    player.clone()
                })
            })
            .collect()
    }

    pub fn get_nearby_entities(
        &self,
        pos: Vector3<f64>,
        radius: f64,
    ) -> HashMap<uuid::Uuid, Arc<dyn EntityBase>> {
        let radius_squared = radius.powi(2);

        self.entities
            .load()
            .iter()
            .filter_map(|entity| {
                let entity_pos = entity.get_entity().pos.load();
                (entity_pos.squared_distance_to_vec(&pos) <= radius_squared).then(|| {
                    tick_graph::check_reached(entity.get_entity().entity_id);
                    (entity.get_entity().entity_uuid, entity.clone())
                })
            })
            .collect()
    }

    /// Closest player that satisfies `predicate`. Unlike [`Self::get_closest_player`], a nearer
    /// player failing the predicate does not hide a farther one that passes it.
    pub fn get_nearest_player(
        &self,
        pos: Vector3<f64>,
        radius: f64,
        predicate: impl Fn(&Arc<Player>) -> bool,
    ) -> Option<Arc<Player>> {
        let distance = |player: &Player| {
            let player_pos = player.get_entity().pos.load();
            player_pos.squared_distance_to_vec(&pos)
        };
        self.players
            .load()
            .iter()
            .filter(|player| distance(player) <= radius.powi(2) && predicate(player))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .inspect(|player| tick_graph::check_reached(player.entity_id()))
            .cloned()
    }

    /// Closest entity that satisfies `predicate`. See [`Self::get_nearest_player`] for why this is
    /// not [`Self::get_closest_entity`] followed by a check.
    pub fn get_nearest_entity(
        &self,
        pos: Vector3<f64>,
        radius: f64,
        entity_types: Option<&[&'static EntityType]>,
        predicate: impl Fn(&Arc<dyn EntityBase>) -> bool,
    ) -> Option<Arc<dyn EntityBase>> {
        self.get_nearby_entities(pos, radius)
            .into_values()
            .filter(|entity| {
                entity_types.is_none_or(|types| types.contains(&entity.get_entity().entity_type))
                    && predicate(entity)
            })
            .min_by(|a, b| {
                a.get_entity()
                    .pos
                    .load()
                    .squared_distance_to_vec(&pos)
                    .total_cmp(&b.get_entity().pos.load().squared_distance_to_vec(&pos))
            })
    }

    pub fn get_closest_player(&self, pos: Vector3<f64>, radius: f64) -> Option<Arc<Player>> {
        self.get_nearest_player(pos, radius, |_| true)
    }

    /// Gets the closest entity to a position, with optional filtering by entity type.
    ///
    /// # Arguments
    ///
    /// * `pos` - The position to search around.
    /// * `radius` - The radius to search within.
    /// * `entity_types` - Optional array of entity types to filter by. If None, all entity types are included.
    ///
    /// # Returns
    ///
    /// The closest entity that matches the filter criteria, or None if no entities are found.
    pub fn get_closest_entity(
        &self,
        pos: Vector3<f64>,
        radius: f64,
        entity_types: Option<&[&'static EntityType]>,
    ) -> Option<Arc<dyn EntityBase>> {
        self.get_nearest_entity(pos, radius, entity_types, |_| true)
    }

    /// Adds entities to the provided [`Vec`] that satisfy a particular condition and are
    /// present in the provided [`BoundingBox`].
    ///
    /// # Arguments
    ///
    /// * `list`: The `Vec` to add to.
    /// * `max_list_capacity`: The maximum capacity of `list` for adding entities. If this limit is reached, no more
    ///   entities will be added to the list. If `list` already reaches this limit, nothing happens.
    /// * `bounding_box`: The bounding box to filter any added entities.
    /// * `predicate`: A predicate function, which has to be `true` for an entity to be added to the list.
    pub fn extend_entities_in_box_where(
        &self,
        list: &mut Vec<Arc<dyn EntityBase>>,
        max_list_capacity: usize,
        bounding_box: BoundingBox,
        predicate: impl Fn(&dyn EntityBase) -> bool,
    ) {
        if list.len() >= max_list_capacity {
            return;
        }
        for player in self
            .entity_index
            .query_players(&self.players.load(), &bounding_box)
        {
            if predicate(player.as_ref()) {
                tick_graph::check_reached(player.entity_id());
                list.push(player);
                if list.len() > max_list_capacity {
                    return;
                }
            }
        }
        for entity in self.entity_index.query(&self.entities, &bounding_box) {
            if predicate(entity.as_ref()) {
                tick_graph::check_reached(entity.get_entity().entity_id);
                list.push(entity);
                if list.len() > max_list_capacity {
                    return;
                }
            }
        }
    }

    /// Adds entities to the provided [`Vec`] that satisfy a particular condition.
    ///
    /// # Arguments
    ///
    /// * `list`: The `Vec` to add to.
    /// * `max_list_capacity`: The maximum capacity of `list` for adding entities. If this limit is reached, no more
    ///   entities will be added to the list. If `list` already reaches this limit, nothing happens.
    /// * `predicate`: A predicate function, which has to be `true` for an entity to be added to the list.
    pub fn extend_entities_where(
        &self,
        list: &mut Vec<Arc<dyn EntityBase>>,
        max_list_capacity: usize,
        predicate: impl Fn(&dyn EntityBase) -> bool,
    ) {
        if list.len() >= max_list_capacity {
            return;
        }
        // Loop the players.
        for player in self.players.load().iter() {
            if !predicate(player.as_ref()) {
                continue;
            }
            tick_graph::check_reached(player.entity_id());
            // We add the player to the list.
            list.push(player.clone());
            // Check if the list is too big.
            if list.len() > max_list_capacity {
                return;
            }
        }
        // Same with entities.
        for entity in self.entities.load().iter() {
            if !predicate(entity.as_ref()) {
                continue;
            }
            tick_graph::check_reached(entity.get_entity().entity_id);
            list.push(entity.clone());
            if list.len() > max_list_capacity {
                return;
            }
            // TODO: Implement ender dragon handling
        }
    }

    /// Adds a player to the world and broadcasts a join message if enabled.
    ///
    /// This function takes a player's UUID and an `Arc<Player>` reference.
    /// It inserts the player into the world's `current_players` map using the UUID as the key.
    /// Additionally, it broadcasts a join message to all connected players in the world.
    ///
    /// # Arguments
    ///
    /// * `player`: An `Arc<Player>` reference to the player object.
    pub fn add_player(&self, player: &Arc<Player>) -> Result<(), String> {
        self.players.rcu(|current_list| {
            let mut new_list = (**current_list).clone();
            new_list.push(player.clone());
            new_list
        });
        self.update_sleeping_player_list();
        // Entity tracking starts in the spawn path, after the tab list reached viewers.
        if matches!(player.client.as_ref(), ClientPlatform::SimulatedPlayer(_)) {
            self.broadcast_new_player(player, Some(player.gameprofile.id));
            self.entity_tracker
                .add_entity(&(player.clone() as Arc<dyn EntityBase>), self);
        }
        Ok(())
    }

    /// Puts `player` into the tab list of `viewer`, or takes it out. Bedrock clients keep
    /// the entry, which holds the skin.
    pub(crate) fn set_tab_list_entry_shown(player: &Player, viewer: &Player, shown: bool) {
        if shown {
            Self::with_tab_list_entry(player, |entry| viewer.try_send_client_packet(entry));
        } else {
            viewer.try_send_client_packet(&CRemovePlayerInfo::new(&[player.gameprofile.id]));
        }
    }

    fn with_tab_list_entry(player: &Player, send: impl FnOnce(&CPlayerInfoUpdate<'_>)) {
        let profile = &player.gameprofile;
        let properties = profile.properties.load();
        let tab_list_name = player.get_tab_list_name();
        let actions = [
            PlayerAction::AddPlayer {
                name: &profile.name,
                properties: &properties,
            },
            PlayerAction::UpdateGameMode(VarInt(player.gamemode.load() as i32)),
            PlayerAction::UpdateListed(player.tab_list_listed.load(Ordering::Relaxed)),
            PlayerAction::UpdateLatency(VarInt(player.tab_list_latency())),
            PlayerAction::UpdateDisplayName(tab_list_name.as_ref()),
            PlayerAction::UpdateListOrder(VarInt(player.tab_list_order.load(Ordering::Relaxed))),
            PlayerAction::UpdateHat(true),
        ];
        let entry = [puffkin_protocol::java::client::play::Player {
            uuid: profile.id,
            actions: &actions,
        }];
        send(&CPlayerInfoUpdate::new(Self::TAB_LIST_ADD_FLAGS, &entry));
    }

    fn broadcast_new_player(&self, player: &Player, except: Option<Uuid>) {
        Self::with_tab_list_entry(player, |java| {
            if let Some(server) = self.server.upgrade() {
                let players = server.player_list();
                let recipients = players.iter().filter(|p| Some(p.gameprofile.id) != except);
                Self::broadcast_java_players(java, recipients.clone());
                Self::send_bedrock_tab_list_visibility(&server, player, recipients);
            } else {
                Self::broadcast_editioned_to(
                    java,
                    &player.bedrock_tab_list_update(),
                    self.players
                        .load()
                        .iter()
                        .filter(|p| Some(p.gameprofile.id) != except),
                );
            }
        });
    }

    /// Starts tracking a player whose tab entry remains present during a dimension change.
    pub fn add_arriving_player(&self, player: &Arc<Player>) {
        self.entity_tracker
            .add_entity(&(player.clone() as Arc<dyn EntityBase>), self);
    }

    pub(crate) fn broadcast_bedrock_tab_list_visibility(&self, player: &Player) {
        if let Some(server) = self.server.upgrade() {
            Self::send_bedrock_tab_list_visibility(&server, player, server.player_list().iter());
        } else {
            self.broadcast_bedrock_all(&player.bedrock_tab_list_update());
        }
    }

    fn send_bedrock_tab_list_visibility<'a>(
        server: &Server,
        player: &Player,
        recipients: impl Iterator<Item = &'a Arc<Player>>,
    ) {
        let packet = player.bedrock_tab_list_update();
        for client in recipients.filter_map(|recipient| recipient.client.bedrock()) {
            Self::enqueue_bedrock_player_list_entry(server, client, player, &packet);
        }
    }

    // A kick can be cancelled, so check the destination before detaching from the old world.
    pub(crate) async fn can_enter_chunk(&self, player: &Player, position: Vector3<f64>) -> bool {
        !matches!(player.client.as_ref(), ClientPlatform::Java(_))
            || self
                .level
                .try_get_or_fetch_chunk(BlockPos::floored_v(position).chunk_position(), |_| ())
                .await
                .is_some()
    }

    /// Sends the centre chunk ahead of the teleport and records it as held.
    pub async fn send_center_chunk(&self, player: &Player) -> bool {
        let ClientPlatform::Java(java_client) = player.client.as_ref() else {
            return true;
        };
        let center_chunk = player.get_entity().chunk_pos.load();
        let epoch = player.chunk_send_epoch.load(Ordering::Relaxed);
        let chunk = tokio::select! {
            chunk = self.level.try_get_or_fetch_chunk(center_chunk, Arc::clone) => chunk,
            () = java_client.await_close_interrupt() => return false,
        };
        let Some(chunk) = chunk else {
            player.kick(
                crate::net::DisconnectReason::Kicked,
                &TextComponent::text("Could not load the destination chunk."),
            );
            return false;
        };
        // A cancelled or deferred center send keeps the chunk pending. The batch path
        // fires `ChunkSend` again and parks the chunk for a later retry if cancelled there.
        if java_client
            .send_chunks(&[chunk], Some(epoch))
            .await
            .sent
            .contains(&center_chunk)
        {
            let mut sender = player
                .chunk_sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // A world change resets the sender under this lock, after bumping the epoch,
            // so the chunk of the old world is not recorded in the new world's sender
            if player.chunk_send_epoch.load(Ordering::Relaxed) == epoch {
                sender.mark_sent_out_of_band(center_chunk);
            }
        }
        true
    }

    /// Must only be called after the player's own `CLogin` packet has been sent.
    pub fn pair_new_player_with_tracked_entities(&self, player: &Arc<Player>) {
        self.entity_tracker
            .pair_new_player_with_tracked_entities(player, self);
    }

    /// Detaches the player from this world. On disconnect, also removes their server-wide
    /// tab entry and fires the leave event. Transfers keep the entry.
    pub async fn remove_player(
        &self,
        player: &Arc<Player>,
        fire_event: bool,
    ) -> Option<Arc<Player>> {
        let mut removed_player = Self::take_from_list(&self.players, player);
        // Out of the level already, so only the tab list entry goes.
        let left_credits = removed_player.is_none() && self.leave_credits(player);
        if left_credits {
            removed_player = Some(player.clone());
        } else if let Some(ref player) = removed_player {
            self.entity_tracker
                .remove_entity(player.as_ref() as &dyn EntityBase, self);
            self.broadcast_editioned(
                &CRemoveEntities::new(&[player.entity_id().into()]),
                &CRemoveActor::new(VarLong(i64::from(player.entity_id()))),
            );
        }
        if let Some(ref player) = removed_player {
            if fire_event {
                self.broadcast_player_list_removal(player);
                let uuid = player.gameprofile.id;
                let msg_comp = TextComponent::translate_cross(
                    translation::java::MULTIPLAYER_PLAYER_LEFT,
                    translation::bedrock::MULTIPLAYER_PLAYER_LEFT,
                    [TextComponent::text(player.gameprofile.name.clone())],
                )
                .color_named(NamedColor::Yellow);
                let mut event = PlayerLeaveEvent::new(player.clone(), msg_comp);

                if let Some(server) = self.server.upgrade() {
                    player.leave_areas(&server).await;
                    server.plugin_manager.forget_packets_of(player);
                    event = server.plugin_manager.fire(&server, event).await;

                    let continues = player.client.java().is_some_and(JavaClient::is_detached);
                    if !continues && !event.cancelled {
                        for recipient in server
                            .player_list()
                            .iter()
                            .filter(|p| p.gameprofile.id != uuid)
                        {
                            recipient.send_system_message(&event.leave_message);
                        }
                        info!("{}", event.leave_message.to_pretty_console());
                    }
                }
            }
            self.update_sleeping_player_list();
        }
        removed_player
    }

    fn enqueue_java_player_list_snapshot(
        server: &Server,
        client: &JavaClient,
        players: &[Arc<Player>],
        allow_chat_reports: bool,
    ) {
        let mut data = Vec::with_capacity(players.len());
        for player in players {
            let properties = player.gameprofile.properties.load();
            let display_name = player.get_tab_list_name();
            let chat = allow_chat_reports.then(|| {
                player
                    .chat_session
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .init_chat()
            });
            data.push((player, properties, display_name, chat));
        }
        // Login snapshots take these locks in UUID order and release them after enqueue.
        let mut subjects: Vec<_> = players.iter().collect();
        subjects.sort_unstable_by_key(|player| player.gameprofile.id);
        let _visibility: Vec<_> = subjects
            .iter()
            .map(|player| {
                player
                    .tab_list_visibility
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            })
            .collect();
        let actions: Vec<_> = data
            .iter_mut()
            .map(|(player, properties, display_name, chat)| {
                let mut actions = vec![PlayerAction::AddPlayer {
                    name: &player.gameprofile.name,
                    properties,
                }];
                if let Some(chat) = chat.take() {
                    actions.push(PlayerAction::InitializeChat(chat));
                }
                actions.extend([
                    PlayerAction::UpdateGameMode(VarInt(player.gamemode.load() as i32)),
                    PlayerAction::UpdateListed(player.tab_list_listed.load(Ordering::Relaxed)),
                    PlayerAction::UpdateLatency(VarInt(player.tab_list_latency())),
                    PlayerAction::UpdateDisplayName(display_name.as_ref()),
                    PlayerAction::UpdateListOrder(VarInt(
                        player.tab_list_order.load(Ordering::Relaxed),
                    )),
                    PlayerAction::UpdateHat(true),
                ]);
                actions
            })
            .collect();

        let flags = if allow_chat_reports {
            Self::TAB_LIST_ADD_FLAGS | PlayerInfoFlags::INITIALIZE_CHAT.bits()
        } else {
            Self::TAB_LIST_ADD_FLAGS
        };

        let entries: Vec<_> = players
            .iter()
            .zip(&actions)
            .filter(|(player, _)| server.is_player_list_entry_current(player))
            .map(|(player, actions)| java::client::play::Player {
                uuid: player.gameprofile.id,
                actions,
            })
            .collect();
        if !entries.is_empty() {
            client.try_send_packet(&CPlayerInfoUpdate::new(flags, &entries));
        }
    }

    fn enqueue_bedrock_player_list_entry(
        server: &Server,
        client: &BedrockClient,
        player: &Player,
        packet: &CPlayerList,
    ) {
        let data = match client.serialize_packet(packet) {
            Ok(data) => data,
            Err(err) => {
                error!("Failed to serialize Bedrock player list entry: {err}");
                return;
            }
        };
        let id = player.gameprofile.id;
        client.try_enqueue_packet_data_filtering(
            data,
            |_| {
                let visibility = player
                    .tab_list_visibility
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let listed = player.tab_list_listed.load(Ordering::Relaxed);
                (listed == (packet.action == CPlayerList::ACTION_ADD)
                    && server.is_player_list_entry_current(player))
                .then_some(visibility)
            },
            |extra| entity_tracker::TrackedEntity::without_list_entry(extra, id, packet.action),
        );
    }

    pub(crate) fn broadcast_player_list_removal(&self, player: &Player) {
        let server = self.server.upgrade();
        {
            // Order removal against a login snapshot that is about to enqueue this entry.
            let _visibility = player
                .tab_list_visibility
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(server) = &server {
                server.forget_player(player);
            }
        }
        let ids = [player.gameprofile.id];
        let java = CRemovePlayerInfo::new(&ids);
        let bedrock = player.bedrock_player_list_removal();
        if let Some(server) = server {
            let recipients = server.player_list();
            if recipients
                .iter()
                .any(|recipient| recipient.gameprofile.id == ids[0])
            {
                return;
            }
            Self::broadcast_editioned_to(
                &java,
                &bedrock,
                recipients.iter().filter(|p| p.gameprofile.id != ids[0]),
            );
        } else {
            self.broadcast_packet_except_editioned(&ids, &java, &bedrock);
        }
    }

    fn take_from_list(list: &ArcSwap<Vec<Arc<Player>>>, player: &Player) -> Option<Arc<Player>> {
        let mut removed = None;
        list.rcu(|current_list| {
            let mut new_list = (**current_list).clone();
            removed = new_list
                .iter()
                .position(|p| p.gameprofile.id == player.gameprofile.id)
                .map(|pos| new_list.remove(pos));
            new_list
        });
        removed
    }

    /// Vanilla `ServerPlayer.showEndCredits` -> `removePlayerImmediately`: the player
    /// leaves the level for the credits, but keeps its tab list entry. Returns false if
    /// it was not in this world.
    pub fn take_player_out_for_credits(&self, player: &Arc<Player>) -> bool {
        let Some(player) = Self::take_from_list(&self.players, player) else {
            return false;
        };
        self.entity_tracker
            .remove_entity(player.as_ref() as &dyn EntityBase, self);
        self.broadcast_editioned(
            &CRemoveEntities::new(&[player.entity_id().into()]),
            &CRemoveActor::new(VarLong(i64::from(player.entity_id()))),
        );
        self.players_in_credits.rcu(|current_list| {
            let mut new_list = (**current_list).clone();
            new_list.push(player.clone());
            new_list
        });
        true
    }

    /// Puts a player watching the credits back into this world where it stands, when
    /// the credits did not take it elsewhere. Returns false if it was not watching them.
    pub fn bring_back_from_credits(&self, player: &Arc<Player>) -> bool {
        if !self.leave_credits(player) {
            return false;
        }
        self.players.rcu(|current_list| {
            let mut new_list = (**current_list).clone();
            new_list.push(player.clone());
            new_list
        });
        self.add_arriving_player(player);
        // Leaving the level dropped every entity from its client.
        self.pair_new_player_with_tracked_entities(player);
        true
    }

    /// Takes `player` off the credits list; it no longer watches them.
    fn leave_credits(&self, player: &Player) -> bool {
        let left = Self::take_from_list(&self.players_in_credits, player).is_some();
        if left {
            player.won_game.store(false, Ordering::Relaxed);
        }
        left
    }

    /// The player with this UUID, in the level or watching the credits.
    pub fn get_online_player_by_uuid(&self, id: Uuid) -> Option<Arc<Player>> {
        self.get_player_by_uuid(id).or_else(|| {
            self.players_in_credits
                .load()
                .iter()
                .find(|player| player.gameprofile.id == id)
                .cloned()
        })
    }

    #[expect(clippy::needless_pass_by_value)]
    pub fn spawn_entity_non_save(&self, entity: Arc<dyn EntityBase>) {
        let _base_entity = entity.get_entity();
        self.entity_tracker.add_entity(&entity, self);
        self.spawn_state.load().add_entity(self, entity.as_ref());

        self.push_entity(&entity);
        self.record_tick_spawn(entity.get_entity().entity_id);
        self.add_pending_riders(&entity);
    }

    /// Appends `entity` to the entity list and to the entity index.
    fn push_entity(&self, entity: &Arc<dyn EntityBase>) {
        self.entities.push(entity.clone(), &self.entity_index);
    }

    /// Records the sequential order of an entity spawned while an entity ticks.
    fn record_tick_spawn(&self, entity_id: i32) {
        if let Some(order) = order::next_entity_order() {
            self.tick_spawns
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((order, entity_id));
        }
    }

    /// Moves entities spawned by islands into sequential order, which is their next tick order.
    fn order_tick_spawns(&self) {
        let mut spawns = std::mem::take(
            &mut *self
                .tick_spawns
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if spawns.len() < 2 {
            return;
        }
        spawns.sort_unstable();
        let rank: FxHashMap<i32, usize> = spawns
            .iter()
            .enumerate()
            .map(|(rank, (_, entity_id))| (*entity_id, rank))
            .collect();
        self.entities.rcu(|current_entities| {
            let (mut spawned, mut kept): (Vec<_>, Vec<_>) = current_entities
                .iter()
                .cloned()
                .partition(|entity| rank.contains_key(&entity.get_entity().entity_id));
            spawned.sort_by_key(|entity| rank[&entity.get_entity().entity_id]);
            kept.append(&mut spawned);
            kept
        });
    }

    /// Adds the riders a mob queued while being finalized (vanilla `addFreshEntityWithPassengers`).
    fn add_pending_riders(&self, vehicle: &Arc<dyn EntityBase>) {
        let Some(mob) = vehicle.get_mob() else {
            return;
        };
        if let Some(own_vehicle) = mob.get_mob_entity().take_pending_vehicle() {
            // Taken first so this mob mounts before the vehicle's other riders.
            let riders = own_vehicle
                .get_mob()
                .map(|vehicle| vehicle.get_mob_entity().take_pending_riders())
                .unwrap_or_default();
            // A jockey can mount a mob that is already in the world.
            if self
                .get_entity_by_id(own_vehicle.get_entity().entity_id)
                .is_none()
            {
                own_vehicle.init_data_tracker();
                self.add_entity_silent(own_vehicle.clone());
            }
            own_vehicle
                .get_entity()
                .add_passenger(own_vehicle.clone(), vehicle.clone());
            for rider in riders {
                rider.init_data_tracker();
                self.add_entity_silent(rider.clone());
                own_vehicle
                    .get_entity()
                    .add_passenger(own_vehicle.clone(), rider);
            }
        }
        for rider in mob.get_mob_entity().take_pending_riders() {
            rider.init_data_tracker();
            self.add_entity_silent(rider.clone());
            vehicle.get_entity().add_passenger(vehicle.clone(), rider);
        }
    }

    /// Returns `false` when a plugin cancels the [`EntitySpawnEvent`].
    ///
    /// [`EntitySpawnEvent`]: crate::plugin::api::events::entity::entity_spawn::EntitySpawnEvent
    pub fn spawn_entity(self: &Arc<Self>, entity: Arc<dyn EntityBase>) -> bool {
        self.spawn_entity_with(entity, || true)
    }

    /// Runs the final placement check after plugin approval and before tracking the entity.
    pub fn spawn_entity_with(
        self: &Arc<Self>,
        entity: Arc<dyn EntityBase>,
        before_spawn: impl FnOnce() -> bool,
    ) -> bool {
        let mut event = crate::plugin::api::events::entity::entity_spawn::EntitySpawnEvent::new(
            entity.get_entity().entity_id,
            entity.get_entity().entity_type.full_name().into_owned(),
            entity.get_entity().pos.load(),
            self.clone(),
            entity.clone(),
        );
        if let Some(server) = self.server.upgrade() {
            event = server.plugin_manager.fire_blocking(&server, event);
        }
        if event.cancelled {
            return false;
        }

        entity.init_data_tracker();
        self.add_entity_with(entity, before_spawn)
    }

    /// Fires [`CreatureSpawnEvent`], then spawns the entity; `false` if either event is cancelled.
    ///
    /// [`CreatureSpawnEvent`]: crate::plugin::api::events::entity::creature_spawn::CreatureSpawnEvent
    pub fn spawn_creature(
        self: &Arc<Self>,
        entity: Arc<dyn EntityBase>,
        reason: crate::plugin::api::events::entity::creature_spawn::CreatureSpawnReason,
        player: Option<Arc<Player>>,
    ) -> bool {
        let base = entity.get_entity();
        let mut event = crate::plugin::api::events::entity::creature_spawn::CreatureSpawnEvent::new(
            base.entity_id,
            base.entity_type.name().to_string(),
            base.pos.load(),
            self.clone(),
            reason,
            player,
        );
        if let Some(server) = self.server.upgrade() {
            event = server.plugin_manager.fire_blocking(&server, event);
        }
        if event.cancelled {
            return false;
        }
        self.spawn_entity(entity)
    }

    pub fn add_entity_silent(&self, entity: Arc<dyn EntityBase>) -> bool {
        self.add_entity_with(entity, || true)
    }

    #[expect(clippy::needless_pass_by_value)]
    fn add_entity_with(
        &self,
        entity: Arc<dyn EntityBase>,
        before_spawn: impl FnOnce() -> bool,
    ) -> bool {
        let base_entity = entity.get_entity();
        if base_entity.removed.load(Ordering::Acquire) {
            return false;
        }

        // Atomically reserve the UUID against concurrent spawns, existing entities, and online
        // players before touching `spawn_state` or `entity_tracker`. Keeping insertion into
        // `self.entities` last guarantees `remove_entity` cannot outrun tracker registration.
        let Some(pending_guard) =
            self.entity_index
                .try_claim_entity_uuid(base_entity.entity_uuid, || {
                    self.entity_index
                        .by_uuid(&self.entities, base_entity.entity_uuid)
                        .is_some()
                        || self
                            .players
                            .load()
                            .iter()
                            .any(|p| p.get_entity().entity_uuid == base_entity.entity_uuid)
                })
        else {
            return false;
        };

        if !before_spawn() {
            return false;
        }

        // The entity stays live-only: it is written to its chunk's saved data on
        // unload (see `save_entities_by_chunk`), never at spawn, so it can't be both live and
        // serialized at once (which would double it on the next reload).
        self.spawn_state.load().add_entity(self, entity.as_ref());
        self.entity_tracker.add_entity(&entity, self);
        self.push_entity(&entity);
        drop(pending_guard);
        self.record_tick_spawn(base_entity.entity_id);
        self.add_pending_riders(&entity);
        true
    }

    pub fn remove_entity(&self, entity: &dyn EntityBase) {
        self.discard_entity(entity);
    }

    /// Shows the players an entity that the world itself does not know. It does not tick, nothing
    /// finds, touches or hurts it, and it is never saved. A click on it only fires the event.
    pub fn show_entity(&self, entity: &Arc<dyn EntityBase>) {
        let base = entity.get_entity();
        if base.is_removed() {
            return;
        }
        base.only_shown.store(true, Ordering::Relaxed);
        entity.init_data_tracker();
        self.entity_tracker.add_entity(entity, self);
    }

    /// Gets an entity of [`Self::show_entity`] by its ID.
    pub fn get_shown_entity(&self, id: i32) -> Option<Arc<dyn EntityBase>> {
        let tracked = self.entity_tracker.get_tracked_entity(id)?;
        (tracked.entity.get_entity().is_only_shown()).then(|| tracked.entity.clone())
    }

    /// Lets an entity of [`Self::show_entity`] ride another one of this world on the screens. The
    /// game knows nothing of it: that one has no more passengers than before. It moves along until
    /// one of them is removed.
    pub fn show_riding(&self, rider: &Arc<dyn EntityBase>, vehicle: &Arc<dyn EntityBase>) -> bool {
        let base = vehicle.get_entity();
        if !rider.get_entity().is_only_shown()
            || base.is_removed()
            || rider.get_entity().entity_id == base.entity_id
            || !self.entity_tracker.add_shown_rider(rider, vehicle)
        {
            return false;
        }
        let seat = shown_seat_on(vehicle.as_ref(), rider.as_ref());
        rider.get_entity().set_pos(base.pos.load() + seat);
        self.broadcast_to_chunk(
            base.chunk_pos.load(),
            &CSetPassengers::new(VarInt(base.entity_id), &base.current_passenger_ids()),
        );
        true
    }

    /// Moves an entity of [`Self::show_entity`] to another world.
    pub(crate) fn move_shown_entity(
        &self,
        entity: &Entity,
        destination: &Arc<Self>,
        set_position: impl FnOnce(),
    ) -> Option<Arc<dyn EntityBase>> {
        let entity = self.get_shown_entity(entity.entity_id)?;
        self.entity_tracker.remove_entity(entity.as_ref(), self);
        entity.get_entity().world.store(destination.clone());
        set_position();
        destination.entity_tracker.add_entity(&entity, destination);
        Some(entity)
    }

    /// Returns whether this call claimed the entity's removal.
    pub(crate) fn discard_entity(&self, entity: &dyn EntityBase) -> bool {
        self.remove_entity_with_reason(entity, RemovalReason::Discarded)
    }

    pub(crate) fn remove_entity_with_reason(
        &self,
        entity: &dyn EntityBase,
        reason: RemovalReason,
    ) -> bool {
        // Entity::remove passes its base projection; retain the registered living owner.
        let id = entity.get_entity().entity_id;
        let registered = self
            .get_entity_by_id(id)
            .or_else(|| self.get_shown_entity(id));
        let entity = registered.as_deref().unwrap_or(entity);
        let base_entity = entity.get_entity();
        if base_entity
            .removal_reason
            .compare_exchange(None, Some(reason))
            .is_err()
        {
            return false;
        }
        entity.on_remove(reason);
        if reason.should_destroy() {
            let world = base_entity.world.load();
            let drops_items = world.level_info.load().game_rules.entity_drops;
            world.remove_container_from(base_entity, drops_items);
        }
        base_entity.removed.store(true, Ordering::Release);

        if let Some(vehicle) = base_entity.get_vehicle() {
            vehicle
                .get_entity()
                .remove_passenger_on_disconnect(base_entity.entity_id);
        }
        let passengers = base_entity
            .passengers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for passenger in passengers {
            base_entity.remove_passenger(passenger.get_entity().entity_id);
        }

        let is_only_shown = base_entity.is_only_shown();
        if !is_only_shown {
            self.spawn_state.load().remove_entity(self, entity);
        }
        self.entity_tracker.remove_entity(entity, self);
        if reason.should_destroy() && entity.get_player().is_none() {
            for player in self.players.load().iter() {
                player.forget_entity(&base_entity.entity_uuid);
            }
        }
        if is_only_shown {
            return true;
        }
        self.entities
            .remove(base_entity.entity_id, &self.entity_index);
        if let Some(mob) = entity.get_mob() {
            mob.get_mob_entity().finish_removal(mob);
        }
        true
    }

    fn retain_ticking_entities(&self, pos: Vector2<i32>, active: &FxHashSet<Vector2<i32>>) -> bool {
        active.contains(&pos)
            || (Level::in_block_ticking_range(pos, active) && self.level.is_chunk_loaded(&pos))
    }

    pub fn entity_chunks_to_clean(&self) -> Vec<Vector2<i32>> {
        let active = self
            .active_chunks
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let mut chunks = self.level.clean_memory();
        chunks.retain(|pos| !self.retain_ticking_entities(*pos, &active));
        // Worldgen can spawn mobs before their entity chunk has ever been loaded.
        let mut missing = FxHashSet::default();
        for entity in self.entities.load().iter() {
            let pos = saved_chunk_pos(entity.as_ref());
            if !active.contains(&pos)
                && !self.level.is_chunk_loaded(&pos)
                && self.level.get_entity_chunk_sync(&pos).is_none()
                && !self.level.is_chunk_retained(&pos)
            {
                missing.insert(pos);
            }
        }
        chunks.extend(missing);
        chunks
    }

    pub async fn remove_entities_in_chunks(
        self: &Arc<Self>,
        chunks: impl IntoIterator<Item = impl std::borrow::Borrow<Vector2<i32>>>,
    ) {
        // A snapshot must see the entities either in the registry or in the chunk records.
        let save_guard = self.dimension_data_save_lock.lock().await;
        let active = self
            .active_chunks
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let chunks_set: FxHashSet<_> = chunks
            .into_iter()
            .map(|c| *c.borrow())
            .filter(|pos| {
                !self.retain_ticking_entities(*pos, &active) && !self.level.is_chunk_retained(pos)
            })
            .collect();
        if chunks_set.is_empty() {
            return;
        }
        let mut entities_to_remove = Vec::new();

        self.entities.rcu(|current_entities| {
            entities_to_remove.clear();
            let mut new_entities = (**current_entities).clone();
            new_entities.retain(|entity| {
                let pos = saved_chunk_pos(entity.as_ref());
                if chunks_set.contains(&pos) {
                    entities_to_remove.push(entity.clone());
                    false
                } else {
                    true
                }
            });
            new_entities
        });
        for entity in &entities_to_remove {
            entity.get_entity().close_custom_container();
        }

        self.save_entities_by_chunk(&entities_to_remove, chunks_set.iter().copied(), true)
            .await;
        drop(save_guard);

        for entity in entities_to_remove {
            let base = entity.get_entity();
            if base
                .removal_reason
                .compare_exchange(None, Some(RemovalReason::UnloadedToChunk))
                .is_ok()
            {
                base.removed.store(true, Ordering::Release);
            }
            self.entity_tracker.remove_entity(entity.as_ref(), self);
            self.spawn_state.load().remove_entity(self, entity.as_ref());
            if let Some(mob) = entity.get_mob() {
                mob.get_mob_entity().finish_removal(mob);
            }
        }

        for chunk_pos in &chunks_set {
            // A watcher may have activated the chunk while its entities were being saved.
            if self.level.is_chunk_watched(chunk_pos) {
                if let Some(chunk) = self.level.get_entity_chunk_sync(chunk_pos) {
                    self.activate_entity_chunk(&chunk);
                }
                continue;
            }
            self.level.read_chunk_sync(chunk_pos, |chunk| {
                self.sync_block_entities_to_chunk(chunk, true);
            });
        }
    }

    pub(crate) fn set_block_breaking(
        &self,
        from: &Entity,
        location: BlockPos,
        progress: BlockBreakingProgress,
    ) {
        let chunk_pos = location.chunk_position(); // puffkin's BlockPos already has this method
        let (stage, bedrock_event) = match progress {
            BlockBreakingProgress::Start { stage, speed } => (
                stage,
                Some((
                    LevelEvent::BlockStartBreak,
                    bedrock_block_breaking_rate(speed),
                )),
            ),
            BlockBreakingProgress::Update { stage, speed } => (
                stage,
                speed.map(|speed| {
                    (
                        LevelEvent::BlockUpdateBreak,
                        bedrock_block_breaking_rate(speed),
                    )
                }),
            ),
            BlockBreakingProgress::Stop => (-1, Some((LevelEvent::BlockStopBreak, 0))),
        };
        let je_packet = CSetBlockDestroyStage::new(from.entity_id.into(), location, stage as i8);
        let miner = self.get_player_by_uuid(from.entity_uuid);
        if let Some(player) = &miner {
            player.show_ruled_cracks(location, stage);
        }

        if let Some((event_id, data)) = bedrock_event {
            let be_packet = CLevelEvent {
                event_id: VarInt(event_id as i32),
                position: Vector3::new(
                    location.0.x as f32,
                    location.0.y as f32,
                    location.0.z as f32,
                ),
                data: VarInt(data),
            };

            if let Some(player) = &miner
                && let ClientPlatform::Bedrock(client) = player.client.as_ref()
                && let Ok(packet_data) = client.serialize_packet(&be_packet)
            {
                client.try_enqueue_packet(packet_data);
            }

            self.broadcast_to_chunk_except_editioned(
                chunk_pos,
                &[from.entity_uuid],
                &je_packet,
                &be_packet,
            );
        } else {
            self.broadcast_to_chunk_except(chunk_pos, &[from.entity_uuid], &je_packet);
        }
    }

    /// `set_block_state` for a new state of the same block that only clients can tell from the old
    /// one. Shape, light, point of interest and block entity stay, and no other block hears of it.
    /// Returns false if another block is there by now.
    pub fn set_block_look(&self, position: &BlockPos, block_state_id: BlockStateId) -> bool {
        let (chunk_pos, relative) = position.chunk_and_chunk_relative_position();
        let is_set = self.level.read_chunk_sync(&chunk_pos, |chunk| {
            let y = usize::try_from(relative.y - chunk.section.min_y).ok()?;
            chunk.section.set_block_if_no_heightmap_update(
                relative.x as usize,
                y,
                relative.z as usize,
                block_state_id,
                |old| old.to_block_id() == block_state_id.to_block_id(),
            )?;
            if !chunk.is_dirty() {
                chunk.mark_dirty(true);
            }
            Some(())
        });
        if is_set.flatten().is_none() {
            return false;
        }
        self.register_block_change(*position, block_state_id);
        true
    }

    pub fn set_block_state(
        self: &Arc<Self>,
        position: &BlockPos,
        block_state_id: BlockStateId,
        flags: BlockFlags,
    ) -> BlockStateId {
        if !self.is_in_build_limit(*position) {
            return Block::AIR.default_state.id;
        }
        let replaced_block_state_id = self
            .write_block_state_if(position, block_state_id, |_| true)
            .unwrap_or(BlockChange {
                previous: Block::AIR.default_state.id,
                outgoing_entity: None,
            });
        self.on_block_state_set(position, replaced_block_state_id, block_state_id, flags)
    }

    /// Defers block entity removal and shape updates until every summon cell is cleared.
    pub fn clear_summon_blocks(self: &Arc<Self>, cells: &[(BlockPos, BlockStateId)]) -> bool {
        // Competing summons must claim the same solid cell first, regardless of orientation.
        let mut ordered = cells.to_vec();
        ordered.sort_unstable_by_key(|(pos, _)| (pos.0.x, pos.0.y, pos.0.z));
        let air = BlockStateId::AIR;
        let mut changes: Vec<(BlockPos, BlockChange)> = Vec::with_capacity(ordered.len());
        for (pos, expected) in ordered {
            let Some(change) = self.write_block_state_if(&pos, air, |state| state == expected)
            else {
                // No callbacks have run. Leave any intervening placement alone.
                for (pos, change) in changes {
                    self.write_block_state_if(&pos, change.previous, |state| state == air);
                }
                return false;
            };
            changes.push((pos, change));
        }
        // A shape update can run plugins that place a new block entity in a cleared cell.
        let flags = BlockFlags::NOTIFY_LISTENERS;
        for (pos, change) in changes {
            self.on_block_state_set(&pos, change, air, flags | BlockFlags::UPDATE_KNOWN_SHAPE);
        }
        for &(pos, previous) in cells {
            if previous != air && self.get_block_state_id_if_loaded(&pos) == Some(air) {
                self.update_block_neighbors(&pos, previous, air, flags);
            }
        }
        true
    }

    /// `set_block_state`, but only when `condition` accepts the current state. The check and
    /// the write are atomic, so a block another task placed in between is never overwritten.
    /// Returns the replaced state, or `None` when nothing was written.
    pub fn set_block_state_if(
        self: &Arc<Self>,
        position: &BlockPos,
        block_state_id: BlockStateId,
        flags: BlockFlags,
        condition: impl Fn(BlockStateId) -> bool,
    ) -> Option<BlockStateId> {
        if !self.is_in_build_limit(*position) {
            return None;
        }
        let replaced_block_state_id =
            self.write_block_state_if(position, block_state_id, condition)?;
        Some(self.on_block_state_set(position, replaced_block_state_id, block_state_id, flags))
    }

    /// Replaces the moving block at `position` with the state from `final_state`, using the
    /// flags returned with it, and removes its block entity in the same chunk access. If the
    /// chunk unloads first, both stay saved and the move finishes after the reload. Returns the
    /// new state if the block was replaced.
    pub fn finish_moving_block(
        self: &Arc<Self>,
        position: &BlockPos,
        final_state: impl FnOnce() -> (BlockStateId, BlockFlags),
    ) -> Option<BlockStateId> {
        let is_moving = |id: BlockStateId| id.to_block() == &Block::MOVING_PISTON;
        let current = self.get_block_state_id_if_loaded(position)?;
        let placed = is_moving(current).then(final_state);
        // Only a broken save moves a moving block. Without a block change the write below
        // would keep its entity.
        if placed.is_none_or(|(state, _)| is_moving(state)) {
            self.remove_block_entity(position);
        }
        let (state, flags) = placed?;
        self.set_block_state_if(position, state, flags, is_moving)?;
        Some(state)
    }

    /// Writes the state into the loaded chunk
    pub fn write_block_state_if(
        &self,
        position: &BlockPos,
        block_state_id: BlockStateId,
        condition: impl Fn(BlockStateId) -> bool,
    ) -> Option<BlockChange> {
        self.write_block_state_checked(position, block_state_id, condition, |_| true)
    }

    fn write_block_state_checked(
        &self,
        position: &BlockPos,
        block_state_id: BlockStateId,
        condition: impl Fn(BlockStateId) -> bool,
        matches_heart: impl Fn(Option<&Arc<dyn BlockEntity>>) -> bool,
    ) -> Option<BlockChange> {
        let (chunk_coordinate, relative) = position.chunk_and_chunk_relative_position();
        let change = self
            .level
            .read_chunk_sync(&chunk_coordinate, |chunk| {
                let mut outgoing_entity = None;
                let replaced_block_state_id = chunk.set_block_absolute_y_if(
                    relative.x as usize,
                    relative.y,
                    relative.z as usize,
                    block_state_id,
                    |old| {
                        if !condition(old) {
                            return false;
                        }
                        let old_block = old.to_block();
                        let new_block = block_state_id.to_block();
                        // A later placement can install another entity of the same type
                        // before the callbacks run. Claim the outgoing one with the write.
                        if old_block != new_block
                            && (detach_before_callbacks(old_block, new_block)
                                || !old_block.has_block_entity()
                                    && self.has_custom_container_in(chunk, position)
                                    && !stays_on(old_block, new_block))
                            && !self
                                .block_registry
                                .get_puffkin_block(new_block.id)
                                .is_some_and(|block| {
                                    block.should_changed_state_keep_block_entity(old_block)
                                })
                        {
                            let mut pending = chunk
                                .pending_block_entities
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            let mut live = self.block_entities.get_mut(&chunk_coordinate);
                            if !matches_heart(
                                live.as_ref().and_then(|entities| entities.get(position)),
                            ) {
                                return false;
                            }
                            let saved = pending.remove(position);
                            let removed =
                                live.as_mut().and_then(|entities| entities.remove(position));
                            if let Some(ref entity) = removed {
                                self.untrack_block_entity(
                                    chunk_coordinate,
                                    position,
                                    entity.as_ref(),
                                );
                            }
                            drop(live);
                            if removed.is_some() {
                                self.block_entities
                                    .remove_if(&chunk_coordinate, |_, entities| {
                                        entities.is_empty()
                                    });
                            }
                            outgoing_entity =
                                removed.or_else(|| saved.as_ref().and_then(block_entity_from_nbt));
                            self.custom_block_entity_data.remove(position);
                        }
                        true
                    },
                )?;
                if replaced_block_state_id != block_state_id {
                    self.count_block_change(position);
                    self.breaking_rules.on_block_changed(
                        position,
                        replaced_block_state_id,
                        block_state_id,
                    );
                    self.block_displays.on_block_changed(
                        &self.level,
                        position,
                        replaced_block_state_id,
                        block_state_id,
                    );
                    // Mark chunk dirty if it isn't already
                    if !chunk.is_dirty() {
                        chunk.mark_dirty(true);
                    }
                }
                if replaced_block_state_id != block_state_id
                    && (replaced_block_state_id.to_block().has_block_entity()
                        || outgoing_entity.is_some())
                {
                    self.count_block_entity_change(position);
                }
                Some(BlockChange {
                    previous: replaced_block_state_id,
                    outgoing_entity,
                })
            })
            .flatten()?;
        if change.previous != block_state_id {
            self.update_generator(position, block_state_id);
        }
        Some(change)
    }

    fn update_poi(
        &self,
        position: &BlockPos,
        old_state_id: BlockStateId,
        new_state_id: BlockStateId,
    ) {
        /// A bit for each state that is one. Nearly no block change is about them.
        static STATES: LazyLock<Box<[u64]>> = LazyLock::new(|| {
            let is_poi = |state| u64::from(PoiType::from_state_id(state).is_some());
            (0..=u16::MAX / 64)
                .map(|word| (0..64).fold(0, |bits, bit| bits | is_poi(word * 64 + bit) << bit))
                .collect()
        });
        let is_poi = |state: BlockStateId| {
            let state = state.as_u16();
            STATES[usize::from(state / 64)] >> (state % 64) & 1 != 0
        };
        if !is_poi(old_state_id) && !is_poi(new_state_id) {
            return;
        }
        let old = PoiType::from_state_id(old_state_id.as_u16());
        let new = PoiType::from_state_id(new_state_id.as_u16());
        if old == new {
            return;
        }
        let mut poi = self
            .portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if old.is_some() {
            poi.remove(position);
        }
        if let Some(poi_type) = new {
            poi.add_poi(*position, poi_type);
        }
    }

    /// Everything `set_block_state` does after the chunk write: callbacks, neighbour updates,
    /// client sync, POI and lighting.
    pub fn on_block_state_set(
        self: &Arc<Self>,
        position: &BlockPos,
        change: BlockChange,
        mut block_state_id: BlockStateId,
        flags: BlockFlags,
    ) -> BlockStateId {
        let replaced_block_state_id = change.previous;
        if change
            .outgoing_entity
            .as_deref()
            .is_some_and(MovingBlocks::is_moving_block)
        {
            self.moving_blocks.untrack(position);
        }
        if !flags.contains(BlockFlags::FORCE_STATE) && replaced_block_state_id == block_state_id {
            return block_state_id;
        }

        let old_block = Block::from_state_id(replaced_block_state_id);
        let new_block = Block::from_state_id(block_state_id);
        let is_new_block = old_block != new_block;
        let block_moved = flags.contains(BlockFlags::MOVED);
        let notify_listeners =
            flags.contains(BlockFlags::NOTIFY_LISTENERS) || self.extra_steps.is_event_hidden();

        if let Some(entity) = change.outgoing_entity {
            if !flags.contains(BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK) {
                entity.pre_remove_side_effects(self, replaced_block_state_id);
                entity.clone().on_block_replaced(self, position);
            }
            entity.set_removed(self);
            let Some(current) = self.get_block_state_id_if_loaded(position) else {
                return replaced_block_state_id;
            };
            if current.to_block() != new_block
                || (new_block.has_block_entity() && self.get_block_entity(position).is_some())
            {
                // The nested write only saw the intermediate state, not the departing block entity.
                if notify_listeners {
                    self.send_block_updated(position, replaced_block_state_id, current);
                }
                self.update_block_neighbors(position, replaced_block_state_id, current, flags);
                self.update_block_lighting(position, replaced_block_state_id, current);
                if flags.contains(BlockFlags::NOTIFY_NEIGHBORS) || block_moved {
                    self.update_neighbour_for_output_signal(position, old_block);
                }
                return replaced_block_state_id;
            }
            // A same-block update skips placement, so finish it with the latest state.
            block_state_id = current;
        }
        if is_new_block
            && old_block.has_block_entity()
            && !detach_before_callbacks(old_block, new_block)
            && let Some(entity) = self.get_block_entity(position)
        {
            if !flags.contains(BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK) {
                entity.pre_remove_side_effects(self, replaced_block_state_id);
                entity.on_block_replaced(self, position);
            }
            self.remove_block_entity(position);
        }

        if is_new_block && (flags.contains(BlockFlags::NOTIFY_NEIGHBORS) || block_moved) {
            self.block_registry.on_state_replaced(
                self,
                old_block,
                position,
                replaced_block_state_id,
                block_moved,
                flags,
            );
        }

        if !flags.contains(BlockFlags::SKIP_BLOCK_ADDED_CALLBACK)
            && replaced_block_state_id != block_state_id
        {
            self.on_block_placed(
                position,
                new_block,
                block_state_id,
                replaced_block_state_id,
                block_moved,
            );
        } else if is_new_block
            && new_block.has_block_entity()
            && self.get_block_entity(position).is_none()
            && let Some(entity) =
                crate::block::entities::create_block_entity_for_state(block_state_id, *position)
        {
            self.add_block_entity(entity);
        }

        // Level.java setBlock
        if self.get_block_state_id(position) == block_state_id {
            if notify_listeners {
                self.send_block_updated(position, replaced_block_state_id, block_state_id);
            } else {
                self.update_unsent_change(position, block_state_id);
            }

            self.update_block_neighbors(position, replaced_block_state_id, block_state_id, flags);
            self.update_poi(position, replaced_block_state_id, block_state_id);
        }

        self.update_block_lighting(position, replaced_block_state_id, block_state_id);
        replaced_block_state_id
    }

    fn update_block_lighting(
        &self,
        position: &BlockPos,
        previous: BlockStateId,
        current: BlockStateId,
    ) {
        // Redstone re-routing, fences connecting, leaves updating their distance: most
        // block changes leave every light property alone and never reach the engine.
        let old_state = previous.to_state();
        let new_state = current.to_state();
        if puffkin_world::lighting::LightEngine::has_different_light_properties(
            old_state, new_state,
        ) {
            self.level.light_engine.update_lighting_at(*position);
        }
    }

    /// Runs the placed callbacks for a block and its liquid, like vanilla `BlockState.onPlace`.
    pub(crate) fn on_block_placed(
        self: &Arc<Self>,
        position: &BlockPos,
        new_block: &Block,
        block_state_id: BlockStateId,
        replaced_block_state_id: BlockStateId,
        moved: bool,
    ) {
        self.block_registry.on_placed(
            self,
            new_block,
            block_state_id,
            position,
            replaced_block_state_id,
            moved,
        );
        if let Some(fluid) = Fluid::from_state_id(block_state_id) {
            self.block_registry.on_placed_fluid(self, fluid, position);
        }
    }

    pub fn break_block(
        self: &Arc<Self>,
        position: &BlockPos,
        cause: Option<&Arc<Player>>,
        flags: BlockFlags,
    ) -> Option<BlockStateId> {
        self.break_block_inner(position, cause, flags, None, None, None)
    }

    /// Direct player mining, excluding secondary breaks such as the other half of a door.
    pub fn mine_block(
        self: &Arc<Self>,
        position: &BlockPos,
        player: &Arc<Player>,
        flags: BlockFlags,
        tool: &ItemStack,
    ) -> Option<BlockStateId> {
        self.break_block_inner(
            position,
            Some(player),
            flags,
            None,
            Some(player.as_ref()),
            Some(tool),
        )
    }

    /// Breaks a block on behalf of a non-player only if it still matches the
    /// expected state after the break event. Loot requires a successful write.
    pub fn break_block_if_state(
        self: &Arc<Self>,
        position: &BlockPos,
        expected: BlockStateId,
        flags: BlockFlags,
        breaker: Option<&dyn EntityBase>,
    ) -> Option<BlockStateId> {
        if !self.is_in_build_limit(*position) {
            return None;
        }
        self.break_block_inner(position, None, flags, Some(expected), breaker, None)
    }

    fn reject_protected_break(&self, cause: Option<&Arc<Player>>, position: &BlockPos) -> bool {
        if let Some(player) = cause
            && self.is_in_spawn_protection(player, position)
        {
            player.send_system_message(&TextComponent::translate_cross(
                puffkin_data::translation::java::BUILD_SPAWN_PROTECTION,
                puffkin_data::translation::java::BUILD_SPAWN_PROTECTION,
                [TextComponent::text(player.gameprofile.name.clone())],
            ));
            return true;
        }

        cause.is_some_and(|player| {
            !self.areas_allow(areas::rule::BREAK, position.to_centered_f64(), Some(player))
        })
    }

    fn player_will_destroy(
        self: &Arc<Self>,
        position: &BlockPos,
        broken_block: &'static Block,
        broken_block_state: &'static BlockState,
        cause: Option<&Arc<Player>>,
        mining: bool,
    ) -> Option<&'static BlockState> {
        let behaviour = self.block_registry.get_puffkin_block(broken_block.id);
        let broken_block_state = match (behaviour, cause) {
            (Some(behaviour), Some(player)) => {
                behaviour.player_will_destroy(PlayerWillDestroyArgs {
                    world: self,
                    position,
                    state: broken_block_state,
                    player,
                })
            }
            _ => broken_block_state,
        };

        // Block.playerWillDestroy runs after the break veto and before removal.
        if let Some(player) = cause.filter(|_| mining) {
            self.emit_game_event_with_context(
                puffkin_data::game_event::GameEvent::BlockDestroy.name(),
                position.to_centered_f64(),
                &game_event::GameEventContext::new(Some(player.as_ref()), Some(broken_block_state)),
            );
            if self.get_block_state_id(position) != broken_block_state.id
                || !Arc::ptr_eq(&player.world(), self)
            {
                return None;
            }
        }
        Some(broken_block_state)
    }

    fn break_block_inner(
        self: &Arc<Self>,
        position: &BlockPos,
        cause: Option<&Arc<Player>>,
        flags: BlockFlags,
        expected: Option<BlockStateId>,
        breaker: Option<&dyn EntityBase>,
        mining_tool: Option<&ItemStack>,
    ) -> Option<BlockStateId> {
        if self.reject_protected_break(cause, position) {
            return None;
        }

        let (broken_block, broken_block_state) = self.get_block_and_state(position);
        if broken_block_state.is_air() || expected.is_some_and(|id| id != broken_block_state.id) {
            return None;
        }

        let mut flags = flags;
        let heart = if broken_block.works_like(&Block::CREAKING_HEART) {
            match self.get_block_entity_if_chunk_loaded(position) {
                BlockEntityLookup::Loaded(heart) => heart,
                BlockEntityLookup::Unloaded => return None,
            }
        } else {
            None
        };
        let state_id = broken_block_state.id;
        let experience =
            self.fire_block_break_event(position, broken_block, state_id, cause, &mut flags)?;
        let state = self.player_will_destroy(
            position,
            broken_block,
            broken_block_state,
            cause,
            mining_tool.is_some(),
        )?;
        let infested = broken_block.id.host_by_infested().is_some();
        let tool = mining_tool
            .cloned()
            .or_else(|| cause.map(|player| player.inventory().held_item()));
        let drops = !flags.contains(BlockFlags::SKIP_DROPS);
        let release = infested && drops && !cause.is_some_and(|player| player.is_creative());
        let params =
            self.break_loot_params(position, state, tool.clone(), breaker, cause.is_some());
        let player = cause.filter(|player| !player.is_creative());
        let evacuating_player = player.filter(|_| {
            tool.as_ref()
                .is_some_and(|tool| beehive::releases_bees_when_mined(broken_block, tool))
        });
        let source = breaker.filter(|_| drops);
        if !beehive::evacuate_for_drop(self, position, state_id, source, evacuating_player) {
            return None;
        }
        // Level.destroyBlock rolls against the live block. Player mining rolls after removal.
        let rolled = (infested && cause.is_none() && drops)
            .then(|| crate::block::roll_loot(self, broken_block, &params));
        let block_entity = player
            .filter(|_| {
                !broken_block.works_like(&Block::CREAKING_HEART) && broken_block.has_block_entity()
            })
            .and_then(|player| {
                self.get_block_entity(position)
                    .map(|entity| (player, entity))
            });
        // Publish the removal before a drop listener can refill a hive or replace the air.
        let removed = if broken_block.works_like(&Block::CREAKING_HEART) {
            let reward = |entity: &dyn BlockEntity| {
                if let Some(player) = cause {
                    creaking_heart::player_will_destroy(self, position, entity, player, experience);
                }
            };
            Some(self.remove_creaking_heart(position, state_id, flags, heart.as_ref(), reward)?)
        } else if infested || evacuating_player.is_some() {
            Some(self.remove_block_before_loot(position, state.id, flags)?)
        } else {
            None
        };
        let committed = if let Some(expected) = expected.filter(|_| removed.is_none()) {
            let replacement = Fluid::fluid_state_of(expected).1.block_state_id;
            let previous = self.write_block_state_if(position, replacement, |id| id == expected)?;
            Some((previous, replacement))
        } else {
            None
        };

        let creative_beehive_drop = if drops && cause.is_some_and(|player| player.is_creative()) {
            beehive::creative_drop_stack(self, position, broken_block, state.id)
        } else {
            None
        };
        let pending = (removed.is_none() && committed.is_none()).then_some(state.id);
        if drops
            && creative_beehive_drop.is_none()
            && !self.drop_break_loot(position, broken_block, &params, rolled, pending, cause)
        {
            return None;
        }

        let (broken_state_id, new_state_id) =
            removed.unwrap_or_else(|| self.replace_broken_block_state(position, flags, committed));
        if let Some(stack) = creative_beehive_drop {
            self.drop_creative_hive(position, stack, cause);
        }
        if release {
            let spawn_tool = tool.as_ref().unwrap_or(ItemStack::EMPTY);
            infested::spawn_after_break(self, position, spawn_tool);
        }
        if let Some((player, entity)) = block_entity
            && let Some(tool) = tool
        {
            entity.on_player_destroyed(self, broken_state_id, player, &tool);
        }
        self.notify_block_broken(position, broken_state_id, new_state_id, cause);
        Some(broken_state_id)
    }

    fn drop_creative_hive(
        self: &Arc<Self>,
        position: &BlockPos,
        stack: ItemStack,
        player: Option<&Arc<Player>>,
    ) {
        // The stack already owns the outgoing hive's components.
        for item in crate::block::fire_block_drop_event(self, position, vec![stack], player) {
            self.spawn_item_at(position.to_f64(), item);
        }
    }

    fn break_loot_params<'a>(
        &'a self,
        position: &BlockPos,
        broken_block_state: &'static BlockState,
        tool: Option<ItemStack>,
        breaker: Option<&'a dyn EntityBase>,
        player_break: bool,
    ) -> loot::LootContextParameters<'a> {
        loot::LootContextParameters {
            world: Some(self),
            tool: tool.filter(|item| !item.is_empty()),
            block_state: Some(broken_block_state),
            position: Some(if breaker.is_some() {
                position.to_centered_f64()
            } else {
                position.to_f64()
            }),
            this_entity: breaker,
            killed_by_player: Some(player_break),
            ..Default::default()
        }
    }

    /// Drops the broken block's loot. Returns `false` when a drop listener replaced the block
    /// still `pending` removal, which stops the break; a moved player still loses the block,
    /// or it could be mined again.
    // TODO: vanilla removes the block before `playerDestroy` drops its loot.
    fn drop_break_loot(
        self: &Arc<Self>,
        position: &BlockPos,
        broken_block: &'static Block,
        params: &loot::LootContextParameters,
        rolled: Option<Vec<ItemStack>>,
        pending: Option<BlockStateId>,
        player: Option<&Arc<Player>>,
    ) -> bool {
        let items = rolled.unwrap_or_else(|| crate::block::roll_loot(self, broken_block, params));
        crate::block::drop_rolled_loot(self, broken_block, position, true, params, items, player);
        pending.is_none_or(|state| self.get_block_state_id(position) == state)
    }

    pub fn remove_creaking_heart(
        self: &Arc<Self>,
        position: &BlockPos,
        expected: BlockStateId,
        flags: BlockFlags,
        heart: Option<&Arc<dyn BlockEntity>>,
        on_removed: impl FnOnce(&dyn BlockEntity),
    ) -> Option<(BlockStateId, BlockStateId)> {
        let replacement = Fluid::fluid_state_of(expected).1.block_state_id;
        let change = self.write_block_state_checked(
            position,
            replacement,
            |id| id == expected,
            |live| match (heart, live) {
                (Some(expected), Some(current)) => Arc::ptr_eq(expected, current),
                (None, None) => true,
                _ => false,
            },
        )?;
        // A death or drop listener can place a new heart, even with the same state.
        if let Some(entity) = change.outgoing_entity.as_deref() {
            on_removed(entity);
        }
        Some((
            self.on_block_state_set(position, change, replacement, flags),
            replacement,
        ))
    }

    fn remove_block_before_loot(
        self: &Arc<Self>,
        position: &BlockPos,
        expected: BlockStateId,
        flags: BlockFlags,
    ) -> Option<(BlockStateId, BlockStateId)> {
        let replacement = Fluid::fluid_state_of(expected).1.block_state_id;
        let previous =
            self.set_block_state_if(position, replacement, flags, |id| id == expected)?;
        Some((previous, replacement))
    }

    fn replace_broken_block_state(
        self: &Arc<Self>,
        position: &BlockPos,
        flags: BlockFlags,
        committed: Option<(BlockChange, BlockStateId)>,
    ) -> (BlockStateId, BlockStateId) {
        if let Some((previous, replacement)) = committed {
            return (
                self.on_block_state_set(position, previous, replacement, flags),
                replacement,
            );
        }
        // Level.destroyBlock: the fluid's legacy block, air when empty.
        let replacement = Fluid::fluid_state_of(self.get_block_state_id(position))
            .1
            .block_state_id;
        (
            self.set_block_state(position, replacement, flags),
            replacement,
        )
    }

    fn fire_block_break_event(
        self: &Arc<Self>,
        position: &BlockPos,
        broken_block: &'static Block,
        state: BlockStateId,
        cause: Option<&Arc<Player>>,
        flags: &mut BlockFlags,
    ) -> Option<u32> {
        if flags.contains(BlockFlags::SKIP_DROPS)
            && cause.is_some_and(|p| p.gamemode.load() == puffkin_util::GameMode::Creative)
            && (self
                .get_block_entity(position)
                .is_some_and(|entity| entity.drops_for_creative_player())
                || beehive::creative_drop_stack(self, position, broken_block, state).is_some())
        {
            flags.remove(BlockFlags::SKIP_DROPS);
        }

        let mut event = BlockBreakEvent::new(
            self.clone(),
            cause.cloned(),
            broken_block,
            *position,
            cause
                .filter(|_| broken_block.works_like(&Block::CREAKING_HEART))
                .map_or(0, |player| {
                    creaking_heart::break_experience(self, state, player)
                }),
            !flags.contains(BlockFlags::SKIP_DROPS),
            cause.is_some_and(|player| {
                player.has_right_tool(self, position, state.to_state(), broken_block)
            }),
        );
        if let Some(server) = self.server.upgrade() {
            event = server.plugin_manager.fire_blocking(&server, event);
        }
        // handlers may also replace the block or move the player
        if event.cancelled
            || self.get_block_state_id(position) != state
            || cause.is_some_and(|player| !Arc::ptr_eq(&player.world(), self))
        {
            return None;
        }
        if event.drop {
            flags.remove(BlockFlags::SKIP_DROPS);
        } else {
            flags.insert(BlockFlags::SKIP_DROPS);
        }
        Some(event.exp)
    }

    fn destroy_particles_event(block: &Block) -> WorldEvent {
        if block.works_like(&Block::STRAW_BED) {
            WorldEvent::ParticlesDestroyBlock
        } else {
            WorldEvent::ParticlesAndSoundDestroyBlock
        }
    }

    fn notify_block_broken(
        self: &Arc<Self>,
        position: &BlockPos,
        broken_state_id: BlockStateId,
        new_state_id: BlockStateId,
        cause: Option<&Arc<Player>>,
    ) {
        let broken_block = Block::from_state_id(broken_state_id);
        if !broken_block.is_air() && broken_state_id != new_state_id {
            let event = if cause.is_some() {
                WorldEvent::ParticlesAndSoundDestroyBlock
            } else {
                Self::destroy_particles_event(broken_block)
            };
            // Java predicts its own break effect; Bedrock needs the server event.
            self.sync_world_event_from(
                cause.map(AsRef::as_ref),
                event,
                *position,
                broken_state_id.as_u16().into(),
            );
            self.show_destroyed_block_bedrock(position, broken_state_id);
        }
        if broken_state_id != new_state_id {
            crate::entity::common::piglin_ai::on_guarded_block_broken(self, broken_block, cause);
        }
    }

    fn show_destroyed_block_bedrock(&self, position: &BlockPos, state: BlockStateId) {
        self.broadcast_blocks_to_chunk_bedrock(position.chunk_position(), |known| CLevelEvent {
            event_id: VarInt(LevelEvent::ParticlesDestroyBlock as i32),
            position: position.to_centered_f64().to_f32_lossy(),
            data: VarInt(known.network_id(state).cast_signed()),
        });
    }

    #[must_use]
    pub fn get_block_drops(
        self: &Arc<Self>,
        position: &BlockPos,
        tool: Option<ItemStack>,
        entity: Option<&dyn EntityBase>,
    ) -> Vec<ItemStack> {
        let (block, state) = self.get_block_and_state(position);
        if state.is_air() {
            return Vec::new();
        }
        if state.tool_required()
            && !tool
                .as_ref()
                .is_some_and(|stack| stack.is_correct_for_drops(block))
        {
            return Vec::new();
        }
        let params = crate::world::loot::LootContextParameters {
            tool,
            block_state: Some(state),
            position: Some(position.to_f64()),
            this_entity: entity,
            ..Default::default()
        };
        let mut items = crate::block::roll_loot(self, block, &params);
        let tool_for_components = params.tool.as_ref();
        if !items.is_empty()
            && let Some(block_entity) = self.get_block_entity(position)
        {
            for stack in &mut items {
                if block_entity.is_loot_item(block, stack) {
                    block_entity.collect_loot_components(stack, tool_for_components);
                }
            }
        }
        items
    }

    pub fn break_block_naturally(
        self: &Arc<Self>,
        position: &BlockPos,
        tool: Option<ItemStack>,
        trigger_effect: bool,
        mut flags: BlockFlags,
    ) -> bool {
        let (broken_block, broken_block_state) = self.get_block_and_state(position);
        if broken_block_state.is_air() {
            return false;
        }

        let infested = broken_block.id.host_by_infested().is_some();
        let can_harvest = !broken_block_state.tool_required()
            || tool
                .as_ref()
                .is_none_or(|stack| stack.is_correct_for_drops(broken_block));
        let claims_drops = !flags.contains(BlockFlags::SKIP_DROPS) && can_harvest;
        // Copied first: the loot context below takes `tool`.
        let spawn_tool = (infested && claims_drops)
            .then(|| tool.clone().unwrap_or_else(|| ItemStack::EMPTY.clone()));

        let params = loot::LootContextParameters {
            world: Some(self),
            tool: tool.filter(|item| !item.is_empty()),
            block_state: Some(broken_block_state),
            position: Some(position.to_f64()),
            ..Default::default()
        };
        let items = claims_drops.then(|| crate::block::roll_loot(self, broken_block, &params));
        flags.insert(BlockFlags::SKIP_DROPS);
        let removed = if infested {
            let Some(change) =
                self.remove_block_before_loot(position, broken_block_state.id, flags)
            else {
                return false;
            };
            Some(change)
        } else {
            None
        };

        if let Some(items) = items {
            crate::block::drop_rolled_loot(
                self,
                broken_block,
                position,
                true,
                &params,
                items,
                None,
            );
        }

        let (broken_state_id, new_state_id) =
            removed.unwrap_or_else(|| self.replace_broken_block_state(position, flags, None));
        if let Some(spawn_tool) = spawn_tool {
            infested::spawn_after_break(self, position, &spawn_tool);
        }
        let broken_block = Block::from_state_id(broken_state_id);
        if trigger_effect && !broken_block.is_air() && broken_state_id != new_state_id {
            let event = Self::destroy_particles_event(broken_block);
            let state = broken_state_id.as_u16().into();
            let je_packet = CWorldEvent::new(event as i32, *position, state, false);
            if !self.play_block_effect(None, event, *position, state) {
                self.broadcast_to_chunk(position.chunk_position(), &je_packet);
            }
            self.show_destroyed_block_bedrock(position, broken_state_id);
        }

        broken_state_id != new_state_id || !broken_block.is_air()
    }

    #[must_use]
    pub const fn environment_attributes(&self) -> EnvironmentAttributes<'_> {
        EnvironmentAttributes::new(self)
    }

    #[must_use]
    pub fn get_sky_darken(&self) -> i32 {
        let sky_light_level = self.environment_attributes().get_dimension_value_f32(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplaySkyLightLevel,
        );
        (15.0 - sky_light_level).clamp(0.0, 15.0) as i32
    }

    #[must_use]
    pub fn is_bright_outside(&self) -> bool {
        !self.dimension.has_fixed_time && self.get_sky_darken() < 4
    }

    #[must_use]
    pub fn is_dark_outside(&self) -> bool {
        !self.dimension.has_fixed_time && !self.is_bright_outside()
    }

    /// Checks if daylight burns undead monsters (`EnvironmentAttributes.MONSTERS_BURN`).
    #[must_use]
    pub fn monsters_burn(&self, pos: &BlockPos) -> bool {
        self.environment_attributes().get_value_bool(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplayMonstersBurn,
            pos,
        )
    }

    /// Checks if water evaporates here (`EnvironmentAttributes.WATER_EVAPORATES`).
    #[must_use]
    pub fn water_evaporates(&self, pos: &BlockPos) -> bool {
        self.environment_attributes().get_value_bool(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplayWaterEvaporates,
            pos,
        )
    }

    /// Checks if bees should stay inside beehives/nests (`EnvironmentAttributes.BEES_STAY_IN_HIVE`).
    #[must_use]
    pub fn bees_stay_in_hive(&self, pos: &BlockPos) -> bool {
        self.environment_attributes().get_value_bool(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplayBeesStayInHive,
            pos,
        )
    }

    /// Checks if a creaking heart is active (`EnvironmentAttributes.CREAKING_ACTIVE`).
    #[must_use]
    pub fn creaking_active(&self, pos: &BlockPos) -> bool {
        self.environment_attributes().get_value_bool(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplayCreakingActive,
            pos,
        )
    }

    /// Checks if an eyeblossom flower should be open (`EnvironmentAttributes.EYEBLOSSOM_OPEN`).
    #[must_use]
    pub fn eyeblossom_open(&self, pos: &BlockPos) -> Option<bool> {
        self.environment_attributes().get_value_tri_state(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplayEyeblossomOpen,
            pos,
        )
    }

    #[must_use]
    pub fn get_effective_sky_brightness(&self, pos: &BlockPos) -> i32 {
        self.effective_sky_brightness_from(self.get_sky_light_level(pos))
    }

    fn effective_sky_brightness_from(&self, sky_light: u8) -> i32 {
        i32::from(sky_light) - self.get_sky_darken()
    }

    #[must_use]
    pub fn get_sun_angle(&self, pos: &BlockPos) -> f32 {
        let sun_angle_deg = self.environment_attributes().get_value_f32(
            puffkin_data::environment_attribute::EnvironmentAttribute::VisualSunAngle,
            pos,
        );
        sun_angle_deg * (std::f32::consts::PI / 180.0)
    }

    #[must_use]
    pub fn get_moon_phase(&self) -> MoonPhase {
        self.environment_attributes()
            .get_dimension_value_moon_phase()
    }

    #[must_use]
    pub fn get_moon_brightness(&self, pos: &BlockPos) -> f32 {
        let moon_phase = self.environment_attributes().get_value_moon_phase(pos);
        MOON_BRIGHTNESS_PER_PHASE[usize::from(moon_phase.index())]
    }

    #[must_use]
    pub fn can_pillager_patrol_spawn(&self, pos: &BlockPos) -> bool {
        self.environment_attributes().get_value_bool(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplayCanPillagerPatrolSpawn,
            pos,
        )
    }

    #[must_use]
    pub fn surface_slime_spawn_chance(&self, pos: &BlockPos) -> f32 {
        self.environment_attributes().get_value_f32(
            puffkin_data::environment_attribute::EnvironmentAttribute::GameplaySurfaceSlimeSpawnChance,
            pos,
        )
    }

    #[must_use]
    pub fn villager_activity(&self, pos: &BlockPos, baby: bool) -> Activity {
        self.environment_attributes().get_value_activity(baby, pos)
    }

    pub fn get_raw_brightness(&self, pos: &BlockPos, sky_darken: u8) -> u8 {
        let sky_light = self.get_sky_light_level(pos).saturating_sub(sky_darken);
        let block_light = self.get_block_light_level(pos).unwrap_or(0);
        sky_light.max(block_light)
    }

    pub fn get_max_local_raw_brightness(&self, pos: &BlockPos) -> u8 {
        self.get_raw_brightness(pos, self.get_sky_darken() as u8)
    }

    /// local brightness through the dimension curve.
    #[must_use]
    pub fn get_light_level_dependent_magic_value(&self, pos: &BlockPos) -> f32 {
        self.light_level_dependent_magic_value_with_sky(pos, self.get_sky_light_level(pos))
    }

    #[must_use]
    pub fn get_pathfinding_cost_from_light_levels(&self, pos: &BlockPos) -> f32 {
        self.get_light_level_dependent_magic_value(pos) - 0.5
    }

    /// [`Self::get_light_level_dependent_magic_value`] for a sky light the caller already read.
    #[must_use]
    pub fn light_level_dependent_magic_value_with_sky(&self, pos: &BlockPos, sky_light: u8) -> f32 {
        let sky_light = sky_light.saturating_sub(self.get_sky_darken() as u8);
        let block_light = self.get_block_light_level(pos).unwrap_or(0);
        brightness::light_level_curve(sky_light.max(block_light), self.dimension.ambient_light)
    }

    pub fn get_block_light_level(&self, position: &BlockPos) -> Option<u8> {
        self.level
            .light_engine
            .get_block_light_level(&self.level, position)
    }

    pub fn get_sky_light_level(&self, position: &BlockPos) -> u8 {
        self.level
            .light_engine
            .get_sky_light_level(&self.level, position)
    }

    #[must_use]
    pub fn can_see_sky(&self, position: &BlockPos) -> bool {
        self.is_within_build_height(position)
            && self.get_sky_light_level(position) >= MAX_LIGHT_LEVEL
    }

    /// [`Self::can_see_sky`] for a sky light the caller already read.
    #[must_use]
    pub const fn can_see_sky_with_light(&self, position: &BlockPos, sky_light: u8) -> bool {
        self.is_within_build_height(position) && sky_light >= MAX_LIGHT_LEVEL
    }

    const fn is_within_build_height(&self, position: &BlockPos) -> bool {
        position.0.y >= self.dimension.min_y
            && position.0.y < self.dimension.min_y + self.dimension.height
    }

    pub fn set_block_light_level(&self, position: &BlockPos, light_level: u8) {
        let _ = self
            .level
            .light_engine
            .set_block_light_level(&self.level, position, light_level);
    }

    pub fn set_sky_light_level(&self, position: &BlockPos, light_level: u8) {
        let _ = self
            .level
            .light_engine
            .set_sky_light_level(&self.level, position, light_level);
    }

    pub fn get_biome(&self, position: &BlockPos) -> &'static Biome {
        self.level.try_get_biome(position).unwrap_or(&Biome::PLAINS)
    }

    pub fn schedule_block_tick(
        &self,
        block: &Block,
        block_pos: BlockPos,
        delay: impl Into<i32>,
        priority: TickPriority,
    ) {
        self.level
            .schedule_block_tick(block, block_pos, delay, priority);
    }

    pub fn schedule_fluid_tick(
        &self,
        fluid: &'static Fluid,
        block_pos: BlockPos,
        delay: impl Into<i32>,
        priority: TickPriority,
    ) {
        self.level
            .schedule_fluid_tick(fluid, block_pos, delay, priority);
    }

    pub fn is_block_tick_scheduled(&self, block_pos: &BlockPos, block: &Block) -> bool {
        self.level.is_block_tick_scheduled(block_pos, block)
    }

    /// Returns whether `(block_pos, block)` is queued to run later in the current tick
    /// (vanilla `LevelTicks.willTickThisTick`).
    pub fn will_block_tick_this_tick(&self, block_pos: &BlockPos, block: &Block) -> bool {
        self.lock_block_ticks_this_tick()
            .contains(*block_pos, block.id)
    }

    fn lock_block_ticks_this_tick(&self) -> std::sync::MutexGuard<'_, BlockTicksThisTick> {
        self.block_ticks_this_tick
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn is_fluid_tick_scheduled(&self, block_pos: &BlockPos, fluid: &Fluid) -> bool {
        self.level.is_fluid_tick_scheduled(block_pos, fluid)
    }

    /// Close container screens for all players who have a container open at the given block position.
    pub fn close_container_screens_at(&self, position: &BlockPos) {
        let players = self.players.load();
        for player in players.iter() {
            if player.open_container_pos.load() == Some(*position) {
                player.close_handled_screen();
            }
        }
    }

    pub fn fire_item_spawn_event(&self, entity: &Entity, stack: &ItemStack) -> bool {
        let mut item_event = crate::plugin::api::events::entity::item_spawn::ItemSpawnEvent::new(
            entity.entity_id,
            entity.pos.load(),
            stack.item.registry_key.to_string(),
        );
        if let Some(server) = self.server.upgrade() {
            item_event = server.plugin_manager.fire_blocking(&server, item_event);
        }
        !item_event.cancelled
    }

    /// Vanilla `Block.popResource`, which draws the position even for an empty stack.
    pub fn drop_stack(self: &Arc<Self>, pos: &BlockPos, stack: ItemStack) {
        let half_height = f64::from(EntityType::ITEM.dimension[1]) / 2.0;
        let random = self.random();
        let spawn_pos = Vector3::new(
            f64::from(pos.0.x) + 0.5 + next_f64_between(random, -0.25, 0.25),
            f64::from(pos.0.y) + 0.5 + next_f64_between(random, -0.25, 0.25) - half_height,
            f64::from(pos.0.z) + 0.5 + next_f64_between(random, -0.25, 0.25),
        );
        self.spawn_item_at(spawn_pos, stack);
    }

    /// Spawns `stack` as an item entity at exactly `spawn_pos`, unless a plugin cancels it.
    pub fn spawn_item_at(self: &Arc<Self>, spawn_pos: Vector3<f64>, stack: ItemStack) {
        if stack.is_empty() {
            return;
        }
        let entity = Entity::new(self.clone(), spawn_pos, &EntityType::ITEM);
        if !self.fire_item_spawn_event(&entity, &stack) {
            return;
        }

        let item_entity = Arc::new(ItemEntity::new(entity, stack));
        self.spawn_entity(item_entity);
    }

    pub fn drop_stack_from_face(
        self: &Arc<Self>,
        pos: &BlockPos,
        face: BlockDirection,
        stack: ItemStack,
    ) {
        let offset = face.to_offset();
        let step_x = offset.x;
        let step_y = offset.y;
        let step_z = offset.z;

        let half_width = f64::from(EntityType::ITEM.dimension[0]) / 2.0;
        let half_height = f64::from(EntityType::ITEM.dimension[1]) / 2.0;

        let (spawn_pos, velocity) = {
            let random = self.random();
            let x = f64::from(pos.0.x)
                + 0.5
                + if step_x == 0 {
                    next_f64_between(random, -0.25, 0.25)
                } else {
                    f64::from(step_x) * (0.5 + half_width)
                };
            let y = f64::from(pos.0.y)
                + 0.5
                + if step_y == 0 {
                    next_f64_between(random, -0.25, 0.25)
                } else {
                    f64::from(step_y) * (0.5 + half_height)
                }
                - half_height;
            let z = f64::from(pos.0.z)
                + 0.5
                + if step_z == 0 {
                    next_f64_between(random, -0.25, 0.25)
                } else {
                    f64::from(step_z) * (0.5 + half_width)
                };

            let delta_x = if step_x == 0 {
                next_f64_between(random, -0.1, 0.1)
            } else {
                f64::from(step_x) * 0.1
            };
            let delta_y = if step_y == 0 {
                next_f64_between(random, 0.0, 0.1)
            } else {
                f64::from(step_y) * 0.1 + 0.1
            };
            let delta_z = if step_z == 0 {
                next_f64_between(random, -0.1, 0.1)
            } else {
                f64::from(step_z) * 0.1
            };

            (
                Vector3::new(x, y, z),
                Vector3::new(delta_x, delta_y, delta_z),
            )
        };
        if stack.is_empty() {
            return;
        }

        let entity = Entity::new(self.clone(), spawn_pos, &EntityType::ITEM);
        if !self.fire_item_spawn_event(&entity, &stack) {
            return;
        }

        let item_entity = Arc::new(ItemEntity::new_with_velocity(entity, stack, velocity, 10));
        self.spawn_entity(item_entity);
    }

    /// Returns the bolt's UUID, or `None` when a plugin cancelled the strike.
    pub fn strike_lightning(
        self: &Arc<Self>,
        pos: Vector3<f64>,
        effect_only: bool,
    ) -> Option<Uuid> {
        use puffkin_data::entity::EntityType;
        let server_ref = self.server.upgrade();
        if let Some(server_ref) = server_ref {
            let mut event =
                crate::plugin::api::events::world::lightning_strike::LightningStrikeEvent::new(
                    pos,
                    effect_only,
                );
            event = server_ref.plugin_manager.fire_blocking(&server_ref, event);
            if event.cancelled {
                return None;
            }
        }

        let id = Uuid::new_v4();
        let lightning =
            crate::entity::r#type::from_type(&EntityType::LIGHTNING_BOLT, pos, self, id);

        if let Some(bolt) = lightning
            .cast_any()
            .downcast_ref::<crate::entity::lightning::LightningBoltEntity>()
        {
            bolt.set_visual_only(effect_only);
        }

        self.spawn_entity(lightning);
        Some(id)
    }

    /* ItemScatterer.java */
    pub fn scatter_inventory(
        self: &Arc<Self>,
        position: &BlockPos,
        inventory: &Arc<dyn Inventory>,
    ) {
        for i in 0..inventory.size() {
            self.scatter_stack(
                f64::from(position.0.x),
                f64::from(position.0.y),
                f64::from(position.0.z),
                inventory.remove_stack(i),
            );
        }
    }
    pub fn scatter_stack(self: &Arc<Self>, x: f64, y: f64, z: f64, mut stack: ItemStack) {
        const TRIANGULAR_DEVIATION: f64 = 0.114_850_001_711_398_36;

        const XZ_MODE: f64 = 0.0;
        const Y_MODE: f64 = 0.2;

        let width = f64::from(EntityType::ITEM.dimension[0]);
        let half_width = width / 2.0;
        let spawn_area = 1.0 - width;

        let random = self.random();
        let x = x.floor() + random.next_f64() * spawn_area + half_width;
        let y = y.floor() + random.next_f64() * spawn_area;
        let z = z.floor() + random.next_f64() * spawn_area + half_width;

        while !stack.is_empty() {
            let item = stack.split((random.next_bounded_i32(21) + 10) as u8);
            let entity = Entity::new(self.clone(), Vector3::new(x, y, z), &EntityType::ITEM);
            let item_entity = ItemEntity::new(entity, item);
            item_entity.get_entity().velocity.store(Vector3::new(
                random.next_triangular(XZ_MODE, TRIANGULAR_DEVIATION),
                random.next_triangular(Y_MODE, TRIANGULAR_DEVIATION),
                random.next_triangular(XZ_MODE, TRIANGULAR_DEVIATION),
            ));
            self.spawn_entity(Arc::new(item_entity));
        }
    }
    /* End ItemScatterer.java */

    pub fn sync_world_event(&self, world_event: WorldEvent, position: BlockPos, data: i32) {
        self.sync_world_event_from(None, world_event, position, data);
    }

    /// Like [`Self::sync_world_event`], but skips `source`, whose client already played it.
    pub fn sync_world_event_from(
        &self,
        source: Option<&Player>,
        world_event: WorldEvent,
        position: BlockPos,
        data: i32,
    ) {
        if self.play_block_effect(source, world_event, position, data) {
            return;
        }
        let packet = CWorldEvent::new(world_event as i32, position, data, false);
        let origin = position.0.to_f64();
        let players = self.players.load();
        let recipients = players.iter().filter(|p| {
            source.is_none_or(|source| source.entity_id() != p.entity_id())
                && p.get_entity().pos.load().squared_distance_to_vec(&origin)
                    < WORLD_EVENT_RANGE * WORLD_EVENT_RANGE
        });
        Self::broadcast_java_players(&packet, recipients);
    }

    /// Sends a world event every player hears when `global_sound_events` is on, and a
    /// normal world event otherwise.
    pub fn sync_global_world_event(&self, world_event: WorldEvent, position: BlockPos, data: i32) {
        if !self.level_info.load().game_rules.global_sound_events {
            self.sync_world_event(world_event, position, data);
            return;
        }
        let Some(server) = self.server.upgrade() else {
            return;
        };
        let center = position.to_centered_f64();
        for player in server.get_all_players() {
            let player_pos = player.get_entity().pos.load();
            // Far players get it 32 blocks away in its direction, other dimensions on themselves.
            let sound_pos = if !std::ptr::eq(player.world().as_ref(), self) {
                player_pos
            } else if player_pos.squared_distance_to_vec(&center) < GLOBAL_EVENT_DISTANCE.powi(2) {
                center
            } else {
                player_pos + (center - player_pos).normalize() * GLOBAL_EVENT_DISTANCE
            };
            let packet = CWorldEvent::new(
                world_event as i32,
                BlockPos::floored_v(sound_pos),
                data,
                true,
            );
            Self::broadcast_java_players(&packet, std::iter::once(&player));
        }
    }

    pub fn set_block_destroy_stage(&self, entity_id: i32, location: BlockPos, stage: i8) {
        let chunk_pos = location.chunk_position();
        let packet = CSetBlockDestroyStage::new(entity_id.into(), location, stage);
        self.broadcast_to_chunk(chunk_pos, &packet);
    }
    #[must_use]
    pub fn is_valid(dest: BlockPos) -> bool {
        Self::is_valid_horizontally(dest) && Self::is_valid_vertically(dest.0.y)
    }
    #[must_use]
    pub fn is_valid_horizontally(dest: BlockPos) -> bool {
        // Note: 30_000_000 is not valid, but -30_000_000 is.
        (-30_000_000..30_000_000).contains(&dest.0.x)
            && (-30_000_000..30_000_000).contains(&dest.0.z)
    }
    #[must_use]
    pub fn is_valid_vertically(y: i32) -> bool {
        // Note: 20_000_000 is not valid, but -20_000_000 is.
        (-20_000_000..20_000_000).contains(&y)
    }
    #[must_use]
    pub fn is_in_build_limit(&self, dest: BlockPos) -> bool {
        self.is_in_height_limit(dest.0.y) && Self::is_valid_horizontally(dest)
    }
    #[must_use]
    pub fn is_in_height_limit(&self, y: i32) -> bool {
        (self.get_bottom_y()..=self.get_top_y()).contains(&y)
    }
    pub const fn get_bottom_y(&self) -> i32 {
        self.dimension.min_y
    }
    pub const fn get_top_y(&self) -> i32 {
        self.dimension.min_y + self.dimension.height - 1
    }
    /// Gets a `Block` from the block registry. Returns `Block::AIR` if the block was not found.
    pub fn get_block(&self, position: &BlockPos) -> &'static Block {
        self.get_block_state_id_if_loaded(position)
            .map_or(&Block::AIR, Block::from_state_id)
    }

    #[must_use]
    pub fn get_block_state_id_if_loaded(&self, position: &BlockPos) -> Option<BlockStateId> {
        if !self.is_in_build_limit(*position) {
            return None;
        }

        let (chunk_coordinate, relative) = position.chunk_and_chunk_relative_position();
        self.level.read_chunk_sync(&chunk_coordinate, |chunk| {
            chunk
                .section
                .get_block_absolute_y(relative.x as usize, relative.y, relative.z as usize)
        })?
    }

    #[must_use]
    pub fn get_block_state_if_loaded(&self, position: &BlockPos) -> Option<&'static BlockState> {
        self.get_block_state_id_if_loaded(position)
            .map(BlockState::from_id)
    }

    /// Whether `block` is in one of the loaded sections that the blocks from `min` to `max` touch.
    /// Looks at the palettes only, which is a lot faster than looking at every block.
    #[must_use]
    pub fn is_in_sections(&self, block: &Block, min: BlockPos, max: BlockPos) -> bool {
        let (min, max) = (min.0, max.0);
        let is_in_column = |x, z| {
            self.level.read_chunk_sync(&Vector2::new(x, z), |chunk| {
                let bottom = get_section_cord(chunk.section.min_y);
                let first = (get_section_cord(min.y) - bottom).max(0) as usize;
                let end = (get_section_cord(max.y) - bottom + 1).max(0) as usize;
                let sections = chunk
                    .section
                    .block_sections
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                sections.iter().take(end).skip(first).any(|palette| {
                    palette.contains_matching(|state| Block::from_state_id(state).id == block.id)
                })
            })
        };
        (get_section_cord(min.x)..=get_section_cord(max.x)).any(|x| {
            (get_section_cord(min.z)..=get_section_cord(max.z))
                .any(|z| is_in_column(x, z).unwrap_or(false))
        })
    }

    #[must_use]
    pub fn is_loaded(&self, position: &BlockPos) -> bool {
        self.get_block_state_id_if_loaded(position).is_some()
    }

    /// Whether every chunk touching the block rectangle is loaded.
    #[must_use]
    pub fn has_chunks_at(&self, x0: i32, z0: i32, x1: i32, z1: i32) -> bool {
        (x0 >> 4..=x1 >> 4).all(|chunk_x| {
            (z0 >> 4..=z1 >> 4)
                .all(|chunk_z| self.level.is_chunk_loaded(&Vector2::new(chunk_x, chunk_z)))
        })
    }

    /// Whether `pos` lies in a piece of a generated structure from the `structures` tag.
    #[must_use]
    pub fn has_structure_piece_at(
        &self,
        pos: BlockPos,
        structures: &puffkin_data::tag::Tag,
    ) -> bool {
        let wanted: Vec<_> = structures
            .values()
            .iter()
            .filter_map(puffkin_data::structures::StructureKeys::from_name)
            .collect();
        self.level
            .world_gen
            .load()
            .has_structure_piece_at(pos, &wanted)
    }

    /// A random living player in this world.
    #[must_use]
    pub fn get_random_player(&self) -> Option<Arc<Player>> {
        let players: Vec<_> = self
            .players
            .load()
            .iter()
            .filter(|player| player.living_entity.entity.is_alive())
            .cloned()
            .collect();
        self.random().choose(&players).cloned()
    }

    pub fn get_fluid(&self, position: &BlockPos) -> &'static puffkin_data::fluid::Fluid {
        let id = self.get_block_state_id(position);
        Fluid::of_block_state(id)
    }

    pub fn get_block_and_fluid(
        &self,
        position: &BlockPos,
    ) -> (
        &'static puffkin_data::Block,
        &'static puffkin_data::fluid::Fluid,
    ) {
        let id = self.get_block_state_id(position);
        (id.to_block(), Fluid::of_block_state(id))
    }

    pub fn get_fluid_and_fluid_state(&self, position: &BlockPos) -> (&'static Fluid, FluidState) {
        Fluid::fluid_state_of(self.get_block_state_id(position))
    }

    /// Whether the fluid at `position` is in `tag`, with a source counting as the still fluid.
    pub fn fluid_state_has_tag(
        &self,
        position: &BlockPos,
        tag: &'static puffkin_data::tag::Tag,
    ) -> bool {
        use puffkin_data::tag::Taggable;
        let (fluid, state) = self.get_fluid_and_fluid_state(position);
        let fluid = if !state.is_source {
            fluid
        } else if fluid.matches_type(&Fluid::WATER) {
            &Fluid::WATER
        } else if fluid.matches_type(&Fluid::LAVA) {
            &Fluid::LAVA
        } else {
            fluid
        };
        fluid.has_tag(tag)
    }

    /// Vanilla `getFluidState(pos).is(Fluids.WATER)`: source water, also inside water plants
    /// and waterlogged blocks.
    pub fn is_water_source(&self, position: &BlockPos) -> bool {
        let (fluid, state) = self.get_fluid_and_fluid_state(position);
        fluid.matches_type(&Fluid::WATER) && state.is_source
    }

    /// `FluidState#getHeight` includes the full block when the same fluid is above.
    /// Keep `state.height` as the own height used by flow-velocity calculations.
    pub fn get_fluid_height(&self, position: &BlockPos, fluid: &Fluid, state: &FluidState) -> f32 {
        if state.is_empty {
            0.0
        } else if fluid.matches_type(self.get_fluid(&position.up())) {
            1.0
        } else {
            state.height
        }
    }

    pub fn get_block_state_id(&self, position: &BlockPos) -> BlockStateId {
        self.get_block_state_id_if_loaded(position)
            .unwrap_or(Block::AIR.default_state.id)
    }

    /// Gets the `BlockState` from the block registry. Returns Air if the block state was not found.
    pub fn get_block_state(&self, position: &BlockPos) -> &'static BlockState {
        let id = self.get_block_state_id(position);
        BlockState::from_id(id)
    }

    /// Gets the Block + Block state from the Block Registry, Returns Air if the Block state has not been found
    pub fn get_block_and_state(
        &self,
        position: &BlockPos,
    ) -> (&'static Block, &'static BlockState) {
        let id = self.get_block_state_id(position);
        BlockState::from_id_with_block(id)
    }

    /// Gets the Block + state id from the Block Registry, Returns Air if the Block state has not been found
    pub fn get_block_and_state_id(&self, position: &BlockPos) -> (&'static Block, BlockStateId) {
        let id = self.get_block_state_id(position);
        (Block::from_state_id(id), id)
    }

    /// Fires `event` and returns it, or `None` if it was cancelled, `block` is not at `position`,
    /// or a handler changed the state there.
    pub fn fire_block_event<E>(&self, position: &BlockPos, block: &Block, mut event: E) -> Option<E>
    where
        E: crate::plugin::api::events::Payload + crate::plugin::api::events::Cancellable + 'static,
    {
        let state_id = self.get_block_state_id(position);
        if Block::from_state_id(state_id) != block {
            return None;
        }
        if !self.is_observed::<E>() {
            return Some(event);
        }
        if let Some(server) = self.server.upgrade() {
            event = server.plugin_manager.fire_blocking(&server, event);
        }
        (!event.cancelled() && self.get_block_state_id(position) == state_id).then_some(event)
    }

    fn active_block_entities(
        entities: &TickerLists,
        active_chunks: &FxHashSet<Vector2<i32>>,
        wanted: impl Fn(&dyn BlockEntity) -> bool,
    ) -> Vec<Arc<dyn BlockEntity>> {
        let mut snapshot = Vec::new();
        let mut add_from = |chunk: &ChunkTickers| {
            snapshot.extend(
                chunk
                    .values()
                    .filter(|entity| wanted(entity.as_ref()))
                    .cloned(),
            );
        };
        if entities.len() < active_chunks.len() {
            for chunk in entities {
                if active_chunks.contains(chunk.key()) {
                    add_from(&chunk);
                }
            }
        } else {
            for pos in active_chunks {
                if let Some(chunk) = entities.get(pos) {
                    add_from(&chunk);
                }
            }
        }
        snapshot
    }

    /// Sends output-signal updates and has the block entities saved that changed since the last
    /// flush. Only queued entities are visited: vanilla `BlockEntity.setChanged` does this work
    /// for the changed entity only, right when it changes.
    fn flush_block_entities(self: &Arc<Self>) {
        /// Rounds before the rest waits for the next tick, in case callbacks keep changing
        /// each other.
        const MAX_ROUNDS: usize = 64;
        let mut outdated = FxHashSet::default();
        // A comparator callback can change another entity, so drain until nothing is queued.
        for _ in 0..MAX_ROUNDS {
            let mut batch: Vec<BlockPos> =
                std::iter::from_fn(|| self.changed_block_entities.pop()).collect();
            if batch.is_empty() {
                break;
            }
            // Chunks tick in parallel. Within a chunk the queue keeps vanilla's update order.
            batch.sort_by_key(|pos| {
                let chunk = pos.chunk_position();
                (chunk.x, chunk.y)
            });
            for pos in batch {
                // Removed or unloaded since it was queued.
                let Some(be) = self.get_live_block_entity(&pos) else {
                    continue;
                };
                let Some(pending) = be.changes().map(BlockEntityChanges::take_pending) else {
                    continue;
                };
                if pending.unsaved {
                    outdated.insert(pos.chunk_position());
                }
                // Vanilla `BlockEntity.setChanged` -> `Level.updateNeighbourForOutputSignal`.
                if pending.comparator
                    && let Some(state_id) = self.get_block_state_id_if_loaded(&pos)
                {
                    self.update_neighbour_for_output_signal(&pos, state_id.to_block());
                }
            }
        }
        for chunk_pos in outdated {
            self.level.read_chunk_sync(&chunk_pos, |chunk| {
                self.outdate_saved_block_entities(chunk);
            });
        }
    }

    /// Mirrors `ServerLevel.updateNeighboursOnBlockSet(pos, oldState)`.
    pub fn update_neighbours_on_block_set(
        self: &Arc<Self>,
        pos: &BlockPos,
        old_state_id: BlockStateId,
    ) {
        let current_state_id = self.get_block_state_id(pos);
        let current_block = Block::from_state_id(current_state_id);
        let old_block = Block::from_state_id(old_state_id);
        if old_block != current_block {
            self.block_registry.on_state_replaced(
                self,
                old_block,
                pos,
                old_state_id,
                false,
                BlockFlags::NOTIFY_NEIGHBORS,
            );
        }
        self.update_neighbors_at(pos, current_block, None);
        if current_state_id.has_analog_output_signal() {
            self.update_neighbour_for_output_signal(pos, current_block);
        }
    }

    /// Loads custom NBT into the block entity at `pos` while preserving its `id` and coordinates.
    /// Returns `None` if no block entity exists at `pos`, or `Some(changed)` indicating whether
    /// the serialized block-entity fields changed.
    pub fn load_block_entity_nbt(
        self: &Arc<Self>,
        pos: BlockPos,
        tag: &NbtCompound,
    ) -> Option<bool> {
        let existing = self
            .get_block_entity(&pos)
            .or_else(|| self.restore_container(pos, tag))?;
        let mut before = NbtCompound::new();
        existing.write_nbt(&mut before);

        let mut load_nbt = tag.clone();
        load_nbt.put_string("id", existing.resource_location().to_string());
        load_nbt.put_int("x", pos.0.x);
        load_nbt.put_int("y", pos.0.y);
        load_nbt.put_int("z", pos.0.z);
        // A beacon menu holds the live data delegate across /data edits.
        let reloaded = if let Some(beacon) = existing.as_any().downcast_ref::<BeaconBlockEntity>() {
            beacon.load_additional(&load_nbt);
            existing.clone()
        } else if let Some(command) = existing.as_any().downcast_ref::<CommandBlockEntity>() {
            // A running command can edit its own block and still has to report its result.
            let was_auto = command.auto.load(Ordering::Relaxed);
            command.load_additional(&load_nbt);
            command_block::schedule_auto_if_needed(self, command, &pos, was_auto);
            existing.clone()
        } else {
            block_entity_from_nbt(&load_nbt)?
        };

        let mut after = NbtCompound::new();
        reloaded.write_nbt(&mut after);
        let changed = before != after;

        reloaded.set_world(Arc::downgrade(self));
        self.add_block_entity(reloaded.clone());
        let mut full_nbt = NbtCompound::new();
        reloaded.write_internal(&mut full_nbt);
        self.add_block_entity_nbt(pos, &full_nbt);

        reloaded.on_nbt_loaded(self, Some(existing.as_ref()));
        if changed {
            reloaded.set_changed(self);
        }
        let current_state_id = self.get_block_state_id(&pos);
        self.send_block_updated(&pos, current_state_id, current_state_id);
        if current_state_id.has_analog_output_signal() {
            self.update_neighbour_for_output_signal(&pos, Block::from_state_id(current_state_id));
        }

        Some(changed)
    }

    /// Mirrors `BlockInput.place(level, pos, update)`.
    pub fn place_block_input(
        self: &Arc<Self>,
        pos: &BlockPos,
        input: &crate::command::argument_types::block::BlockInput,
        flags: BlockFlags,
    ) -> bool {
        let mut state_id = if flags.contains(BlockFlags::UPDATE_KNOWN_SHAPE) {
            input.state_id
        } else {
            let shaped = self.update_from_neighbor_shapes(input.state_id, pos);
            if puffkin_data::block_properties::is_air(shaped) {
                input.state_id
            } else {
                shaped
            }
        };
        state_id = input.overwrite_defined_properties(state_id);

        let replaced_state_id = self.set_block_state(pos, state_id, flags);
        let nbt_affected = input
            .nbt
            .as_ref()
            .is_some_and(|tag| self.load_block_entity_nbt(*pos, tag) == Some(true));

        replaced_state_id != state_id || nbt_affected
    }

    pub fn is_spawning_monsters(&self) -> bool {
        let level_data = self.level_info.load();
        level_data.game_rules.spawn_mobs && level_data.game_rules.spawn_monsters
    }

    /// Returns whether monsters can be spawned in the world
    pub fn should_spawn_monsters(&self) -> bool {
        let level_data = self.level_info.load();
        level_data.game_rules.spawn_mobs
            && level_data.game_rules.spawn_monsters
            && level_data.difficulty != Difficulty::Peaceful
    }

    /// The saved NBT of the block entity at the position, if any.
    pub fn get_block_entity_nbt(&self, block_pos: &BlockPos) -> Option<NbtCompound> {
        self.get_block_entity(block_pos)
            .map(|be| block_entity_nbt(be.as_ref()))
    }

    /// Like [`Self::get_block_entity_nbt`], for a caller already inside `read_chunk_sync`
    /// of the chunk holding `block_pos`. Reading that chunk again could deadlock.
    pub fn get_block_entity_nbt_in_chunk(
        &self,
        chunk: &ChunkData,
        block_pos: &BlockPos,
    ) -> Option<NbtCompound> {
        if let Some(entity) = self.get_live_block_entity(block_pos) {
            return Some(block_entity_nbt(entity.as_ref()));
        }
        chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(block_pos)
            .cloned()
    }

    fn weak_self(&self) -> Option<Weak<Self>> {
        self.server.upgrade().and_then(|server| {
            server
                .worlds
                .load()
                .iter()
                .find(|world| world.uuid == self.uuid)
                .map(Arc::downgrade)
        })
    }

    pub(crate) fn save_heart_link(
        &self,
        heart: &crate::block::entities::creaking_heart::CreakingHeartBlockEntity,
    ) {
        let pos = heart.get_position();
        let chunk_pos = pos.chunk_position();
        self.level.read_chunk_sync(&chunk_pos, |chunk| {
            loop {
                // Read the heart outside the pending lock, as in write_block_entities_to_chunk.
                let revision = chunk.block_entity_snapshot_revision.load(Ordering::Acquire);
                let uuid = heart.creaking_uuid();
                let mut pending = chunk
                    .pending_block_entities
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if chunk.block_entity_snapshot_revision.load(Ordering::Relaxed) != revision {
                    continue;
                }
                let Some(live) = self.block_entities.get(&chunk_pos) else {
                    return;
                };
                if !live
                    .get(&pos)
                    .is_some_and(|entity| std::ptr::addr_eq(entity.as_ref(), heart))
                {
                    return;
                }
                if let Some(tag) = pending.get_mut(&pos) {
                    tag.child_tags.remove("creaking_uuid");
                    if let Some(uuid) = uuid {
                        tag.put_uuid("creaking", uuid);
                    } else {
                        tag.child_tags.remove("creaking");
                    }
                    chunk
                        .block_entity_snapshot_revision
                        .fetch_add(1, Ordering::Release);
                    chunk.mark_dirty(true);
                }
                break;
            }
        });
    }

    pub fn get_block_entity_if_chunk_loaded(&self, pos: &BlockPos) -> BlockEntityLookup {
        use puffkin_data::block_properties::CreakingHeartLikeProperties;

        if !self.is_in_build_limit(*pos) {
            // No chunk load can provide a block entity outside the world.
            return BlockEntityLookup::Loaded(None);
        }
        let (chunk_pos, relative) = pos.chunk_and_chunk_relative_position();
        self.level
            .read_chunk_sync(&chunk_pos, |chunk| {
                let state = chunk.section.get_block_absolute_y(
                    relative.x as usize,
                    relative.y,
                    relative.z as usize,
                )?;
                if !state.to_block().has_block_entity() {
                    return None;
                }
                self.promote_block_entity(chunk, pos).or_else(|| {
                    // A legacy protector can load a generated heart before chunk activation.
                    if !state.to_block().works_like(&Block::CREAKING_HEART)
                        || !CreakingHeartLikeProperties::from_state_id(state).natural
                        || chunk
                            .pending_block_entities
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .contains_key(pos)
                    {
                        return None;
                    }
                    crate::block::entities::creaking_heart::recover_generated_hearts(chunk);
                    self.promote_block_entity(chunk, pos)
                })
            })
            .map_or(BlockEntityLookup::Unloaded, BlockEntityLookup::Loaded)
    }

    pub fn get_block_entity(&self, block_pos: &BlockPos) -> Option<Arc<dyn BlockEntity>> {
        if let Some(entity) = self.get_live_block_entity(block_pos) {
            return Some(entity);
        }
        let chunk_pos = block_pos.chunk_position();

        self.level
            .read_chunk_sync(&chunk_pos, |chunk| {
                self.promote_block_entity(chunk, block_pos)
            })
            .flatten()
    }

    fn promote_block_entity(
        &self,
        chunk: &ChunkData,
        block_pos: &BlockPos,
    ) -> Option<Arc<dyn BlockEntity>> {
        let chunk_pos = block_pos.chunk_position();
        // Keep the saved entry locked until the live entity is installed so removal
        // cannot delete the NBT between reading and promoting it.
        let pending = chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(live) = self
            .block_entities
            .get(&chunk_pos)
            .and_then(|entities| entities.get(block_pos).cloned())
        {
            return Some(live);
        }
        let nbt = pending.get(block_pos)?;
        let entity = block_entity_from_nbt(nbt)?;
        if let Some(weak) = self.weak_self() {
            entity.set_world(weak);
        }
        let mut live = self.block_entities.entry(chunk_pos).or_default();
        if let Some(entity) = live.get(block_pos) {
            return Some(entity.clone());
        }
        if let Some(custom_data) = nbt
            .get_compound("PuffkinCustomData")
            .or_else(|| nbt.get_compound("BukkitValues"))
        {
            self.custom_block_entity_data
                .insert(*block_pos, custom_data.clone());
        }
        // Attached under the shard lock, so the flush finds the entity it queues.
        if let Some(changes) = entity.changes() {
            changes.attach(&self.changed_block_entities, *block_pos);
        }
        live.insert(*block_pos, entity.clone());
        self.track_block_entity(chunk_pos, *block_pos, &entity);
        // MovingBlocks::tick holds the order lock while it reads block_entities.
        drop(live);
        if MovingBlocks::is_moving_block(entity.as_ref()) {
            self.moving_blocks.track_restored(*block_pos);
        }
        Some(entity)
    }

    /// Vanilla `MovingPistonBlock.getCollisionShape`, block-local: the moved block at its
    /// current offset.
    #[must_use]
    pub fn moving_piston_collision_shapes(&self, pos: &BlockPos) -> Vec<BoundingBox> {
        self.get_block_entity(pos)
            .as_deref()
            .and_then(PistonBlockEntity::from_entity)
            .map(PistonBlockEntity::collision_shapes)
            .unwrap_or_default()
    }

    /// The block entity at `block_pos` if it is live, without restoring it from the chunk.
    #[must_use]
    pub fn get_live_block_entity(&self, block_pos: &BlockPos) -> Option<Arc<dyn BlockEntity>> {
        self.block_entities
            .get(&block_pos.chunk_position())
            .and_then(|entities| entities.get(block_pos).cloned())
    }

    /// Builds Bedrock block actor tags that are not represented by Java block states alone.
    /// Blocks that the client shows as themselves have none.
    pub fn bedrock_chunk_block_actors(
        &self,
        chunk: &ChunkData,
        known_blocks: KnownBlocks,
    ) -> Vec<NbtCompound> {
        let chunk_pos = Vector2::new(chunk.x, chunk.z);
        let live_entities: FxHashMap<_, _> = self
            .block_entities
            .get(&chunk_pos)
            .map(|entities| {
                entities
                    .iter()
                    .map(|(position, entity)| (*position, entity.clone()))
                    .collect()
            })
            .unwrap_or_default();
        // The block writer locks sections before pending NBT. Release the pending
        // lock before reading any state, including for live actors.
        let pending: Vec<_> = chunk
            .pending_block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(position, _)| !live_entities.contains_key(position))
            .map(|(position, nbt)| (*position, nbt.clone()))
            .collect();

        live_entities
            .iter()
            .filter_map(|(position, entity)| {
                let relative = position.chunk_relative_position();
                chunk
                    .section
                    .get_block_absolute_y(relative.x as usize, relative.y, relative.z as usize)
                    .filter(|state_id| !known_blocks.shows(*state_id))
                    .and_then(|state_id| {
                        bedrock_chest_block_actor(state_id, *position)
                            .or_else(|| entity.bedrock_block_actor_data(state_id))
                    })
            })
            .chain(pending.iter().filter_map(|(position, nbt)| {
                let relative = position.chunk_relative_position();
                let state_id = (chunk.section)
                    .get_block_absolute_y(relative.x as usize, relative.y, relative.z as usize)
                    .filter(|state_id| !known_blocks.shows(*state_id))?;
                bedrock_chest_block_actor(state_id, *position)
                    .or_else(|| block_entity_from_nbt(nbt)?.bedrock_block_actor_data(state_id))
            }))
            .chain(chunk_state_actors(chunk))
            .collect()
    }

    fn pending_block_entity_nbt(
        block_entity: &dyn BlockEntity,
        block_pos: BlockPos,
        chunk_data_nbt: Option<&NbtCompound>,
    ) -> Option<NbtCompound> {
        let chunk_data_nbt = chunk_data_nbt?;
        // Spawner and vault client tags omit the potentials and other persistent configuration.
        if matches!(
            block_entity.resource_location(),
            crate::block::entities::mob_spawner::MobSpawnerBlockEntity::ID
                | crate::block::entities::trial_spawner::TrialSpawnerBlockEntity::ID
                | crate::block::entities::vault::VaultBlockEntity::ID
        ) {
            return Some(block_entity_nbt(block_entity));
        }
        let mut full_nbt = chunk_data_nbt.clone();
        full_nbt.put_string("id", block_entity.resource_location().to_string());
        full_nbt.put_int("x", block_pos.0.x);
        full_nbt.put_int("y", block_pos.0.y);
        full_nbt.put_int("z", block_pos.0.z);
        if block_entity.has_loot_table() {
            let mut internal = NbtCompound::new();
            block_entity.write_internal(&mut internal);
            for key in ["LootTable", "LootTableSeed"] {
                if let Some(value) = internal.child_tags.remove(key) {
                    full_nbt.put(key, value);
                }
            }
        }
        Some(full_nbt)
    }

    /// Lists a new live block entity where it belongs, in place of the one before it.
    fn track_block_entity(
        &self,
        chunk_pos: Vector2<i32>,
        block_pos: BlockPos,
        block_entity: &Arc<dyn BlockEntity>,
    ) {
        for (list, is_listed) in self.lists_of(block_entity.as_ref()) {
            if is_listed {
                list.entry(chunk_pos)
                    .or_default()
                    .insert(block_pos, block_entity.clone());
            } else {
                Self::remove_from_list(list, chunk_pos, &block_pos);
            }
        }
    }

    /// Tells whoever waits for the block entity at `position` that its block is another one.
    pub(crate) fn count_block_entity_change(&self, position: &BlockPos) {
        if let Some(live) = self.block_entities.get(&position.chunk_position())
            && let Some(changes) = live.get(position).and_then(|entity| entity.changes())
        {
            changes.count_change();
        }
    }

    fn untrack_block_entity(
        &self,
        chunk_pos: Vector2<i32>,
        block_pos: &BlockPos,
        block_entity: &dyn BlockEntity,
    ) {
        for (list, is_listed) in self.lists_of(block_entity) {
            if is_listed {
                Self::remove_from_list(list, chunk_pos, block_pos);
            }
        }
        if let Some(changes) = block_entity.changes() {
            changes.count_change();
        }
    }

    /// The lists of live block entities by chunk, and whether this one is in them.
    fn lists_of(&self, block_entity: &dyn BlockEntity) -> [(&TickerLists, bool); 2] {
        [
            (&self.ticking_block_entities, block_entity.is_ticking()),
            (
                &self.listening_block_entities,
                block_entity.game_event_listener().is_some(),
            ),
        ]
    }

    fn remove_from_list(list: &TickerLists, chunk_pos: Vector2<i32>, block_pos: &BlockPos) {
        let removed = list
            .get_mut(&chunk_pos)
            .is_some_and(|mut listed| listed.shift_remove(block_pos).is_some());
        if removed {
            list.remove_if(&chunk_pos, |_, listed| listed.is_empty());
        }
    }

    pub fn add_block_entity(&self, block_entity: Arc<dyn BlockEntity>) {
        if let Some(weak) = self.weak_self() {
            // Only live NBT applications resolve sign text. Pending chunk entities
            // load their text before receiving a level in vanilla.
            if let Some(sign) = crate::block::entities::sign::SignEntityRef::from_block_entity(
                block_entity.as_ref(),
            ) {
                sign.resolve_lines(&weak);
            }
            block_entity.set_world(weak);
        }
        let block_pos = block_entity.get_position();
        let chunk_pos = block_pos.chunk_position();

        self.broadcast_block_entity_update(chunk_pos, block_pos, block_entity.as_ref());

        let state = self.get_block_state(&block_pos);
        if let Some(data) = bedrock_chest_block_actor(state.id, block_pos)
            .or_else(|| block_entity.bedrock_block_actor_data(state.id))
        {
            self.broadcast_bedrock_block_actor(block_pos, state.id, data);
        }

        // Track after the insert: the moving block tick drops tracked positions it can't find.
        let moving = MovingBlocks::is_moving_block(block_entity.as_ref());
        let mut live = self.block_entities.entry(chunk_pos).or_default();
        self.track_block_entity(chunk_pos, block_pos, &block_entity);
        // Attached under the shard lock, so the flush finds the entity it queues.
        if let Some(changes) = block_entity.changes() {
            changes.attach(&self.changed_block_entities, block_pos);
        }
        let replaced = live.insert(block_pos, block_entity);
        drop(live);
        if let Some(changes) = replaced.as_ref().and_then(|replaced| replaced.changes()) {
            changes.count_change();
        }
        if moving {
            self.moving_blocks.track(block_pos);
        }

        self.level.read_chunk_sync(&chunk_pos, |chunk| {
            // What is saved belongs to the block entity that was here before.
            chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&block_pos);
            self.outdate_saved_block_entities(chunk);
        });
    }

    pub fn add_block_entity_nbt(&self, block_pos: BlockPos, nbt: &NbtCompound) {
        self.store_block_entity_nbt(block_pos, nbt, None);
    }

    fn store_block_entity_nbt(
        &self,
        block_pos: BlockPos,
        nbt: &NbtCompound,
        expected: Option<&Arc<dyn BlockEntity>>,
    ) {
        let chunk_pos = block_pos.chunk_position();
        self.level.read_chunk_sync(&chunk_pos, |chunk| {
            let mut pending = chunk
                .pending_block_entities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // A listener or a concurrent removal can detach the entity during serialization.
            if let Some(expected) = expected
                && !self
                    .get_live_block_entity(&block_pos)
                    .is_some_and(|live| Arc::ptr_eq(&live, expected))
            {
                return;
            }
            pending.insert(block_pos, nbt.clone());
            chunk
                .block_entity_snapshot_revision
                .fetch_add(1, Ordering::Release);
            chunk.mark_dirty(true);
            self.pending_block_entity_migrations.push(chunk_pos);
        });
    }

    pub fn remove_block_entity(&self, block_pos: &BlockPos) {
        let chunk_pos = block_pos.chunk_position();
        let remove_live = || {
            let detached = self
                .block_entities
                .get_mut(&chunk_pos)
                .and_then(|mut live| {
                    let removed = live.remove(block_pos);
                    if let Some(entity) = &removed {
                        self.untrack_block_entity(chunk_pos, block_pos, entity.as_ref());
                    }
                    removed
                });
            if detached.is_some() {
                self.block_entities
                    .remove_if(&chunk_pos, |_, entities| entities.is_empty());
            }
            detached
        };
        // The NBT copy also serves lazy loading; leaving it revives removed entities.
        let detached = self
            .level
            .read_chunk_sync(&chunk_pos, |chunk| {
                let mut pending = chunk
                    .pending_block_entities
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let removed = remove_live();
                let removed_pending = pending.remove(block_pos).is_some();
                if removed.is_some() || removed_pending {
                    self.custom_block_entity_data.remove(block_pos);
                    chunk.mark_dirty(true);
                }
                removed
            })
            .unwrap_or_else(|| {
                let removed = remove_live();
                if removed.is_some() {
                    self.custom_block_entity_data.remove(block_pos);
                }
                removed
            });
        if let Some(entity) = detached {
            entity.set_removed(self);
        }
        self.moving_blocks.untrack(block_pos);
    }

    fn index_test_instance_pois(&self, chunk_pos: Vector2<i32>) {
        let positions = self
            .level
            .read_chunk_sync(&chunk_pos, |chunk| {
                chunk
                    .pending_block_entities
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter()
                    .filter_map(|(pos, nbt)| {
                        (nbt.get_string("id")
                            == Some(
                                crate::block::entities::test_instance_block::TestInstanceBlockBlockEntity::ID,
                            ))
                        .then_some(*pos)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if positions.is_empty() {
            return;
        }
        let mut poi = self
            .portal_poi
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for pos in positions {
            poi.add_poi(pos, PoiType::TestInstance);
        }
    }

    /// Makes the saved moving blocks of a loaded chunk live in any range, like vanilla
    /// `registerAllBlockEntitiesAfterLevelLoad`, so they also finish in the ring.
    pub fn restore_moving_blocks(&self, chunk_pos: Vector2<i32>) {
        let positions: Vec<BlockPos> = self
            .level
            .read_chunk_sync(&chunk_pos, |chunk| {
                chunk
                    .pending_block_entities
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter()
                    .filter(|(_, nbt)| nbt.get_string("id") == Some(PistonBlockEntity::ID))
                    .map(|(pos, _)| *pos)
                    .collect()
            })
            .unwrap_or_default();
        for pos in positions {
            self.get_block_entity(&pos);
        }
    }

    fn migrate_pending_block_entities(&self, chunk_pos: Vector2<i32>) {
        let positions: Vec<BlockPos> = self
            .level
            .read_chunk_sync(&chunk_pos, |chunk| {
                chunk
                    .pending_block_entities
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .keys()
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        for pos in positions {
            let already_loaded = self
                .block_entities
                .get(&chunk_pos)
                .is_some_and(|m| m.contains_key(&pos));
            if !already_loaded && let Some(entity) = self.get_block_entity(&pos) {
                self.update_block_entity(&entity);
            }
        }
    }

    /// Refresh the chunk snapshot without sending a second packet for a queued block update.
    pub(crate) fn refresh_block_entity_nbt(&self, block_entity: &Arc<dyn BlockEntity>) {
        let block_pos = block_entity.get_position();
        let chunk_pos = block_pos.chunk_position();
        let block_entity_nbt = block_entity.chunk_data_nbt();
        if let Some(full_nbt) = Self::pending_block_entity_nbt(
            block_entity.as_ref(),
            block_pos,
            block_entity_nbt.as_ref(),
        ) {
            self.store_block_entity_nbt(block_pos, &full_nbt, Some(block_entity));
        } else {
            self.level.read_chunk_sync(&chunk_pos, |chunk| {
                chunk.mark_dirty(true);
            });
        }
    }

    fn broadcast_block_entity_update(
        &self,
        chunk_pos: Vector2<i32>,
        block_pos: BlockPos,
        block_entity: &dyn BlockEntity,
    ) {
        let Some(mut nbt) = block_entity.update_packet_nbt() else {
            return;
        };
        puffkin_data::custom_item::show_block_entity(&mut nbt);
        match puffkin_nbt::Nbt::from(nbt).try_write_unnamed() {
            Ok(bytes) => {
                self.broadcast_to_chunk(
                    chunk_pos,
                    &CBlockEntityData::new(
                        block_pos,
                        VarInt(block_entity.get_id() as i32),
                        bytes.as_ref().into(),
                    ),
                );
            }
            Err(error) => {
                error!("Failed to serialize block entity update at {block_pos:?}: {error}");
            }
        }
    }

    pub fn update_block_entity(&self, block_entity: &Arc<dyn BlockEntity>) {
        let block_pos = block_entity.get_position();
        let chunk_pos = block_pos.chunk_position();

        self.broadcast_block_entity_update(chunk_pos, block_pos, block_entity.as_ref());

        self.refresh_block_entity_nbt(block_entity);
        let state = self.get_block_state(&block_pos);
        if let Some(data) = bedrock_chest_block_actor(state.id, block_pos)
            .or_else(|| block_entity.bedrock_block_actor_data(state.id))
        {
            self.broadcast_bedrock_block_actor(block_pos, state.id, data);
        }
    }

    /// Spawns an entity from its data in a structure. With `finalize` a mob gets the equipment and
    /// variant of a naturally spawned one.
    pub fn spawn_structure_entity(self: &Arc<Self>, nbt: NbtCompound, finalize: bool) {
        if let Some(entity) = self.create_structure_entity(self, nbt, finalize) {
            self.spawn_entity(entity);
        }
    }

    fn create_structure_entity(
        self: &Arc<Self>,
        level: &dyn SpawnRuleLevel,
        mut nbt: NbtCompound,
        finalize: bool,
    ) -> Option<Arc<dyn EntityBase>> {
        nbt.child_tags.remove("UUID");
        let entity = load_static_entity_from_nbt(&nbt, Vector3::default(), self)?;
        if finalize {
            finalize_spawn(&entity, level, EntitySpawnReason::Structure, None);
        }
        Some(entity)
    }

    #[must_use]
    pub fn intersects_aabb_with_hit(
        from: Vector3<f64>,
        to: Vector3<f64>,
        min: Vector3<f64>,
        max: Vector3<f64>,
    ) -> Option<(f64, BlockDirection, Vector3<f64>)> {
        let dir = to.sub(&from);
        let mut tmin: f64 = 0.0;
        let mut tmax: f64 = 1.0;

        let mut hit_axis = None;
        let mut hit_is_min = false;

        macro_rules! check_axis {
            ($axis:ident, $dir_axis:ident, $min_axis:ident, $max_axis:ident) => {{
                if dir.$dir_axis.abs() < 1e-8 {
                    if from.$dir_axis < min.$min_axis || from.$dir_axis > max.$max_axis {
                        return None;
                    }
                } else {
                    let inv_d = 1.0 / dir.$dir_axis;
                    let t_near = (min.$min_axis - from.$dir_axis) * inv_d;
                    let t_far = (max.$max_axis - from.$dir_axis) * inv_d;

                    let (t_entry, t_exit, is_min_face) = if inv_d >= 0.0 {
                        (t_near, t_far, true)
                    } else {
                        (t_far, t_near, false)
                    };

                    if t_entry > tmin {
                        tmin = t_entry;
                        hit_axis = Some(stringify!($axis));
                        hit_is_min = is_min_face;
                    }
                    tmax = tmax.min(t_exit);
                    if tmax < tmin {
                        return None;
                    }
                }
            }};
        }

        check_axis!(x, x, x, x);
        check_axis!(y, y, y, y);
        check_axis!(z, z, z, z);

        if tmax < 0.0 || tmin > 1.0 {
            return None;
        }

        let direction = match (hit_axis, hit_is_min) {
            (Some("x"), true) => BlockDirection::West,
            (Some("x"), false) => BlockDirection::East,
            (Some("y"), true) => BlockDirection::Down,
            (Some("y"), false) => BlockDirection::Up,
            (Some("z"), true) => BlockDirection::North,
            (Some("z"), false) => BlockDirection::South,
            _ => {
                if dir.y < 0.0 {
                    BlockDirection::Up
                } else if dir.y > 0.0 {
                    BlockDirection::Down
                } else {
                    BlockDirection::North
                }
            }
        };

        let t_hit = tmin.max(0.0);
        let hit_pos = from + dir * t_hit;
        Some((t_hit, direction, hit_pos))
    }

    /// Clips the segment against the outline shapes of `state`. A shapeless block,
    /// air above all, cannot be hit.
    fn clip_outline_shapes(
        state: &BlockState,
        block_pos: &BlockPos,
        from: Vector3<f64>,
        to: Vector3<f64>,
    ) -> Option<(BlockDirection, Vector3<f64>)> {
        let mut closest_hit: Option<(f64, BlockDirection, Vector3<f64>)> = None;

        for shape in state.get_block_outline_shapes_at(block_pos) {
            let world_min = shape.min.add(&block_pos.0.to_f64());
            let world_max = shape.max.add(&block_pos.0.to_f64());

            if let Some((t, dir, hit_pos)) =
                Self::intersects_aabb_with_hit(from, to, world_min, world_max)
                && closest_hit
                    .as_ref()
                    .is_none_or(|(closest_t, _, _)| t < *closest_t)
            {
                closest_hit = Some((t, dir, hit_pos));
            }
        }

        closest_hit.map(|(_, dir, hit_pos)| (dir, hit_pos))
    }

    pub fn ray_outline_check_detailed(
        &self,
        block_pos: &BlockPos,
        from: Vector3<f64>,
        to: Vector3<f64>,
    ) -> Option<(BlockDirection, Vector3<f64>)> {
        Self::clip_outline_shapes(self.get_block_state(block_pos), block_pos, from, to)
    }

    fn ray_outline_check(
        &self,
        block_pos: &BlockPos,
        from: Vector3<f64>,
        to: Vector3<f64>,
    ) -> (bool, Option<BlockDirection>) {
        if let Some((dir, _)) = self.ray_outline_check_detailed(block_pos, from, to) {
            (true, Some(dir))
        } else {
            let state = self.get_block_state(block_pos);
            if state.outline_shapes.is_empty() {
                (true, None)
            } else {
                (false, None)
            }
        }
    }

    /// Traces a ray through the world, testing blocks and fluids according to `context`.
    /// Vanilla: `BlockGetter.clip(ClipContext)`.
    pub fn clip(
        &self,
        context: &puffkin_world::clip::ClipContext,
    ) -> puffkin_world::clip::BlockHitResult {
        puffkin_world::clip::clip(self, context)
    }

    /// Like [`Self::clip`], but a ray leaving the world border stops at it. The flag says whether
    /// the hit is the border rather than a block.
    pub fn clip_including_border(
        &self,
        context: &puffkin_world::clip::ClipContext,
    ) -> (puffkin_world::clip::BlockHitResult, bool) {
        let hit = self.clip(context);
        let Ok(border) = self.worldborder.lock() else {
            return (hit, false);
        };
        let from = context.from;
        if !border.is_within_bounds(from.x, from.z, 0.0)
            || border.is_within_bounds(hit.location.x, hit.location.z, 0.0)
        {
            return (hit, false);
        }
        let delta = hit.location - from;
        let location = border.clamp_to_bounds(hit.location);
        let border_hit = puffkin_world::clip::BlockHitResult::hit(
            location,
            BlockDirection::get_nearest(delta.x, delta.y, delta.z),
            BlockPos::floored(location.x, location.y, location.z),
            false,
        );
        (border_hit, true)
    }

    pub fn ray_trace_block(
        &self,
        start_pos: Vector3<f64>,
        end_pos: Vector3<f64>,
        include_fluids: bool,
    ) -> Option<(BlockPos, BlockDirection, Vector3<f64>)> {
        let fluid = if include_fluids {
            puffkin_world::clip::ClipFluid::Any
        } else {
            puffkin_world::clip::ClipFluid::None
        };
        let hit = self.clip(&puffkin_world::clip::ClipContext::new(
            start_pos,
            end_pos,
            puffkin_world::clip::ClipBlock::Outline,
            fluid,
        ));
        if hit.is_miss {
            None
        } else {
            Some((hit.block_pos, hit.direction, hit.location))
        }
    }

    pub fn ray_trace_entities(
        &self,
        start: Vector3<f64>,
        end: Vector3<f64>,
    ) -> Vec<(Arc<dyn EntityBase>, Vector3<f64>, f64)> {
        if start == end {
            return Vec::new();
        }

        let min_x = start.x.min(end.x) - 1.0;
        let max_x = start.x.max(end.x) + 1.0;
        let min_y = start.y.min(end.y) - 1.0;
        let max_y = start.y.max(end.y) + 1.0;
        let min_z = start.z.min(end.z) - 1.0;
        let max_z = start.z.max(end.z) + 1.0;
        let ray_box = BoundingBox::new(
            Vector3::new(min_x, min_y, min_z),
            Vector3::new(max_x, max_y, max_z),
        );

        let mut hits = Vec::new();

        for entity in self.entity_index.query(&self.entities, &ray_box) {
            let bb = entity.get_entity().bounding_box.load();
            if let Some((t, _, hit_pos)) =
                Self::intersects_aabb_with_hit(start, end, bb.min, bb.max)
            {
                let distance = (hit_pos - start).length();
                hits.push((entity, hit_pos, distance, t));
            }
        }

        for player in self
            .entity_index
            .query_players(&self.players.load(), &ray_box)
        {
            let bb = player.get_entity().bounding_box.load();
            if let Some((t, _, hit_pos)) =
                Self::intersects_aabb_with_hit(start, end, bb.min, bb.max)
            {
                let distance = (hit_pos - start).length();
                hits.push((player as Arc<dyn EntityBase>, hit_pos, distance, t));
            }
        }

        hits.sort_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal));
        hits.into_iter()
            .map(|(ent, hit_pos, dist, _)| (ent, hit_pos, dist))
            .collect()
    }

    /// Returns the closest entity the segment from `start` to `end` hits, or
    /// `None`. Convenience wrapper over [`Self::ray_trace_entities`].
    pub fn ray_trace_entity(
        &self,
        start: Vector3<f64>,
        end: Vector3<f64>,
    ) -> Option<(Arc<dyn EntityBase>, Vector3<f64>, f64)> {
        self.ray_trace_entities(start, end).into_iter().next()
    }

    /// Traces the block grid from `start_pos` to `end_pos` (vanilla
    /// `Block.clip` semantics) and returns the first block the ray actually
    /// passes through whose outline collides and whose `hit_check` returns
    /// true, together with the direction reported for that hit. The start
    /// block is tested like any other; since the ray begins inside it, the
    /// reported direction there is a fallback rather than a true entry face.
    /// Returns `None` when nothing is hit or the ray starts and ends in the
    /// same block.
    pub fn raycast(
        self: &Arc<Self>,
        start_pos: Vector3<f64>,
        end_pos: Vector3<f64>,
        hit_check: impl Fn(&BlockPos, &Arc<Self>) -> bool,
    ) -> Option<(BlockPos, BlockDirection)> {
        if start_pos == end_pos {
            return None;
        }

        let adjust = -1.0e-7f64;
        let to = end_pos.lerp(&start_pos, adjust);
        let from = start_pos.lerp(&end_pos, adjust);

        let mut block = BlockPos::floored(from.x, from.y, from.z);

        if hit_check(&block, self) {
            let (collision, direction) = self.ray_outline_check(&block, from, to);
            if let Some(dir) = direction
                && collision
            {
                return Some((block, dir));
            }
        }

        let difference = to.sub(&from);

        let step = difference.sign();

        let delta = Vector3::new(
            if step.x == 0 {
                f64::MAX
            } else {
                (f64::from(step.x)) / difference.x
            },
            if step.y == 0 {
                f64::MAX
            } else {
                (f64::from(step.y)) / difference.y
            },
            if step.z == 0 {
                f64::MAX
            } else {
                (f64::from(step.z)) / difference.z
            },
        );

        let mut next = Vector3::new(
            delta.x
                * (if step.x > 0 {
                    1.0 - (from.x - from.x.floor())
                } else {
                    from.x - from.x.floor()
                }),
            delta.y
                * (if step.y > 0 {
                    1.0 - (from.y - from.y.floor())
                } else {
                    from.y - from.y.floor()
                }),
            delta.z
                * (if step.z > 0 {
                    1.0 - (from.z - from.z.floor())
                } else {
                    from.z - from.z.floor()
                }),
        );

        while next.x <= 1.0 || next.y <= 1.0 || next.z <= 1.0 {
            let block_direction = match (next.x, next.y, next.z) {
                (x, y, z) if x < y && x < z => {
                    block.0.x += step.x;
                    next.x += delta.x;
                    if step.x > 0 {
                        BlockDirection::West
                    } else {
                        BlockDirection::East
                    }
                }
                (_, y, z) if y < z => {
                    block.0.y += step.y;
                    next.y += delta.y;
                    if step.y > 0 {
                        BlockDirection::Down
                    } else {
                        BlockDirection::Up
                    }
                }
                _ => {
                    block.0.z += step.z;
                    next.z += delta.z;
                    if step.z > 0 {
                        BlockDirection::North
                    } else {
                        BlockDirection::South
                    }
                }
            };

            if hit_check(&block, self) {
                let (collision, direction) = self.ray_outline_check(&block, from, to);
                if collision {
                    if let Some(dir) = direction {
                        return Some((block, dir));
                    }
                    return Some((block, block_direction));
                }
            }
        }

        None
    }

    /// Broadcasts a packet to all players who currently have the target chunk loaded.
    pub fn broadcast_to_chunk<P: ClientPacket>(&self, chunk_pos: Vector2<i32>, packet: &P) {
        let players = self.players.load();

        let recipients = players.iter().filter(|p| {
            p.watched_section
                .load()
                .is_within_distance(chunk_pos.x, chunk_pos.y)
        });

        Self::broadcast_java_players(packet, recipients);
    }

    pub fn broadcast_to_chunk_bedrock<P: BClientPacket>(
        &self,
        chunk_pos: Vector2<i32>,
        packet: &P,
    ) {
        let players = self.players.load();
        let recipients = players.iter().filter_map(|player| {
            if player
                .watched_section
                .load()
                .is_within_distance(chunk_pos.x, chunk_pos.y)
                && let ClientPlatform::Bedrock(client) = player.client.as_ref()
            {
                return Some(client);
            }
            None
        });
        Self::broadcast_bedrock_grouped(packet, recipients);
    }

    /// Like [`Self::broadcast_to_chunk_bedrock`] for blocks, which not all clients know.
    pub fn broadcast_blocks_to_chunk_bedrock<P: BClientPacket>(
        &self,
        chunk_pos: Vector2<i32>,
        packet: impl Fn(KnownBlocks) -> P,
    ) {
        for client in self.players.load().iter().filter_map(|player| {
            let watches = player.watched_section.load();
            let watches = watches.is_within_distance(chunk_pos.x, chunk_pos.y);
            player.client.bedrock().filter(|_| watches)
        }) {
            let packet = packet(client.known_blocks());
            Self::broadcast_bedrock_grouped(&packet, std::iter::once(client));
        }
    }

    /// Sends the block actor of a state to those who don't see a block of its own there.
    fn broadcast_bedrock_block_actor(
        &self,
        position: BlockPos,
        state: BlockStateId,
        data: NbtCompound,
    ) {
        let chunk_pos = position.chunk_position();
        let packet = CBlockActorData::new(position, data);
        let players = self.players.load();
        let recipients = players.iter().filter_map(|player| {
            let watches = player.watched_section.load();
            let client = player.client.bedrock()?;
            (watches.is_within_distance(chunk_pos.x, chunk_pos.y)
                && !client.known_blocks().shows(state))
            .then_some(client)
        });
        Self::broadcast_bedrock_grouped(&packet, recipients);
    }

    pub fn broadcast_to_chunk_editioned<J: ClientPacket, B: BClientPacket>(
        &self,
        chunk_pos: Vector2<i32>,
        je_packet: &J,
        be_packet: &B,
    ) {
        let players = self.players.load();
        let mut java_recipients = Vec::new();
        let mut bedrock_recipients = Vec::new();

        let recipients = players.iter().filter(|p| {
            p.watched_section
                .load()
                .is_within_distance(chunk_pos.x, chunk_pos.y)
        });

        for p in recipients {
            match p.client.as_ref() {
                ClientPlatform::Java(java_client) => java_recipients.push(java_client),
                ClientPlatform::Bedrock(be_client) => bedrock_recipients.push(be_client),
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }

        Self::broadcast_java_clients(je_packet, java_recipients.into_iter());
        Self::broadcast_bedrock_grouped(be_packet, bedrock_recipients.into_iter());
    }

    /// Broadcasts a packet to chunk watchers, excluding specific players.
    pub fn broadcast_to_chunk_except<P: ClientPacket>(
        &self,
        chunk_pos: Vector2<i32>,
        except: &[uuid::Uuid],
        packet: &P,
    ) {
        let players = self.players.load();

        let recipients = players.iter().filter(|p| {
            if except.contains(&p.get_entity().entity_uuid) {
                return false;
            }
            p.watched_section
                .load()
                .is_within_distance(chunk_pos.x, chunk_pos.y)
        });

        Self::broadcast_java_players(packet, recipients);
    }

    pub fn broadcast_to_chunk_except_editioned<J: ClientPacket, B: BClientPacket>(
        &self,
        chunk_pos: Vector2<i32>,
        except: &[uuid::Uuid],
        je_packet: &J,
        be_packet: &B,
    ) {
        let players = self.players.load();
        let recipients = players.iter().filter(|p| {
            if except.contains(&p.get_entity().entity_uuid) {
                return false;
            }
            p.watched_section
                .load()
                .is_within_distance(chunk_pos.x, chunk_pos.y)
        });

        let mut java_recipients = Vec::new();
        let mut bedrock_recipients = Vec::new();

        for p in recipients {
            match p.client.as_ref() {
                ClientPlatform::Java(java_client) => java_recipients.push(java_client),
                ClientPlatform::Bedrock(be_client) => bedrock_recipients.push(be_client),
                ClientPlatform::SimulatedPlayer(_) => {}
            }
        }

        Self::broadcast_java_clients(je_packet, java_recipients.into_iter());
        Self::broadcast_bedrock_grouped(be_packet, bedrock_recipients.into_iter());
    }

    pub fn emit_game_event(&self, event_key: impl Into<String>, position: Vector3<f64>) {
        self.emit_game_event_with_context(
            event_key,
            position,
            &game_event::GameEventContext::new(None, None),
        );
    }

    pub fn emit_game_event_with_context(
        &self,
        event_key: impl Into<String>,
        position: Vector3<f64>,
        context: &game_event::GameEventContext<'_>,
    ) {
        let mut event = crate::plugin::api::events::world::generic_game::GenericGameEvent::new(
            event_key.into(),
            position,
        );
        if let Some(server) = self.server.upgrade() {
            event = server.plugin_manager.fire_blocking(&server, event);
        }
        if event.cancelled {
            return;
        }
        if let Some(kind) = puffkin_data::game_event::GameEvent::from_name(&event.event_key) {
            self.post_game_event(kind, event.position, context);
        }
    }

    pub async fn unload(self: &Arc<Self>) {
        let event =
            crate::plugin::api::events::world::world_load::WorldUnloadEvent::new(self.clone());
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire(&server, event).await;
        }
    }

    async fn save_forced_chunks(&self) {
        let forced_chunks = self
            .forced_chunks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let folder = self.level.level_folder.dim_folder.clone();
        match tokio::task::spawn_blocking(move || {
            puffkin_world::world_info::data_files::write_forced_chunks(&folder, forced_chunks)
        })
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(error)) => warn!("Failed to save forced chunks: {error}"),
            Err(error) => warn!("Failed to save forced chunks: {error}"),
        }
    }

    async fn snapshot_entities(&self) {
        let live_chunks = || -> FxHashSet<_> {
            self.level
                .live_entity_chunk_positions()
                .into_iter()
                .collect()
        };
        // Validate the live set around the registry read, before writing any records.
        // An entity can move across chunks, so retry the entire scope together.
        let mut live = live_chunks();
        let entities = loop {
            let entities = self.entities.load_full();
            let current = live_chunks();
            if current.is_subset(&live) {
                break entities;
            }
            live = current;
            tokio::task::yield_now().await;
        };
        self.save_entities_by_chunk(&entities, live, false).await;
    }

    async fn snapshot_dragon_fight(&self) -> Result<Option<NbtCompound>, String> {
        let Some(mutex) = &self.dragon_fight else {
            self.snapshot_entities().await;
            return Ok(None);
        };
        let lock = || {
            mutex
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        // A crystal removal can invalidate the first snapshot. Retry once for the
        // aborted ritual, but never wait on a plugin that is itself calling save-all.
        for _ in 0..2 {
            let (revision, data, arena) = {
                let fight = lock();
                if fight.arena_updates != 0 {
                    return Err("Dragon arena update in progress".into());
                }
                let arena = if fight.is_respawning() || fight.arena_revision != 0 {
                    fight.arena_chunks().collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                (fight.arena_revision, fight.save(), arena)
            };
            self.snapshot_entities().await;
            if !arena.is_empty() {
                self.level
                    .save_chunk_snapshot(&arena)
                    .await
                    .map_err(|err| format!("Failed to save dragon arena: {err}"))?;
            }
            let mut fight = lock();
            if fight.arena_revision == revision && fight.arena_updates == 0 {
                fight.arena_revision = 0;
                if !fight.is_respawning() {
                    fight.respawn_crystals.clear();
                }
                return Ok(Some(data));
            }
        }
        Err("Dragon arena changed during save".into())
    }

    async fn save_dimension_data(&self) -> Result<(), String> {
        self.write_dimension_data().await?;
        if self.dragon_fight.is_none() && self.dimension.has_ender_dragon_fight {
            return Err("Dragon fight disabled because its save could not be loaded".into());
        }
        Ok(())
    }

    async fn write_dimension_data(&self) -> Result<(), String> {
        let _save_guard = self.dimension_data_save_lock.lock().await;
        let raids_data = {
            let _raids_tick = self
                .raids_tick_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.raids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .to_save_data()
        };
        let border_data = self
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .to_data();
        let snapshot = self.snapshot_dragon_fight().await;
        self.level.save_loaded_entity_chunks().await;
        let folder = self.level.level_folder.dim_folder.clone();
        let areas = self.areas.clone();
        tokio::task::spawn_blocking(move || {
            let areas = areas.save(&folder);
            let raids = puffkin_world::world_info::data_files::write_raids(&folder, &raids_data)
                .map_err(|err| format!("Failed to save raids: {err}"));
            let border =
                puffkin_world::world_info::data_files::write_world_border(&folder, &border_data)
                    .map_err(|err| format!("Failed to save world border: {err}"));
            if let Some(data) = snapshot? {
                puffkin_world::world_info::data_files::write_saved_data(
                    &folder,
                    dragon_fight::SAVE_FILE,
                    data,
                )
                .map_err(|err| format!("Failed to save dragon fight: {err}"))?;
            }
            raids.and(border).and(areas)
        })
        .await
        .map_err(|err| format!("Dimension save task failed: {err}"))?
    }

    pub async fn save(&self) -> Result<(), String> {
        self.save_forced_chunks().await;
        let result = self.save_dimension_data().await;

        let chunks: Vec<Vector2<i32>> = self
            .block_entities
            .iter()
            .map(|chunk_block_entities| *chunk_block_entities.key())
            .collect();
        for chunk_pos in chunks {
            self.save_block_entities(chunk_pos);
        }

        if let Ok(mut portal_poi) = self.portal_poi.try_lock()
            && let Err(error) = portal_poi.save_all()
        {
            error!("Failed to save POI: {error}");
        }

        let custom_result = {
            let custom_data = self
                .custom_data
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let path = custom_data_path(&self.level);
            // Once there is a file, empty data has to replace what it still holds.
            if custom_data.is_empty() && !path.exists() {
                Ok(())
            } else {
                puffkin_nbt::Nbt::from(custom_data.clone())
                    .try_write()
                    .map_err(|e| format!("Failed to serialize world custom data: {e}"))
                    .and_then(|bytes| {
                        std::fs::write(path, bytes)
                            .map_err(|e| format!("Failed to save world custom data: {e}"))
                    })
            }
        };

        self.level
            .should_save
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.level.level_channel.notify();

        if let Err(err) = &custom_result {
            error!("{err}");
        }
        result?;
        custom_result?;
        let save_event = crate::plugin::api::events::world::world_save::WorldSaveEvent::new(
            format!("{:?}", self.dimension),
        );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire(&server, save_event).await;
        }
        Ok(())
    }

    pub fn set_custom_data(&self, namespace: &str, key: &str, value: puffkin_nbt::tag::NbtTag) {
        let mut custom_data = self
            .custom_data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let mut namespace_data = custom_data
            .child_tags
            .remove(namespace)
            .and_then(|tag| match tag {
                puffkin_nbt::tag::NbtTag::Compound(compound) => Some(compound),
                _ => None,
            })
            .unwrap_or_default();

        namespace_data.child_tags.insert(key.into(), value);
        custom_data.child_tags.insert(
            namespace.into(),
            puffkin_nbt::tag::NbtTag::Compound(namespace_data),
        );
    }

    pub fn get_custom_data(&self, namespace: &str, key: &str) -> Option<puffkin_nbt::tag::NbtTag> {
        let custom_data = self
            .custom_data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        custom_data
            .get(namespace)?
            .extract_compound()?
            .get(key)
            .cloned()
    }

    pub fn remove_custom_data(&self, namespace: &str, key: &str) {
        let mut custom_data = self
            .custom_data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let Some(puffkin_nbt::tag::NbtTag::Compound(mut namespace_data)) =
            custom_data.child_tags.remove(namespace)
        else {
            return;
        };

        namespace_data.child_tags.remove(key);
        if !namespace_data.is_empty() {
            custom_data.child_tags.insert(
                namespace.into(),
                puffkin_nbt::tag::NbtTag::Compound(namespace_data),
            );
        }
    }

    pub fn has_custom_data(&self, namespace: &str, key: &str) -> bool {
        self.get_custom_data(namespace, key).is_some()
    }

    pub fn set_block_entity_custom_data(
        &self,
        pos: &BlockPos,
        namespace: &str,
        key: &str,
        value: puffkin_nbt::tag::NbtTag,
    ) {
        let mut entry = self.custom_block_entity_data.entry(*pos).or_default();
        let mut namespace_data = entry
            .child_tags
            .remove(namespace)
            .and_then(|tag| match tag {
                puffkin_nbt::tag::NbtTag::Compound(compound) => Some(compound),
                _ => None,
            })
            .unwrap_or_default();

        namespace_data.child_tags.insert(key.into(), value);
        entry.child_tags.insert(
            namespace.into(),
            puffkin_nbt::tag::NbtTag::Compound(namespace_data),
        );
    }

    pub fn get_block_entity_custom_data(
        &self,
        pos: &BlockPos,
        namespace: &str,
        key: &str,
    ) -> Option<puffkin_nbt::tag::NbtTag> {
        self.custom_block_entity_data
            .get(pos)?
            .get(namespace)?
            .extract_compound()?
            .get(key)
            .cloned()
    }

    pub fn remove_block_entity_custom_data(&self, pos: &BlockPos, namespace: &str, key: &str) {
        if let Some(mut entry) = self.custom_block_entity_data.get_mut(pos) {
            let Some(puffkin_nbt::tag::NbtTag::Compound(mut namespace_data)) =
                entry.child_tags.remove(namespace)
            else {
                return;
            };

            namespace_data.child_tags.remove(key);
            if !namespace_data.is_empty() {
                entry.child_tags.insert(
                    namespace.into(),
                    puffkin_nbt::tag::NbtTag::Compound(namespace_data),
                );
            }
        }
    }

    pub fn has_block_entity_custom_data(&self, pos: &BlockPos, namespace: &str, key: &str) -> bool {
        self.get_block_entity_custom_data(pos, namespace, key)
            .is_some()
    }

    pub fn populate_chunk(&self, chunk_pos: Vector2<i32>) {
        let populate_event =
            crate::plugin::api::events::world::chunk_populate::ChunkPopulateEvent::new(chunk_pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, populate_event);
        }
    }

    pub fn unload_chunk(&self, chunk_pos: Vector2<i32>) {
        let unload_event =
            crate::plugin::api::events::world::chunk_unload::ChunkUnloadEvent::new(chunk_pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, unload_event);
        }
    }

    pub fn load_entities(&self, chunk_pos: Vector2<i32>, entity_count: usize) {
        let load_event = crate::plugin::api::events::world::entities_load::EntitiesLoadEvent::new(
            chunk_pos,
            entity_count,
        );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, load_event);
        }
    }

    pub fn unload_entities(&self, chunk_pos: Vector2<i32>, entity_count: usize) {
        let unload_event =
            crate::plugin::api::events::world::entities_unload::EntitiesUnloadEvent::new(
                chunk_pos,
                entity_count,
            );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, unload_event);
        }
    }

    #[must_use]
    pub fn get_loot_table(&self, key: &str) -> Option<crate::world::loot::LootTableHandle> {
        self.server.upgrade().map_or_else(
            || crate::world::loot::get_loot_table(key),
            |server| server.datapack_manager.get_loot_table(key),
        )
    }

    pub fn generate_loot(&self, loot_table: String) {
        let loot_event =
            crate::plugin::api::events::world::loot_generate::LootGenerateEvent::new(loot_table);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, loot_event);
        }
    }

    pub fn skip_time(&self, skip_amount: i64) {
        let time_event =
            crate::plugin::api::events::world::time_skip::TimeSkipEvent::new(skip_amount);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, time_event);
        }
    }

    pub fn trigger_raid(&self, pos: BlockPos) {
        let raid_event = crate::plugin::api::events::raid::raid_trigger::RaidTriggerEvent::new(pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, raid_event);
        }
    }

    pub fn spawn_raid_wave(&self, wave: u32, pos: BlockPos) {
        let wave_event =
            crate::plugin::api::events::raid::raid_spawn_wave::RaidSpawnWaveEvent::new(wave, pos);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, wave_event);
        }
    }

    pub fn finish_raid(&self, victory: bool) {
        let raid_event =
            crate::plugin::api::events::raid::raid_finish::RaidFinishEvent::new(victory);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, raid_event);
        }
    }

    pub fn stop_raid(&self, reason: String) {
        let raid_event = crate::plugin::api::events::raid::raid_stop::RaidStopEvent::new(reason);
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, raid_event);
        }
    }

    pub fn async_structure_generate(
        &self,
        world_name: String,
        structure_name: String,
        pos: BlockPos,
    ) {
        let event = crate::plugin::api::events::world::async_structure_generate::AsyncStructureGenerateEvent::new(
            world_name,
            structure_name,
            pos,
        );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, event);
        }
    }

    pub fn async_structure_spawn(&self, world_name: String, structure_name: String, pos: BlockPos) {
        let event =
            crate::plugin::api::events::world::async_structure_spawn::AsyncStructureSpawnEvent::new(
                world_name,
                structure_name,
                pos,
            );
        if let Some(server) = self.server.upgrade() {
            server.plugin_manager.fire_blocking(&server, event);
        }
    }
}

impl BlockAccessor for World {
    fn get_block(&self, position: &BlockPos) -> &'static Block {
        self.get_block_state_id_if_loaded(position)
            .map_or(&Block::AIR, Block::from_state_id)
    }
    fn get_block_state(&self, position: &BlockPos) -> &'static BlockState {
        self.get_block_state_id_if_loaded(position)
            .map_or(Block::AIR.default_state, BlockState::from_id)
    }

    fn get_block_state_id(&self, position: &BlockPos) -> BlockStateId {
        self.get_block_state_id_if_loaded(position)
            .unwrap_or(Block::AIR.default_state.id)
    }

    fn get_block_and_state(&self, position: &BlockPos) -> (&'static Block, &'static BlockState) {
        let id = self
            .get_block_state_id_if_loaded(position)
            .unwrap_or(Block::AIR.default_state.id);
        BlockState::from_id_with_block(id)
    }

    fn moving_piston_collision_shapes(&self, position: &BlockPos) -> Vec<BoundingBox> {
        self.moving_piston_collision_shapes(position)
    }
}

impl ShapeUpdateLevel for World {
    fn schedule_block_tick(
        &self,
        block: &Block,
        pos: BlockPos,
        delay: i32,
        priority: TickPriority,
    ) {
        self.schedule_block_tick(block, pos, delay, priority);
    }

    fn schedule_fluid_tick(&self, fluid: &'static Fluid, pos: BlockPos, delay: i32) {
        self.schedule_fluid_tick(fluid, pos, delay, TickPriority::Normal);
    }

    fn is_block_tick_scheduled(&self, pos: &BlockPos, block: &Block) -> bool {
        self.is_block_tick_scheduled(pos, block)
    }

    fn next_bounded_i32(&self, bound: i32) -> i32 {
        self.random().next_bounded_i32(bound)
    }
}

#[must_use]
pub fn bedrock_block_breaking_rate(speed: f32) -> i32 {
    (speed.clamp(0.0, 1.0) * f32::from(u16::MAX)) as i32
}

/// Fixed radius-8 spawning footprint around every player that loads chunks,
/// independent of simulation distance.
pub fn natural_spawn_chunk_count(player_chunks: impl Iterator<Item = Vector2<i32>>) -> i32 {
    ChunkRows::around(player_chunks, natural_spawner::SPAWN_DISTANCE_CHUNK).count() as i32
}

#[derive(Default)]
pub struct NaturalSpawnChunkCache {
    player_chunks: Vec<Vector2<i32>>,
    count: i32,
}

impl NaturalSpawnChunkCache {
    fn count(&mut self, mut player_chunks: Vec<Vector2<i32>>) -> i32 {
        player_chunks.sort_unstable_by_key(|pos| (pos.x, pos.y));
        player_chunks.dedup();
        if self.player_chunks != player_chunks {
            self.count = natural_spawn_chunk_count(player_chunks.iter().copied());
            self.player_chunks = player_chunks;
        }
        self.count
    }
}

/// Vanilla `ServerChunkCache.tickChunks` gates persistent categories on game
/// time, so daylight changes do not shift the 400-tick schedule.
fn spawn_persistent(world: &World) -> bool {
    world.get_world_age() % 400 == 0
}

pub fn spawn_list_for_tick(
    world: &World,
    spawn_state: &SpawnState,
    spawn_mobs: bool,
    spawn_enemies: bool,
) -> Vec<&'static MobCategory> {
    let spawn_passives = spawn_persistent(world) && spawn_mobs;
    natural_spawner::get_filtered_spawning_categories(
        spawn_state,
        spawn_mobs,
        spawn_enemies,
        spawn_passives,
    )
}

impl ChunkSaveHook for World {
    fn before_chunk_save(&self, chunk: &ChunkData, unloading: bool) {
        self.sync_block_entities_to_chunk(chunk, unloading);
    }
}

pub struct WorldPortal(pub Arc<World>);

// Pure Beauty :cap:
impl WorldPortalExt for WorldPortal {
    fn can_place_at(
        &self,
        block: &puffkin_data::Block,
        state: &BlockState,
        block_accessor: &dyn BlockAccessor,
        block_pos: &BlockPos,
    ) -> bool {
        self.0.block_registry.can_place_at(
            None,
            None,
            block_accessor,
            None,
            block,
            state,
            block_pos,
            None,
            None,
        )
    }

    fn update_shape(
        &self,
        level: &dyn ShapeUpdateLevel,
        state_id: BlockStateId,
        pos: &BlockPos,
        direction: BlockDirection,
        neighbor_pos: &BlockPos,
        neighbor_state_id: BlockStateId,
    ) -> BlockStateId {
        self.0.block_registry.get_state_for_neighbor_update(
            level,
            None,
            state_id.to_block(),
            state_id,
            pos,
            direction,
            neighbor_pos,
            neighbor_state_id,
        )
    }

    fn spawn_mobs_for_chunk_generation(
        &self,
        cache: &dyn GenerationCache,
        biome: &'static Biome,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Vec<NbtCompound> {
        natural_spawner::spawn_mobs_for_chunk_generation(&self.0, cache, biome, chunk_x, chunk_z)
    }

    fn create_structure_entity(
        &self,
        cache: &dyn GenerationCache,
        nbt: NbtCompound,
        finalize: bool,
    ) -> Option<NbtCompound> {
        let world = &self.0;
        let region = SpawnRegion { world, cache };
        let entity = world.create_structure_entity(&region, nbt, finalize)?;
        Some(save_with_riders(&entity))
    }

    fn add_generated_entities(&self, entities: Vec<NbtCompound>) {
        for nbt in entities {
            let Some(root) = load_entity_from_nbt(&nbt, Vector3::default(), &self.0) else {
                continue;
            };
            for entity in self_and_passengers(&root) {
                self.0.spawn_entity(entity);
            }
        }
    }
}

struct CubicCurve {
    a: f32,
    b: f32,
    c: f32,
}

impl CubicCurve {
    fn new(v1: f32, v2: f32) -> Self {
        Self {
            a: 3.0 * v1 - 3.0 * v2 + 1.0,
            b: -6.0 * v1 + 3.0 * v2,
            c: 3.0 * v1,
        }
    }

    fn sample(&self, t: f32) -> f32 {
        ((self.a * t + self.b) * t + self.c) * t
    }

    fn sample_gradient(&self, t: f32) -> f32 {
        (3.0 * self.a * t + 2.0 * self.b) * t + self.c
    }
}

/// Calculates the celestial (sun) angle fraction in `[0.0, 1.0]`.
/// Matches vanilla 26.2 `EnvironmentAttributes.SUN_ANGLE` easing with `symmetricCubicBezier(0.362, 0.241)`.
#[must_use]
pub fn calculate_celestial_angle(time_of_day: i64) -> f32 {
    let ticks = time_of_day.rem_euclid(24000);
    let alpha = if ticks < 6000 {
        (ticks + 18000) as f32 / 24000.0
    } else {
        (ticks - 6000) as f32 / 24000.0
    };

    let x_curve = CubicCurve::new(0.362, 0.638);
    let y_curve = CubicCurve::new(0.241, 0.759);

    let mut t = alpha;
    let mut solved = false;
    for _ in 0..4 {
        let error = x_curve.sample(t) - alpha;
        if error.abs() < 1e-5 {
            solved = true;
            break;
        }
        let gradient = x_curve.sample_gradient(t);
        if gradient < 1e-5 {
            break;
        }
        t -= (error / gradient).clamp(-0.25, 0.25);
    }

    if !solved {
        let mut t0 = 0.0f32;
        let mut t1 = 1.0f32;
        for _ in 0..64 {
            if t0 >= t1 {
                break;
            }
            let error = x_curve.sample(t) - alpha;
            if error.abs() < 1e-5 {
                break;
            }
            if error < 0.0 {
                t0 = t;
            } else {
                t1 = t;
            }
            t = f32::midpoint(t1, t0);
        }
    }

    y_curve.sample(t)
}

fn saving_vehicle(entity: &dyn EntityBase) -> Option<Arc<dyn EntityBase>> {
    entity
        .get_entity()
        .get_vehicle()
        .filter(|vehicle| vehicle.get_player().is_none() && !vehicle.get_entity().is_removed())
}

fn is_saved_as_passenger(entity: &dyn EntityBase) -> bool {
    saving_vehicle(entity).is_some()
}

fn saved_chunk_pos(entity: &dyn EntityBase) -> Vector2<i32> {
    saving_vehicle(entity).map_or_else(
        || entity.get_entity().chunk_pos.load(),
        |vehicle| saved_chunk_pos(vehicle.as_ref()),
    )
}

/// Puts `fresh` in the records of a chunk.
///
/// Those of a live chunk were already spawned, so `fresh` replaces all but those of mobs whose pack
/// is gone. Otherwise the records are the only copy of unspawned entities, so they stay and are only
/// replaced by UUID.
pub fn merge_entity_records(data: &mut Vec<NbtCompound>, live: bool, fresh: Vec<NbtCompound>) {
    if live {
        data.retain(is_missing);
        data.extend(fresh);
        return;
    }

    for record in fresh {
        if let Some(uuid) = record.get_uuid("UUID") {
            data.retain(|existing| existing.get_uuid("UUID") != Some(uuid));
        }
        data.push(record);
    }
}

/// Whether the record is of a mob that a pack added, which isn't there any more.
fn is_missing(record: &NbtCompound) -> bool {
    record.get_string("id").is_some_and(|id| {
        let is_of_pack =
            (id.split_once(':')).is_some_and(|(namespace, _)| namespace != "minecraft");
        is_of_pack && EntityType::from_name(id).is_none()
    })
}

/// Moves the records of missing mobs to `missing`, and tells if `record` itself is of one. Those
/// that ride another entity stop riding it.
fn take_missing(record: &mut NbtCompound, missing: &mut Vec<NbtCompound>) -> bool {
    if is_missing(record) {
        missing.push(std::mem::take(record));
        return true;
    }
    if let Some(NbtTag::List(riders)) = record.child_tags.get_mut("Passengers") {
        riders.retain_mut(|rider| match rider {
            NbtTag::Compound(rider) => !take_missing(rider, missing),
            _ => true,
        });
    }
    false
}

fn block_entity_nbt(block_entity: &dyn BlockEntity) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    block_entity.write_internal(&mut nbt);
    nbt
}

#[cfg(test)]
mod tests;
