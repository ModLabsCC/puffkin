use crate::block::PathComputationType;
use crate::entity::EntityBase;
use crate::entity::mob::spawn::{
    EntitySpawnReason, SpawnGroupData, SpawnRuleLevel, finalize_spawn, save_with_riders,
};
use crate::entity::r#type::{check_spawn_rules, from_type};
use crate::world::World;
use crate::world::border::Worldborder;
use crate::world::entity_list::EntityList;
use crate::world::environment::EnvironmentAttributes;
use crate::world::spawner::spawn_reach::{SpawnReach, SpawnReaches};
use puffkin_data::biome::Spawner;
use puffkin_data::block_properties::CampfireLikeProperties;
use puffkin_data::chunk::Biome;
use puffkin_data::chunk_view_lut::get_chebyshev_square;
use puffkin_data::entity::{EntityType, MobCategory, SpawnLocation};
use puffkin_data::fluid::Fluid;
use puffkin_data::structures::StructureKeys;
use puffkin_data::tag::Block::{
    MINECRAFT_CAMPFIRES, MINECRAFT_FIRE, MINECRAFT_PREVENT_MOB_SPAWNING_INSIDE,
};
use puffkin_data::tag::Fluid::{MINECRAFT_LAVA, MINECRAFT_WATER};
use puffkin_data::tag::WorldgenBiome::MINECRAFT_REDUCE_WATER_AMBIENT_SPAWNS;
use puffkin_data::tag::{Tag, Taggable};
use puffkin_data::{Block, BlockDirection, BlockState, SpawnFloorPredicate};
use puffkin_nbt::compound::NbtCompound;
use puffkin_profiler::scope;
use puffkin_util::GameMode;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::chunk_order::vanilla_order;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::{RandomSource, legacy_rand::LegacyRand};
use puffkin_world::chunk::{ChunkData, ChunkHeightmapType};
use puffkin_world::generation::proto_chunk::GenerationCache;
use puffkin_world::world::BlockAccessor;
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSlice;
use rustc_hash::{FxHashMap, FxHashSet};
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use uuid::Uuid;

const MAGIC_NUMBER: i32 = 17 * 17;

pub(crate) const SPAWN_DISTANCE_CHUNK: u8 = 8;

pub struct MobCounts([AtomicI32; 8]);

impl Default for MobCounts {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicI32::new(0)))
    }
}

impl fmt::Debug for MobCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|a| a.load(Relaxed)))
            .finish()
    }
}

impl Clone for MobCounts {
    fn clone(&self) -> Self {
        Self(std::array::from_fn(|i| {
            AtomicI32::new(self.0[i].load(Relaxed))
        }))
    }
}

impl MobCounts {
    #[inline]
    pub fn add(&self, category: &'static MobCategory) {
        self.0[category.id].fetch_add(1, Relaxed);
    }

    fn add_all(&self, other: &Self) {
        for (count, added) in self.0.iter().zip(&other.0) {
            count.fetch_add(added.load(Relaxed), Relaxed);
        }
    }

    #[inline]
    pub fn remove(&self, category: &'static MobCategory) {
        self.0[category.id].fetch_sub(1, Relaxed);
    }

    #[inline]
    pub fn can_spawn(&self, category: &'static MobCategory) -> bool {
        self.0[category.id].load(Relaxed) < category.max
    }
}

/// Mob categories, one bit for each ID.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct CategorySet(u8);

impl CategorySet {
    const fn contains(self, category: &MobCategory) -> bool {
        self.0 & (1 << category.id) != 0
    }

    const fn insert(&mut self, category: &MobCategory) {
        self.0 |= 1 << category.id;
    }
}

/// Players further away from a chunk's center don't keep mobs spawning in it.
const MAX_SPAWN_DISTANCE: f64 = 128.0;
const MAX_SPAWN_DISTANCE_SQ: f64 = MAX_SPAWN_DISTANCE * MAX_SPAWN_DISTANCE;

/// The players that mobs spawn around, sorted by their x. Those near a place are next to each
/// other, so a search only has to look at them.
#[derive(Default, Clone)]
pub struct LocalMobCapCalculator {
    x: Box<[f64]>,
    y: Box<[f64]>,
    z: Box<[f64]>,
    mob_counts: Box<[MobCounts]>,
    /// In the order of the world's players.
    chunks: Box<[Vector2<i32>]>,
}

impl fmt::Debug for LocalMobCapCalculator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalMobCapCalculator")
            .field("world", &"<skipped>")
            .finish()
    }
}

/// Whether vanilla ticks the blocks of a chunk, which it also does right beside the
/// `active_chunks` that tick entities.
fn ticks_blocks(active_chunks: &FxHashSet<Vector2<i32>>, pos: Vector2<i32>) -> bool {
    active_chunks.contains(&pos)
        || (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dz| (dx, dz)))
            .any(|(dx, dz)| active_chunks.contains(&pos.add_raw(dx, dz)))
}

impl LocalMobCapCalculator {
    fn for_world(world: &World) -> Self {
        let players = world.chunk_loading_players();
        let players = players
            .iter()
            .filter(|player| player.gamemode.load() != GameMode::Spectator)
            .map(|player| {
                let entity = player.get_entity();
                (entity.pos.load(), entity.chunk_pos.load())
            });
        let (positions, chunks) = players.unzip();
        Self::new(positions, chunks)
    }

    fn new(mut positions: Vec<Vector3<f64>>, chunks: Vec<Vector2<i32>>) -> Self {
        positions.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
        Self {
            x: positions.iter().map(|pos| pos.x).collect(),
            y: positions.iter().map(|pos| pos.y).collect(),
            z: positions.iter().map(|pos| pos.z).collect(),
            mob_counts: positions.iter().map(|_| MobCounts::default()).collect(),
            chunks: chunks.into(),
        }
    }

    fn calc_distance(chunk_pos: Vector2<i32>, x: f64, z: f64) -> f64 {
        let dx = f64::from((chunk_pos.x << 4) + 8) - x;
        let dy = f64::from((chunk_pos.y << 4) + 8) - z;
        dx * dx + dy * dy
    }

    /// The players no further than [`MAX_SPAWN_DISTANCE`] away from `x`, looking at their x only.
    fn players_along_x(&self, x: f64) -> Range<usize> {
        let start = self
            .x
            .partition_point(|&player| player < x - MAX_SPAWN_DISTANCE);
        let near = &self.x[start..];
        start..start + near.partition_point(|&player| player <= x + MAX_SPAWN_DISTANCE)
    }

    /// Vanilla `ChunkMap.getPlayersCloseForSpawning`.
    fn players_near(&self, chunk_pos: Vector2<i32>) -> impl Iterator<Item = usize> {
        self.players_along_x(f64::from((chunk_pos.x << 4) + 8))
            .filter(move |&player| {
                Self::calc_distance(chunk_pos, self.x[player], self.z[player])
                    < MAX_SPAWN_DISTANCE_SQ
            })
    }

    /// The squared distance to the nearest player, or infinity if all of them are further away
    /// than [`MAX_SPAWN_DISTANCE`].
    fn near_player_distance_sq(&self, pos: &Vector3<f64>) -> f64 {
        let distance_sq = self.nearest_distance_sq(self.players_along_x(pos.x), pos);
        if distance_sq <= MAX_SPAWN_DISTANCE_SQ {
            distance_sq
        } else {
            f64::INFINITY
        }
    }

    /// Whether a player is close enough to any place that a group from `pos` can get to.
    fn is_player_in_reach(&self, pos: &Vector3<f64>, reach: SpawnReach) -> bool {
        let along_x = reach.drift + reach.player_distance;
        let start = self.x.partition_point(|&x| x < pos.x - along_x);
        let players = self.x[start..].iter().zip(&self.y[start..]);
        let mut players = players
            .zip(&self.z[start..])
            .take_while(|((x, _), _)| **x <= pos.x + along_x);
        players.any(|((x, y), z)| {
            let dx = ((pos.x - x).abs() - reach.drift).max(0.0);
            let dz = ((pos.z - z).abs() - reach.drift).max(0.0);
            let dy = pos.y - y;
            dx * dx + dy * dy + dz * dz <= reach.player_distance * reach.player_distance
        })
    }

    fn nearest_player_distance_sq(&self, pos: &Vector3<f64>) -> f64 {
        self.nearest_distance_sq(0..self.x.len(), pos)
    }

    fn nearest_distance_sq(&self, players: Range<usize>, pos: &Vector3<f64>) -> f64 {
        /// The compiler turns this many into vector instructions.
        const LANES: usize = 4;
        let distance_sq = |x: f64, y: f64, z: f64| {
            let (dx, dy, dz) = (pos.x - x, pos.y - y, pos.z - z);
            dx * dx + dy * dy + dz * dz
        };
        let (x, x_rest) = self.x[players.clone()].as_chunks::<LANES>();
        let (y, y_rest) = self.y[players.clone()].as_chunks::<LANES>();
        let (z, z_rest) = self.z[players].as_chunks::<LANES>();
        let mut nearest = [f64::INFINITY; LANES];
        for ((x, y), z) in x.iter().zip(y).zip(z) {
            for lane in 0..LANES {
                let distance_sq = distance_sq(x[lane], y[lane], z[lane]);
                if distance_sq < nearest[lane] {
                    nearest[lane] = distance_sq;
                }
            }
        }
        let rest = x_rest.iter().zip(y_rest).zip(z_rest);
        rest.map(|((&x, &y), &z)| distance_sq(x, y, z))
            .chain(nearest)
            .fold(f64::INFINITY, f64::min)
    }

    /// Collects those of `active_chunks` that vanilla's `ChunkMap.collectSpawningChunks` finds.
    pub fn collect_spawning_chunks(
        &self,
        active_chunks: &FxHashSet<Vector2<i32>>,
        found: &mut FxHashSet<Vector2<i32>>,
    ) {
        let offsets = get_chebyshev_square(SPAWN_DISTANCE_CHUNK);
        for player in &self.chunks {
            for &(dx, dz) in offsets {
                let chunk_pos = player.add_raw(i32::from(dx), i32::from(dz));
                if !found.contains(&chunk_pos)
                    && self.players_near(chunk_pos).next().is_some()
                    && ticks_blocks(active_chunks, chunk_pos)
                {
                    found.insert(chunk_pos);
                }
            }
        }
    }

    /// All chunks vanilla's `naturalSpawnChunkCounter` has, in the order it returns them.
    #[must_use]
    pub fn chunks_around_players_in_order(&self) -> Vec<Vector2<i32>> {
        let mut chunks = self.chunks.to_vec();
        let mut known = FxHashSet::default();
        chunks.retain(|pos| known.insert(*pos));
        let mut ring = 0;
        for _ in 0..SPAWN_DISTANCE_CHUNK {
            let end = chunks.len();
            for i in ring..end {
                for (dx, dz) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
                    let neighbour = chunks[i].add_raw(dx, dz);
                    if known.insert(neighbour) {
                        chunks.push(neighbour);
                    }
                }
            }
            ring = end;
        }
        vanilla_order(chunks)
    }

    pub fn add_mob(&self, chunk_pos: Vector2<i32>, category: &'static MobCategory) {
        for player in self.players_near(chunk_pos) {
            self.mob_counts[player].add(category);
        }
    }

    fn add_mobs(&self, chunk_pos: Vector2<i32>, counts: &MobCounts) {
        for player in self.players_near(chunk_pos) {
            self.mob_counts[player].add_all(counts);
        }
    }

    pub fn remove_mob(&self, chunk_pos: Vector2<i32>, category: &'static MobCategory) {
        for player in self.players_near(chunk_pos) {
            self.mob_counts[player].remove(category);
        }
    }

    fn can_spawn(&self, category: &'static MobCategory, chunk_pos: Vector2<i32>) -> bool {
        self.players_near(chunk_pos)
            .any(|player| self.mob_counts[player].can_spawn(category))
    }

    /// Those of `categories` that can spawn in a chunk, or `None` without a player near it.
    fn spawnable(
        &self,
        categories: &[&'static MobCategory],
        chunk_pos: Vector2<i32>,
    ) -> Option<CategorySet> {
        let mut players = self.players_near(chunk_pos).peekable();
        players.peek()?;
        let mut spawnable = CategorySet::default();
        let mut left = categories.len();
        for player in players {
            for category in categories {
                if !spawnable.contains(category) && self.mob_counts[player].can_spawn(category) {
                    spawnable.insert(category);
                    left -= 1;
                }
            }
            if left == 0 {
                break;
            }
        }
        Some(spawnable)
    }

    /// All chunks that can be near a player, sorted.
    #[must_use]
    pub fn chunks_around_players(&self) -> Vec<Vector2<i32>> {
        ChunkRows::around(self.chunks.iter().copied(), SPAWN_DISTANCE_CHUNK).chunks()
    }
}

/// Chunks as one bit each, for 64 of them along z.
#[derive(Default)]
pub struct ChunkRows(FxHashMap<Vector2<i32>, u64>);

impl ChunkRows {
    const BITS: i32 = u64::BITS as i32;

    /// The squares that reach `radius` chunks from each of `centers`.
    #[must_use]
    pub fn around(centers: impl Iterator<Item = Vector2<i32>>, radius: u8) -> Self {
        let radius = i32::from(radius);
        let mut rows = Self::default();
        for center in centers {
            let (first, last) = (center.y - radius, center.y + radius);
            for row in first.div_euclid(Self::BITS)..=last.div_euclid(Self::BITS) {
                let start = row * Self::BITS;
                let from_first = u64::MAX << (first - start).max(0);
                let to_last = u64::MAX >> (Self::BITS - 1 - (last - start).min(Self::BITS - 1));
                for x in center.x - radius..=center.x + radius {
                    *rows.0.entry(Vector2::new(x, row)).or_default() |= from_first & to_last;
                }
            }
        }
        rows
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.0.values().map(|row| row.count_ones() as usize).sum()
    }

    fn chunks(self) -> Vec<Vector2<i32>> {
        let mut chunks = Vec::with_capacity(self.count());
        let mut rows: Vec<_> = self.0.into_iter().collect();
        rows.sort_unstable_by_key(|(pos, _)| (pos.x, pos.y));
        for (pos, mut row) in rows {
            while row != 0 {
                let z = pos.y * Self::BITS + row.trailing_zeros() as i32;
                chunks.push(Vector2::new(pos.x, z));
                row &= row - 1;
            }
        }
        chunks
    }
}

#[derive(Debug, Clone)]
struct PointCharge(BlockPos, f64);

impl PointCharge {
    /// Change in spawn potential this charge adds at `pos`.
    ///
    /// Widen before subtracting, like vanilla's `Vec3i.distSqr` does with `i2d`;
    /// multiplying in `i32` overflows past ~46341 blocks before any cast runs.
    fn get_potential_change(&self, pos: &BlockPos) -> f64 {
        let dx = self.0.0.x as f64 - pos.0.x as f64;
        let dy = self.0.0.y as f64 - pos.0.y as f64;
        let dz = self.0.0.z as f64 - pos.0.z as f64;
        let dist_sq = dx * dx + dy * dy + dz * dz;
        if dist_sq == 0.0 {
            f64::INFINITY
        } else {
            self.1 / dist_sq.sqrt()
        }
    }
}

#[derive(Default, Debug)]
struct PotentialCalculator(std::sync::RwLock<Vec<PointCharge>>);

impl Clone for PotentialCalculator {
    fn clone(&self) -> Self {
        Self(std::sync::RwLock::new(
            self.0
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        ))
    }
}

impl PotentialCalculator {
    pub fn add_charge(&self, pos: &BlockPos, charge: f64) {
        if charge != 0.0 {
            self.0
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(PointCharge(*pos, charge));
        }
    }

    pub fn remove_charge(&self, pos: &BlockPos, charge: f64) {
        if charge != 0.0 {
            let mut charges = self
                .0
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(idx) = charges.iter().position(|c| c.0 == *pos && c.1 == charge) {
                charges.swap_remove(idx);
            }
        }
    }

    pub fn get_potential_energy_change(&self, pos: &BlockPos, charge: f64) -> f64 {
        if charge == 0.0 {
            return 0.0;
        }
        let mut sum: f64 = 0.0;
        let charges = self
            .0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for i in charges.iter() {
            sum += i.get_potential_change(pos);
        }
        sum * charge
    }
}

pub struct SpawnState {
    spawnable_chunk_count: i32,
    pub mob_category_counts: MobCounts,
    spawn_potential: PotentialCalculator,
    pub(in crate::world) local_mob_cap_calculator: LocalMobCapCalculator,
}

impl Clone for SpawnState {
    fn clone(&self) -> Self {
        Self {
            spawnable_chunk_count: self.spawnable_chunk_count,
            mob_category_counts: self.mob_category_counts.clone(),
            spawn_potential: self.spawn_potential.clone(),
            local_mob_cap_calculator: self.local_mob_cap_calculator.clone(),
        }
    }
}

impl fmt::Debug for SpawnState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpawnState")
            .field("spawnable_chunk_count", &self.spawnable_chunk_count)
            .field("mob_category_counts", &self.mob_category_counts)
            .field("spawn_potential", &self.spawn_potential)
            .field("local_mob_cap_calculator", &self.local_mob_cap_calculator)
            .finish()
    }
}

/// How many entities a worker counts before it takes the next ones.
const ENTITIES_COUNTED_TOGETHER: usize = 512;

/// What some of a world's entities add to its [`SpawnState`].
#[derive(Default)]
struct MobCensus {
    total: MobCounts,
    local: FxHashMap<Vector2<i32>, MobCounts>,
    charges: Vec<(BlockPos, f64)>,
}

impl MobCensus {
    fn of(entities: &[Arc<dyn EntityBase>], world: &World) -> Self {
        let mut census = Self::default();
        for entity in entities {
            let base_entity = entity.get_entity();
            let entity_type = base_entity.entity_type;
            if entity_type.category == &MobCategory::MISC {
                continue;
            }
            let mob = entity.get_mob();
            if let Some(mob) = mob
                && (mob.get_mob_entity().persistence_required.load(Relaxed)
                    || mob.requires_custom_persistence())
            {
                continue;
            }
            let entity_pos = base_entity.block_pos.load();
            if let Some(cost) = world
                .environment_attributes()
                .get_natural_mob_spawn_cost(entity_type, &entity_pos)
            {
                census.charges.push((entity_pos, cost.charge));
            }
            if mob.is_some() || entity_type.mob {
                census
                    .local
                    .entry(base_entity.chunk_pos.load())
                    .or_default()
                    .add(entity_type.category);
            }
            census.total.add(entity_type.category);
        }
        census
    }
}

impl SpawnState {
    #[must_use]
    pub fn empty() -> Self {
        Self {
            spawnable_chunk_count: 0,
            mob_category_counts: MobCounts::default(),
            spawn_potential: PotentialCalculator::default(),
            local_mob_cap_calculator: LocalMobCapCalculator::default(),
        }
    }

    pub const fn set_spawnable_chunk_count(&mut self, count: i32) {
        self.spawnable_chunk_count = count;
    }

    pub fn add_entity(&self, world: &World, entity: &dyn EntityBase) {
        if let Some(mob) = entity.get_mob()
            && (mob.get_mob_entity().persistence_required.load(Relaxed)
                || mob.requires_custom_persistence())
        {
            return;
        }
        let base_entity = entity.get_entity();
        let entity_type = base_entity.entity_type;
        if entity_type.category == &MobCategory::MISC {
            return;
        }
        let entity_pos = base_entity.block_pos.load();
        if let Some(cost) = world
            .environment_attributes()
            .get_natural_mob_spawn_cost(entity_type, &entity_pos)
        {
            self.spawn_potential.add_charge(&entity_pos, cost.charge);
        }
        if entity.get_mob().is_some() || entity_type.mob {
            self.local_mob_cap_calculator
                .add_mob(base_entity.chunk_pos.load(), entity_type.category);
        }
        self.mob_category_counts.add(entity_type.category);
    }

    pub fn remove_entity(&self, world: &World, entity: &dyn EntityBase) {
        if let Some(mob) = entity.get_mob()
            && (mob.get_mob_entity().persistence_required.load(Relaxed)
                || mob.requires_custom_persistence())
        {
            return;
        }
        let base_entity = entity.get_entity();
        let entity_type = base_entity.entity_type;
        if entity_type.category == &MobCategory::MISC {
            return;
        }
        let entity_pos = base_entity.block_pos.load();
        if let Some(cost) = world
            .environment_attributes()
            .get_natural_mob_spawn_cost(entity_type, &entity_pos)
        {
            self.spawn_potential.remove_charge(&entity_pos, cost.charge);
        }
        if entity.get_mob().is_some() || entity_type.mob {
            self.local_mob_cap_calculator
                .remove_mob(base_entity.chunk_pos.load(), entity_type.category);
        }
        self.mob_category_counts.remove(entity_type.category);
    }

    pub fn new(chunk_count: i32, entities: &EntityList, world: &World) -> Self {
        let state = Self {
            spawnable_chunk_count: chunk_count,
            local_mob_cap_calculator: LocalMobCapCalculator::for_world(world),
            ..Self::empty()
        };
        let tag = scope::Tag::current();
        let parts: Vec<_> = entities
            .load()
            .par_chunks(ENTITIES_COUNTED_TOGETHER)
            .map(|entities| {
                let _scope = tag.enter();
                MobCensus::of(entities, world)
            })
            .collect();
        for part in parts {
            for (pos, charge) in part.charges {
                state.spawn_potential.add_charge(&pos, charge);
            }
            for (chunk_pos, counts) in part.local {
                state.local_mob_cap_calculator.add_mobs(chunk_pos, &counts);
            }
            state.mob_category_counts.add_all(&part.total);
        }
        state
    }

    #[inline]
    pub fn can_spawn_for_category_global(&self, category: &'static MobCategory) -> bool {
        self.mob_category_counts.0[category.id].load(Relaxed)
            < category.max * self.spawnable_chunk_count / MAGIC_NUMBER
    }

    pub fn can_spawn(
        &self,
        entity_type: &'static EntityType,
        pos: &BlockPos,
        world: &Arc<World>,
    ) -> bool {
        world
            .environment_attributes()
            .get_natural_mob_spawn_cost(entity_type, pos)
            .is_none_or(|cost| {
                self.spawn_potential
                    .get_potential_energy_change(pos, cost.charge)
                    <= cost.energy_budget
            })
    }
}

#[must_use]
pub fn get_filtered_spawning_categories(
    state: &SpawnState,
    spawn_friendlies: bool,
    spawn_enemies: bool,
    spawn_passives: bool,
) -> Vec<&'static MobCategory> {
    let mut ret = Vec::with_capacity(MobCategory::SPAWNING_CATEGORIES.len());
    for category in MobCategory::SPAWNING_CATEGORIES {
        let is_type_allowed = if category.is_friendly {
            spawn_friendlies
        } else {
            spawn_enemies
        };

        if !is_type_allowed {
            continue;
        }

        if category.is_persistent && !spawn_passives {
            continue;
        }

        if state.can_spawn_for_category_global(category) {
            ret.push(category);
        }
    }
    ret
}

/// Vanilla `NaturalSpawner`: what all chunks share that spawn mobs in the same tick.
pub struct NaturalSpawner<'a> {
    world: &'a Arc<World>,
    state: &'a SpawnState,
    categories: &'a [&'static MobCategory],
    active_chunks: &'a FxHashSet<Vector2<i32>>,
    border: Worldborder,
    /// Where players arrive in this world. Mobs keep away from there.
    spawn_point: Option<Vector3<f64>>,
    reaches: Arc<SpawnReaches>,
    is_thundering: bool,
}

impl<'a> NaturalSpawner<'a> {
    pub fn new(
        world: &'a Arc<World>,
        state: &'a SpawnState,
        categories: &'a [&'static MobCategory],
        active_chunks: &'a FxHashSet<Vector2<i32>>,
    ) -> Self {
        let level_info = world.level_info.load();
        let spawn_point =
            (level_info.spawn_dimension == world.dimension.minecraft_name).then(|| {
                let (x, y, z) = (level_info.spawn_x, level_info.spawn_y, level_info.spawn_z);
                Vector3::new(f64::from(x), f64::from(y) + 0.5, f64::from(z))
            });
        let border = *world
            .worldborder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self {
            world,
            state,
            categories,
            active_chunks,
            border,
            spawn_point,
            reaches: SpawnReaches::current(),
            is_thundering: world.is_thundering(),
        }
    }

    pub fn spawn_for_chunk(&self, chunk_pos: Vector2<i32>, chunk: &ChunkData) {
        if !self.border.contains_chunk(chunk_pos.x, chunk_pos.y) {
            return;
        }
        for category in self.categories {
            if self.can_spawn_in(category, chunk_pos)
                && let Some(mut attempt) = SpawnAttempt::start(self, category, chunk_pos, chunk)
            {
                attempt.run(self);
            }
        }
    }

    /// Starts to spawn mobs like [`Self::spawn_for_chunk`], but stops each attempt at the first
    /// place where a mob fits. Returns `None` if the chunk doesn't tick or has no player near it.
    ///
    /// It changes nothing that another chunk could notice, so all chunks can do this at once.
    /// Mobs that others add in the meantime can only take away places and never make new ones.
    /// So an attempt that ends here would have ended without a mob in any order.
    pub fn find_spawns(&self, chunk_pos: Vector2<i32>) -> Option<(Arc<ChunkData>, FoundSpawns)> {
        let spawnable = self
            .state
            .local_mob_cap_calculator
            .spawnable(self.categories, chunk_pos)?;
        if !ticks_blocks(self.active_chunks, chunk_pos) {
            return None;
        }
        let chunk = self.world.level.read_chunk_sync(&chunk_pos, Arc::clone)?;
        let mut found = FoundSpawns::default();
        if self.border.contains_chunk(chunk_pos.x, chunk_pos.y) {
            for category in self.categories {
                if spawnable.contains(category)
                    && let Some(mut attempt) =
                        SpawnAttempt::start(self, category, chunk_pos, &chunk)
                    && let Some(place) = attempt.next_place(self)
                {
                    found.0.push((attempt, place));
                }
            }
        }
        Some((chunk, found))
    }

    /// Goes on where [`Self::find_spawns`] stopped. One chunk after another has to do this.
    pub fn spawn_found(&self, found: FoundSpawns) {
        for (mut attempt, place) in found.0 {
            // Mobs of the chunks before this one can have filled the cap or the place.
            if self.can_spawn_in(attempt.category, attempt.chunk_pos)
                && (!self.has_room_for(place.entity_type, &place.pos)
                    || attempt.spawn(self, &place))
            {
                attempt.run(self);
            }
        }
    }

    /// Vanilla `SpawnState.canSpawnForCategoryLocal`.
    fn can_spawn_in(&self, category: &'static MobCategory, chunk_pos: Vector2<i32>) -> bool {
        self.state
            .local_mob_cap_calculator
            .can_spawn(category, chunk_pos)
    }

    #[must_use]
    pub fn is_right_distance_to_player_and_spawn_point(
        &self,
        pos: &BlockPos,
        chunk_pos: Vector2<i32>,
        nearest_player_distance_sq: f64,
    ) -> bool {
        /// Squared.
        const MIN_SPAWN_DISTANCE_SQ: f64 = 576.0;
        if nearest_player_distance_sq <= MIN_SPAWN_DISTANCE_SQ
            || self.spawn_point.is_some_and(|spawn_point| {
                spawn_point.squared_distance_to_vec(&pos.0.to_f64()) < MIN_SPAWN_DISTANCE_SQ
            })
        {
            return false;
        }
        let target_chunk = pos.chunk_position();
        target_chunk == chunk_pos
            || (self.active_chunks.contains(&target_chunk)
                && self.border.contains_chunk(target_chunk.x, target_chunk.y))
    }

    #[must_use]
    fn is_valid_spawn_position_for_type(
        &self,
        pos: &BlockPos,
        category: &'static MobCategory,
        (spawner, entity_type): (&'static Spawner, &'static EntityType),
        picked_here: bool,
        player_distance_sq: f64,
    ) -> bool {
        let world = self.world;
        if category == &MobCategory::MISC || entity_type.category == &MobCategory::MISC {
            return false;
        }
        let despawn_distance = f64::from(entity_type.category.despawn_distance);
        if !entity_type.can_spawn_far_from_player
            && player_distance_sq > despawn_distance * despawn_distance
        {
            return false;
        }
        // Vanilla looks up the spawners first, which takes longer and changes nothing.
        entity_type.summonable
            && is_spawn_position_ok(world, pos, entity_type)
            && (picked_here || can_spawn_mob_at(world, category, spawner, pos))
            && check_spawn_rules(
                entity_type,
                world,
                pos,
                self.is_thundering,
                EntitySpawnReason::Natural,
            )
            && world.is_space_empty(spawn_box(entity_type, pos))
            && self.has_room_for(entity_type, pos)
    }

    /// Whether other mobs leave room for one more at `pos`.
    fn has_room_for(&self, entity_type: &'static EntityType, pos: &BlockPos) -> bool {
        self.world
            .no_entity_collision(None, spawn_box(entity_type, pos))
            && self.state.can_spawn(entity_type, pos, self.world)
    }
}

fn spawn_box(entity_type: &'static EntityType, pos: &BlockPos) -> BoundingBox {
    let pos = pos.0.to_f64();
    entity_type.get_spawn_bounding_box(pos.x + 0.5, pos.y, pos.z + 0.5)
}

pub fn get_random_pos_within(
    min_y: i32,
    chunk_pos: &Vector2<i32>,
    chunk: &ChunkData,
    random: &RandomSource,
) -> BlockPos {
    let x = (chunk_pos.x << 4) + random.next_bounded_i32(16);
    let z = (chunk_pos.y << 4) + random.next_bounded_i32(16);
    let temp_y = chunk
        .heightmap
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(ChunkHeightmapType::WorldSurface, x, z, chunk.section.min_y)
        + 1;
    let y = random.next_inbetween_i32(min_y, temp_y.max(min_y));
    BlockPos::new(x, y, z)
}

/// Vanilla `WorldGenRegion`, as far as creating entities needs it.
pub(crate) struct SpawnRegion<'a> {
    pub(crate) world: &'a Arc<World>,
    pub(crate) cache: &'a dyn GenerationCache,
}

impl BlockAccessor for SpawnRegion<'_> {
    fn get_block(&self, position: &BlockPos) -> &'static Block {
        BlockAccessor::get_block(self.cache, position)
    }

    fn get_block_state(&self, position: &BlockPos) -> &'static BlockState {
        BlockAccessor::get_block_state(self.cache, position)
    }

    fn get_block_state_id(&self, position: &BlockPos) -> puffkin_data::BlockStateId {
        BlockAccessor::get_block_state_id(self.cache, position)
    }

    fn get_block_and_state(&self, position: &BlockPos) -> (&'static Block, &'static BlockState) {
        BlockAccessor::get_block_and_state(self.cache, position)
    }
}

impl SpawnRuleLevel for SpawnRegion<'_> {
    fn world(&self) -> &Arc<World> {
        self.world
    }

    fn random(&self) -> &RandomSource {
        self.cache.level_random()
    }

    fn get_sky_light_level(&self, pos: &BlockPos) -> u8 {
        self.cache.get_sky_light_level(pos)
    }

    fn get_block_light_level(&self, pos: &BlockPos) -> u8 {
        self.cache.get_block_light_level(pos)
    }

    fn get_sky_darken(&self) -> u8 {
        0
    }

    fn get_biome(&self, pos: &BlockPos) -> &'static Biome {
        self.cache
            .get_biome_for_terrain_gen(pos.0.x, pos.0.y, pos.0.z)
    }

    fn get_entities_of_type(
        &self,
        _area: &BoundingBox,
        _entity_type: &'static EntityType,
    ) -> Vec<Arc<dyn EntityBase>> {
        Vec::new()
    }

    fn has_structure_piece_at(&self, pos: BlockPos, structures: &Tag) -> bool {
        // The lookup would wait forever for the pieces that are being placed. A mob that they add
        // stands in one of them.
        let placing = self.cache.get_center_chunk().placing_structure;
        structures
            .values()
            .iter()
            .any(|name| placing.is_some() && StructureKeys::from_name(name) == placing)
            || World::has_structure_piece_at(self.world, pos, structures)
    }
}

/// Vanilla `NaturalSpawner.spawnMobsForChunkGeneration`: the animals that a new chunk starts with,
/// the way they are saved.
pub fn spawn_mobs_for_chunk_generation(
    world: &Arc<World>,
    cache: &dyn GenerationCache,
    biome: &'static Biome,
    chunk_x: i32,
    chunk_z: i32,
) -> Vec<NbtCompound> {
    let mut animals = Vec::new();
    let creatures = EnvironmentAttributes::get_natural_mob_spawners(&MobCategory::CREATURE, biome);

    if !creatures.iter().any(|s| s.weight > 0) || !world.level_info.load().game_rules.spawn_mobs {
        return animals;
    }

    let xo = chunk_x << 4;
    let zo = chunk_z << 4;
    let region = SpawnRegion { world, cache };
    let random =
        RandomSource::from_seed(LegacyRand::get_population_seed(world.level.seed.0, xo, zo));

    while random.next_f32() < biome.creature_spawn_probability {
        let Some(spawner_data) = choose_spawner(creatures, &random) else {
            continue;
        };

        let count = sample_count(spawner_data, &random);
        let name = spawner_data
            .r#type
            .strip_prefix("minecraft:")
            .unwrap_or(spawner_data.r#type);
        let Some(entity_type) = EntityType::from_name(name) else {
            continue;
        };

        let mut x = xo + random.next_bounded_i32(16);
        let mut z = zo + random.next_bounded_i32(16);
        let start_x = x;
        let start_z = z;

        let mut group_data = None;
        for _ in 0..count {
            let mut success = false;

            for _ in 0..4 {
                if success {
                    break;
                }

                let pos = get_top_non_colliding_pos(world, cache, entity_type, x, z);

                if entity_type.summonable
                    && is_spawn_position_ok_cache(world, cache, &pos, entity_type)
                {
                    let width = f64::from(entity_type.dimension[0]);
                    let fx =
                        (f64::from(x)).clamp(f64::from(xo) + width, f64::from(xo) + 16.0 - width);
                    let fz =
                        (f64::from(z)).clamp(f64::from(zo) + width, f64::from(zo) + 16.0 - width);
                    let spawn_pos_f64 = Vector3::new(fx, f64::from(pos.0.y), fz);
                    let check_pos = BlockPos::new(fx.floor() as i32, pos.0.y, fz.floor() as i32);

                    let spawn_bb = entity_type.get_spawn_bounding_box(fx, f64::from(pos.0.y), fz);
                    let reason = EntitySpawnReason::ChunkGeneration;
                    // WorldGenRegion has no live entities in its collision query.
                    if !region.is_space_empty(spawn_bb)
                        || !check_spawn_rules(entity_type, &region, &check_pos, false, reason)
                    {
                        continue;
                    }

                    let entity = from_type(entity_type, spawn_pos_f64, world, Uuid::new_v4());
                    entity
                        .get_entity()
                        .set_rotation(random.next_f32() * 360.0, 0.0);
                    if entity.get_mob().is_some_and(|mob| {
                        mob.check_spawn_rules(&region) && mob.check_spawn_obstruction(&region)
                    }) {
                        group_data = finalize_spawn(&entity, &region, reason, group_data);
                        animals.push(save_with_riders(&entity));
                        success = true;
                    }
                }

                x += random.next_bounded_i32(5) - random.next_bounded_i32(5);
                z += random.next_bounded_i32(5) - random.next_bounded_i32(5);
                while x < xo || x >= xo + 16 || z < zo || z >= zo + 16 {
                    x = start_x + random.next_bounded_i32(5) - random.next_bounded_i32(5);
                    z = start_z + random.next_bounded_i32(5) - random.next_bounded_i32(5);
                }
            }
        }
    }
    animals
}

pub fn get_top_non_colliding_pos(
    world: &World,
    cache: &dyn GenerationCache,
    entity_type: &'static EntityType,
    x: i32,
    z: i32,
) -> BlockPos {
    let mut y = cache.get_top_y(&entity_type.spawn_restriction.heightmap, x, z);
    let mut pos_vec = Vector3::new(x, y, z);
    let min_y = world.min_y;

    if world.dimension.has_ceiling {
        loop {
            y -= 1;
            pos_vec.y = y;
            if GenerationCache::get_block_state(cache, &pos_vec)
                .to_state()
                .is_air()
                || y <= min_y
            {
                break;
            }
        }

        loop {
            y -= 1;
            pos_vec.y = y;
            if !GenerationCache::get_block_state(cache, &pos_vec)
                .to_state()
                .is_air()
                || y <= min_y
            {
                break;
            }
        }
    }

    let pos = BlockPos::new(x, y, z);

    adjust_spawn_position_cache(world, cache, pos, entity_type)
}

pub fn adjust_spawn_position_cache(
    world: &World,
    cache: &dyn GenerationCache,
    pos: BlockPos,
    entity_type: &'static EntityType,
) -> BlockPos {
    if matches!(
        entity_type.spawn_restriction.location,
        SpawnLocation::OnGround
    ) {
        let below = pos.down();
        let state = GenerationCache::get_block_state(cache, &below.0).to_state();

        if world.block_registry.is_pathfindable(
            Block::from_state_id(state.id),
            state,
            PathComputationType::Land,
        ) {
            return below;
        }
    }
    pos
}

pub fn adjust_spawn_position(
    world: &World,
    pos: BlockPos,
    entity_type: &'static EntityType,
) -> BlockPos {
    if matches!(
        entity_type.spawn_restriction.location,
        SpawnLocation::OnGround
    ) {
        let below = pos.down();
        let (block, state) = world.get_block_and_state(&below);
        if world
            .block_registry
            .is_pathfindable(block, state, PathComputationType::Land)
        {
            return below;
        }
    }
    pos
}

/// Attempts that found a place for a mob.
#[derive(Default)]
pub struct FoundSpawns(Vec<(SpawnAttempt, SpawnPlace)>);

impl FoundSpawns {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Vanilla `NaturalSpawner.spawnCategoryForPosition`: up to three groups around one position.
struct SpawnAttempt {
    category: &'static MobCategory,
    chunk_pos: Vector2<i32>,
    start: BlockPos,
    groups_left: u8,
    group: SpawnGroup,
    cluster_size: i32,
}

#[derive(Default)]
struct SpawnGroup {
    x: i32,
    z: i32,
    spawner: Option<(&'static Spawner, &'static EntityType)>,
    steps: i32,
    max_steps: i32,
    size: i32,
    data: Option<SpawnGroupData>,
}

/// Where a mob of the current group fits.
struct SpawnPlace {
    pos: BlockPos,
    entity_type: &'static EntityType,
    /// Infinity if it is further than [`MAX_SPAWN_DISTANCE`].
    player_distance_sq: f64,
}

impl SpawnAttempt {
    const GROUPS: u8 = 3;

    /// Returns `None` if no mob can spawn around the position it picks.
    fn start(
        spawner: &NaturalSpawner,
        category: &'static MobCategory,
        chunk_pos: Vector2<i32>,
        chunk: &ChunkData,
    ) -> Option<Self> {
        let world = spawner.world;
        let start = get_random_pos_within(world.min_y, &chunk_pos, chunk, world.random());
        if start.0.y <= world.min_y {
            return None;
        }
        // In a fixed order the attempt has to go on, because it draws numbers.
        if !world.random.is_in_order()
            && !spawner
                .state
                .local_mob_cap_calculator
                .is_player_in_reach(&mob_position(&start), spawner.reaches.get(category))
        {
            return None;
        }
        let (_, relative) = start.chunk_and_chunk_relative_position();
        let state = chunk
            .section
            .get_block_absolute_y(relative.x as usize, relative.y, relative.z as usize)
            .map_or(Block::AIR.default_state, BlockState::from_id);
        (!state.is_solid_block()).then(|| Self {
            category,
            chunk_pos,
            start,
            groups_left: Self::GROUPS,
            group: SpawnGroup::default(),
            cluster_size: 0,
        })
    }

    fn run(&mut self, spawner: &NaturalSpawner) {
        while let Some(place) = self.next_place(spawner) {
            if !self.spawn(spawner, &place) {
                return;
            }
        }
    }

    /// Goes on to the next place where a mob fits. Only changes the random numbers.
    fn next_place(&mut self, spawner: &NaturalSpawner) -> Option<SpawnPlace> {
        let world = spawner.world;
        let random = world.random();
        let group = &mut self.group;
        loop {
            if group.steps >= group.max_steps {
                self.groups_left = self.groups_left.checked_sub(1)?;
                *group = SpawnGroup {
                    x: self.start.0.x,
                    z: self.start.0.z,
                    max_steps: (random.next_f32() * 4.0).ceil() as i32,
                    ..SpawnGroup::default()
                };
                continue;
            }
            group.steps += 1;
            group.x += random.next_bounded_i32(6) - random.next_bounded_i32(6);
            group.z += random.next_bounded_i32(6) - random.next_bounded_i32(6);
            let pos = BlockPos::new(group.x, self.start.0.y, group.z);
            let player_distance_sq = spawner
                .state
                .local_mob_cap_calculator
                .near_player_distance_sq(&mob_position(&pos));
            if !spawner.is_right_distance_to_player_and_spawn_point(
                &pos,
                self.chunk_pos,
                player_distance_sq,
            ) {
                continue;
            }
            let picked_here = group.spawner.is_none();
            if picked_here {
                group.spawner = get_random_spawn_mob_at(world, self.category, &pos, random)
                    .and_then(|spawner| Some((spawner, spawned_type(spawner)?)));
            }
            let Some((mob, entity_type)) = group.spawner else {
                group.max_steps = 0;
                continue;
            };
            if picked_here {
                group.max_steps = sample_count(mob, random);
            }
            if spawner.is_valid_spawn_position_for_type(
                &pos,
                self.category,
                (mob, entity_type),
                picked_here,
                player_distance_sq,
            ) {
                return Some(SpawnPlace {
                    pos,
                    entity_type,
                    player_distance_sq,
                });
            }
        }
    }

    /// Adds a mob, unless it doesn't like the place. Returns whether there can be more.
    fn spawn(&mut self, spawner: &NaturalSpawner, place: &SpawnPlace) -> bool {
        let world = spawner.world;
        let entity_type = place.entity_type;
        let pos = mob_position(&place.pos);
        let entity = from_type(entity_type, pos, world, Uuid::new_v4());
        entity
            .get_entity()
            .set_rotation(world.random().next_f32() * 360.0, 0.0);

        let is_valid_for_mob = entity.get_mob().is_none_or(|mob| {
            let despawn_distance = f64::from(entity_type.category.despawn_distance);
            let is_far = place.player_distance_sq > despawn_distance * despawn_distance;
            let players = &spawner.state.local_mob_cap_calculator;
            !(is_far && mob.remove_when_far_away(players.nearest_player_distance_sq(&pos)))
                && mob.check_spawn_rules(world)
                && mob.check_spawn_obstruction(world)
        });
        if !is_valid_for_mob {
            return true;
        }

        let group = &mut self.group;
        let data = group.data.take();
        group.data = finalize_spawn(&entity, world, EntitySpawnReason::Natural, data);
        self.cluster_size += 1;
        group.size += 1;
        if entity
            .get_mob()
            .is_some_and(|mob| mob.is_max_group_size_reached(group.size))
        {
            group.max_steps = 0;
        }
        entity.init_data_tracker();
        world.spawn_entity_non_save(entity);
        self.cluster_size < entity_type.limit_per_chunk
    }
}

/// The middle of the block's floor.
fn mob_position(pos: &BlockPos) -> Vector3<f64> {
    pos.0.to_f64().add_raw(0.5, 0.0, 0.5)
}

pub(super) fn spawned_type(spawner: &Spawner) -> Option<&'static EntityType> {
    EntityType::from_name(spawned_name(spawner))
}

fn spawned_name(spawner: &Spawner) -> &'static str {
    let name = spawner.r#type;
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn structure_spawn_override_at(
    bounds: &[puffkin_world::chunk::ChunkStructureBounds],
    category: &'static MobCategory,
    pos: &BlockPos,
    below_is_nether_bricks: bool,
) -> Option<&'static [Spawner]> {
    use puffkin_data::structures::{BoundingBoxType, Structure, StructureKeys};

    if category == &MobCategory::MONSTER
        && below_is_nether_bricks
        && bounds
            .iter()
            .any(|b| b.structure == StructureKeys::Fortress && b.bounding_box.contains_pos(&pos.0))
    {
        return Structure::FORTRESS
            .spawn_overrides
            .iter()
            .find(|o| o.category == &MobCategory::MONSTER)
            .map(|o| o.spawns);
    }

    for entry in bounds {
        let Some(override_entry) = Structure::get(&entry.structure)
            .spawn_overrides
            .iter()
            .find(|o| o.category == category)
        else {
            continue;
        };
        let in_bounds = match override_entry.bounding_box {
            BoundingBoxType::Full => entry.bounding_box.contains_pos(&pos.0),
            BoundingBoxType::Piece => entry.pieces.iter().any(|p| p.contains_pos(&pos.0)),
        };
        if in_bounds {
            return Some(override_entry.spawns);
        }
    }
    None
}

fn mobs_at(
    world: &World,
    category: &'static MobCategory,
    pos: &BlockPos,
    biome: impl FnOnce() -> &'static Biome,
) -> &'static [Spawner] {
    if let Some(Some(spawns)) = world.level.with_structure_spawn_bounds(pos, |bounds| {
        if bounds.is_empty() {
            return None;
        }
        let below_is_nether_bricks = category.id == MobCategory::MONSTER.id
            && bounds
                .iter()
                .any(|b| b.structure == puffkin_data::structures::StructureKeys::Fortress)
            && world
                .get_block(&pos.down())
                .works_like(&Block::NETHER_BRICKS);
        structure_spawn_override_at(bounds, category, pos, below_is_nether_bricks)
    }) {
        return spawns;
    }

    EnvironmentAttributes::get_natural_mob_spawners(category, biome())
}

#[must_use]
pub fn can_spawn_mob_at(
    world: &World,
    category: &'static MobCategory,
    spawner: &Spawner,
    pos: &BlockPos,
) -> bool {
    let spawners = mobs_at(world, category, pos, || world.get_biome(pos));
    spawners.iter().any(|s| {
        spawned_name(s) == spawned_name(spawner)
            && s.min_count == spawner.min_count
            && s.max_count == spawner.max_count
    })
}

/// Picks a weighted random spawner for `category` at `block_pos`, checking structure spawn
/// overrides before falling back to the biome spawners.
#[must_use]
pub fn get_random_spawn_mob_at(
    world: &Arc<World>,
    category: &'static MobCategory,
    block_pos: &BlockPos,
    random: &RandomSource,
) -> Option<&'static Spawner> {
    let spawners = if category == &MobCategory::WATER_AMBIENT {
        let biome = world.get_biome(block_pos);
        if biome.has_tag(&MINECRAFT_REDUCE_WATER_AMBIENT_SPAWNS) && random.next_f32() < 0.98f32 {
            return None;
        }
        mobs_at(world, category, block_pos, || biome)
    } else {
        mobs_at(world, category, block_pos, || world.get_biome(block_pos))
    };
    choose_spawner(spawners, random)
}

/// Picks a spawner in proportion to its weight, like vanilla `WeightedList::getRandom`.
/// Returns `None` for an empty list or when every weight is zero.
fn choose_spawner<'a>(spawners: &'a [Spawner], random: &RandomSource) -> Option<&'a Spawner> {
    let total: i32 = spawners.iter().map(|s| s.weight).sum();
    if total <= 0 {
        return None;
    }
    let mut selection = random.next_bounded_i32(total);
    spawners.iter().find(|s| {
        selection -= s.weight;
        selection < 0
    })
}

/// Samples the group size, where a constant one draws no number.
fn sample_count(spawner: &Spawner, random: &RandomSource) -> i32 {
    if spawner.min_count == spawner.max_count {
        return spawner.min_count;
    }
    random.next_inbetween_i32(spawner.min_count, spawner.max_count)
}

#[must_use]
pub fn is_spawn_position_ok(
    world: &Arc<World>,
    block_pos: &BlockPos,
    entity_type: &'static EntityType,
) -> bool {
    let is_empty = |pos: &BlockPos| {
        let state = world.get_block_state(pos);
        is_valid_empty_spawn_block(world, state, Fluid::of_block_state(state.id), entity_type)
    };
    let fits = match entity_type.spawn_restriction.location {
        SpawnLocation::InLava => world.get_fluid(block_pos).has_tag(&MINECRAFT_LAVA),
        SpawnLocation::InWater => {
            world.get_fluid(block_pos).has_tag(&MINECRAFT_WATER)
                && !world.get_block_state(&block_pos.up()).is_solid_block()
        }
        SpawnLocation::OnGround => {
            is_valid_spawn_floor(world.get_block_state(&block_pos.down()), entity_type)
                && is_empty(block_pos)
                && is_empty(&block_pos.up())
        }
        SpawnLocation::Unrestricted => return true,
    };
    // Few places get this far, so the border's lock stays free for the others.
    fits && world
        .worldborder
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_block(block_pos.0.x, block_pos.0.z)
}

#[must_use]
pub fn is_spawn_position_ok_cache(
    world: &Arc<World>,
    cache: &dyn GenerationCache,
    block_pos: &BlockPos,
    entity_type: &'static EntityType,
) -> bool {
    let pos_vec = block_pos.0;
    let state = GenerationCache::get_block_state(cache, &pos_vec).to_state();
    let within_bounds = world
        .worldborder
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_block(block_pos.0.x, block_pos.0.z);

    match entity_type.spawn_restriction.location {
        SpawnLocation::InLava => {
            within_bounds && Fluid::of_block_state(state.id).has_tag(&MINECRAFT_LAVA)
        }
        SpawnLocation::InWater => {
            if !within_bounds {
                return false;
            }
            let above_pos = block_pos.up().0;
            let above_state = GenerationCache::get_block_state(cache, &above_pos).to_state();

            Fluid::of_block_state(state.id).has_tag(&MINECRAFT_WATER)
                && !above_state.is_solid_block()
        }
        SpawnLocation::OnGround => {
            if !within_bounds {
                return false;
            }
            let down_pos = block_pos.down().0;
            let up_pos = block_pos.up().0;

            let down = GenerationCache::get_block_state(cache, &down_pos).to_state();
            let up = GenerationCache::get_block_state(cache, &up_pos).to_state();

            let is_valid_spawn_below = is_valid_spawn_floor(down, entity_type);

            is_valid_spawn_below
                && is_valid_empty_spawn_block(
                    world,
                    state,
                    Fluid::of_block_state(state.id),
                    entity_type,
                )
                && is_valid_empty_spawn_block(world, up, Fluid::of_block_state(up.id), entity_type)
        }
        SpawnLocation::Unrestricted => true,
    }
}

#[must_use]
pub fn is_valid_empty_spawn_block(
    level: &dyn SpawnRuleLevel,
    state: &'static BlockState,
    fluid: &'static Fluid,
    entity_type: &'static EntityType,
) -> bool {
    if state.is_full_cube() {
        return false;
    }
    let block = Block::from_state_id(state.id);
    if level.world().block_registry.is_signal_source(block, state) {
        return false;
    }
    if fluid.id != Fluid::EMPTY.id {
        return false;
    }
    if block.has_tag(&MINECRAFT_PREVENT_MOB_SPAWNING_INSIDE) {
        return false;
    }
    !is_block_dangerous(entity_type, state)
}

/// Vanilla `ChunkMap.anyPlayerCloseEnoughForSpawning`.
#[must_use]
pub fn any_player_close_enough_for_spawning(world: &World, pos: &BlockPos) -> bool {
    let chunk_pos = pos.chunk_position();
    world.players.load().iter().any(|player| {
        !player.is_spectator() && {
            let pos = player.position();
            LocalMobCapCalculator::calc_distance(chunk_pos, pos.x, pos.z) < MAX_SPAWN_DISTANCE_SQ
        }
    })
}

#[must_use]
pub fn is_valid_spawn_floor(state: &'static BlockState, entity_type: &'static EntityType) -> bool {
    match Block::from_state_id(state.id).spawn_floor_predicate() {
        SpawnFloorPredicate::Default => {
            state.is_side_solid(BlockDirection::Up) && state.luminance < 14
        }
        SpawnFloorPredicate::Never => false,
        SpawnFloorPredicate::Always => true,
        SpawnFloorPredicate::OcelotOrParrot => {
            entity_type == &EntityType::OCELOT || entity_type == &EntityType::PARROT
        }
        SpawnFloorPredicate::PolarBear => entity_type == &EntityType::POLAR_BEAR,
        SpawnFloorPredicate::FireImmune => entity_type.fire_immune,
    }
}

#[must_use]
pub fn is_block_dangerous(entity_type: &'static EntityType, state: &BlockState) -> bool {
    let block = Block::from_state_id(state.id);
    if block.has_tag(entity_type.immune_to) {
        return false;
    }
    if !entity_type.fire_immune && is_burning_block(block, state) {
        return true;
    }
    block.works_like(&Block::WITHER_ROSE)
        || block.works_like(&Block::SWEET_BERRY_BUSH)
        || block.works_like(&Block::CACTUS)
        || block.works_like(&Block::POWDER_SNOW)
}

fn is_burning_block(block: &Block, state: &BlockState) -> bool {
    block.has_tag(&MINECRAFT_FIRE)
        || block.id == Block::LAVA.id
        || block.works_like(&Block::MAGMA_BLOCK)
        || block.works_like(&Block::LAVA_CAULDRON)
        || (block.has_tag(&MINECRAFT_CAMPFIRES)
            && CampfireLikeProperties::from_state_id(state.id).lit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn spawn_state_counts_entities_outside_active_chunks()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::entity::r#type::from_type;
        use crate::test_support::world;

        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        // Nothing has been marked active, so the entity's chunk is outside the
        // simulation-distance set. Vanilla still counts it through `getFullChunk`.
        assert!(
            world
                .active_chunks
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
        );
        let entity: Arc<dyn EntityBase> = from_type(
            &EntityType::ZOMBIE,
            Vector3::new(8.0, 64.0, 8.0),
            &world,
            Uuid::new_v4(),
        );
        let entities = EntityList::default();
        entities.store(Arc::new(vec![entity]));

        let state = SpawnState::new(289, &entities, &world);

        assert_eq!(
            state.mob_category_counts.0[MobCategory::MONSTER.id].load(Relaxed),
            1
        );
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn pack_crossing_into_a_neighbor_requires_the_whole_chunk_inside_the_border()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let pos = BlockPos::new(96, 64, 0);
        let state = SpawnState::empty();
        let active_chunks = std::iter::once(pos.chunk_position()).collect();
        let allowed = || {
            NaturalSpawner::new(&world, &state, &[], &active_chunks)
                .is_right_distance_to_player_and_spawn_point(&pos, Vector2::new(5, 0), 625.0)
        };

        world.worldborder.lock().map_err(|_| "border")?.size = 200.0;
        assert!(!allowed());
        world.worldborder.lock().map_err(|_| "border")?.size = 224.0;
        assert!(allowed());
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn spawn_distance_uses_the_configured_respawn_dimension()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support::world_in_dimension;
        use puffkin_data::dimension::Dimension;

        let folder = tempfile::tempdir()?;
        let world = world_in_dimension(&folder, Dimension::THE_NETHER.clone());
        let mut info = (**world.level_info.load()).clone();
        let pos = BlockPos::new(info.spawn_x, info.spawn_y, info.spawn_z);
        let state = SpawnState::empty();
        let active_chunks = FxHashSet::default();
        let allowed = || {
            NaturalSpawner::new(&world, &state, &[], &active_chunks)
                .is_right_distance_to_player_and_spawn_point(&pos, pos.chunk_position(), 625.0)
        };
        assert!(allowed());
        info.spawn_dimension = world.dimension.minecraft_name.to_owned();
        world.level_info.store(Arc::new(info));
        assert!(!allowed());
        world.level.shutdown().await;
        Ok(())
    }

    #[test]
    fn players_are_found_like_in_a_scan_of_all() {
        const WIDTH: f64 = 1000.0;
        let random = RandomSource::from_seed(0);
        let coordinate = |width: f64| (random.next_f64() - 0.5) * width;
        let place = || Vector3::new(coordinate(WIDTH), coordinate(300.0), coordinate(WIDTH));
        let chunk_of = |pos: &Vector3<f64>| pos.to_block_pos().chunk_position();
        for count in [0, 1, 2, 7, 60] {
            let positions: Vec<_> = (0..count).map(|_| place()).collect();
            let chunks: Vec<_> = positions.iter().map(chunk_of).collect();
            let players = LocalMobCapCalculator::new(positions.clone(), chunks);
            for _ in 0..1000 {
                let pos = place();
                let nearest = positions
                    .iter()
                    .map(|player| player.squared_distance_to_vec(&pos))
                    .fold(f64::INFINITY, f64::min);
                assert_eq!(players.nearest_player_distance_sq(&pos), nearest);
                let is_near = nearest <= MAX_SPAWN_DISTANCE_SQ;
                let near = if is_near { nearest } else { f64::INFINITY };
                assert_eq!(players.near_player_distance_sq(&pos), near);

                let chunk_pos = chunk_of(&pos);
                let is_near = |player: &&Vector3<f64>| {
                    LocalMobCapCalculator::calc_distance(chunk_pos, player.x, player.z)
                        < MAX_SPAWN_DISTANCE_SQ
                };
                assert_eq!(
                    players.players_near(chunk_pos).count(),
                    positions.iter().filter(is_near).count()
                );
            }

            for _ in 0..200 {
                let pos = place();
                let reach = |player_distance| SpawnReach {
                    player_distance,
                    drift: 7.0,
                };
                let drifts = || (-7..=7).map(f64::from);
                let nearest = drifts()
                    .flat_map(|x| drifts().map(move |z| pos.add_raw(x, 0.0, z)))
                    .map(|pos| players.nearest_player_distance_sq(&pos).sqrt())
                    .fold(f64::INFINITY, f64::min);
                assert!(count == 0 || players.is_player_in_reach(&pos, reach(nearest + 0.001)));
                // It also counts the places between these, which can be a bit closer.
                assert!(
                    !players.is_player_in_reach(&pos, reach((nearest.min(1e6) - 1.0).max(0.0)))
                );
            }

            let mut around = players.chunks_around_players_in_order();
            around.sort_unstable_by_key(|pos| (pos.x, pos.y));
            assert_eq!(players.chunks_around_players(), around);
        }
    }

    #[test]
    fn potential_change_is_finite_beyond_i32_range() {
        let origin = BlockPos::new(0, 64, 0);
        for (far, distance) in [
            (BlockPos::new(46_342, 64, 0), 46_342.0),
            (
                BlockPos::new(40_000, 64, 40_000),
                40_000f64.hypot(40_000f64),
            ),
        ] {
            let change = PointCharge(far, 1.0).get_potential_change(&origin);

            assert_eq!(change, 1.0 / distance, "wrong potential for {far:?}");
        }
    }

    #[test]
    fn vanilla_spawn_floor_predicates_are_preserved() {
        for (block, entity_type, expected) in [
            (&Block::BEDROCK, &EntityType::CREEPER, false),
            (&Block::STONE, &EntityType::CREEPER, true),
            (&Block::GLASS, &EntityType::CREEPER, false),
            (&Block::OAK_LEAVES, &EntityType::OCELOT, true),
            (&Block::OAK_LEAVES, &EntityType::CREEPER, false),
            (&Block::ICE, &EntityType::POLAR_BEAR, true),
            (&Block::ICE, &EntityType::CREEPER, false),
            (&Block::MAGMA_BLOCK, &EntityType::BLAZE, true),
            (&Block::MAGMA_BLOCK, &EntityType::CREEPER, false),
            (&Block::JACK_O_LANTERN, &EntityType::CREEPER, true),
        ] {
            assert_eq!(
                is_valid_spawn_floor(block.default_state, entity_type),
                expected,
                "{}",
                block.name
            );
        }
    }

    #[test]
    fn spawners_are_picked_by_weight() {
        let spawner = |r#type, weight| Spawner {
            r#type,
            min_count: 1,
            max_count: 1,
            weight,
        };
        let random = RandomSource::from_seed(0);

        let spawners = [
            spawner("minecraft:common", 99),
            spawner("minecraft:rare", 1),
        ];
        let rare = (0..10_000)
            .filter(|_| {
                choose_spawner(&spawners, &random).map(|s| s.r#type) == Some("minecraft:rare")
            })
            .count();
        // Expect about 100; a uniform pick would give about 5000.
        assert!(
            (50..=150).contains(&rare),
            "rare spawner picked {rare} times"
        );

        let spawners = [
            spawner("minecraft:never", 0),
            spawner("minecraft:always", 1),
        ];
        for _ in 0..1_000 {
            assert_eq!(
                choose_spawner(&spawners, &random).map(|s| s.r#type),
                Some("minecraft:always")
            );
        }
        assert!(choose_spawner(&spawners[..1], &random).is_none());
        assert!(choose_spawner(&[], &random).is_none());
    }

    #[test]
    fn structure_spawn_overrides_match_piece_and_full_bounds() {
        use puffkin_data::structures::StructureKeys;
        use puffkin_util::math::block_box::BlockBox;
        use puffkin_world::chunk::ChunkStructureBounds;

        let fortress = [ChunkStructureBounds {
            structure: StructureKeys::Fortress,
            bounding_box: BlockBox::new(0, 40, 0, 31, 80, 31),
            pieces: Box::new([BlockBox::new(4, 50, 4, 12, 60, 12)]),
        }];

        // Inside a fortress piece: returns fortress monster overrides with 26.3 counts.
        let in_piece = structure_spawn_override_at(
            &fortress,
            &MobCategory::MONSTER,
            &BlockPos::new(8, 55, 8),
            false,
        )
        .expect("fortress piece override");
        let wither = in_piece
            .iter()
            .find(|s| s.r#type == "minecraft:wither_skeleton")
            .expect("wither skeleton");
        assert_eq!(
            (wither.weight, wither.min_count, wither.max_count),
            (8, 5, 5)
        );
        let skeleton = in_piece
            .iter()
            .find(|s| s.r#type == "minecraft:skeleton")
            .expect("skeleton");
        assert_eq!(
            (skeleton.weight, skeleton.min_count, skeleton.max_count),
            (2, 5, 5)
        );
        let blaze = in_piece
            .iter()
            .find(|s| s.r#type == "minecraft:blaze")
            .expect("blaze");
        assert_eq!((blaze.weight, blaze.min_count, blaze.max_count), (10, 2, 3));

        // Outside pieces but inside outer fortress bounds: only overrides on nether bricks.
        let outside_piece = BlockPos::new(20, 55, 20);
        assert!(
            structure_spawn_override_at(&fortress, &MobCategory::MONSTER, &outside_piece, false)
                .is_none()
        );
        assert!(
            structure_spawn_override_at(&fortress, &MobCategory::MONSTER, &outside_piece, true)
                .is_some()
        );

        // Ancient City full bounds suppresses monster spawning with an empty slice (not None).
        let ancient_city = [ChunkStructureBounds {
            structure: StructureKeys::AncientCity,
            bounding_box: BlockBox::new(0, -50, 0, 15, -20, 15),
            pieces: Box::new([]),
        }];
        let suppressed = structure_spawn_override_at(
            &ancient_city,
            &MobCategory::MONSTER,
            &BlockPos::new(5, -35, 5),
            false,
        );
        assert!(matches!(suppressed, Some(&[])));

        // Swamp hut piece overrides both monster (witch) and creature (cat).
        let swamp_hut = [ChunkStructureBounds {
            structure: StructureKeys::SwampHut,
            bounding_box: BlockBox::new(0, 60, 0, 10, 70, 10),
            pieces: Box::new([BlockBox::new(2, 62, 2, 8, 68, 8)]),
        }];
        let hut_monsters = structure_spawn_override_at(
            &swamp_hut,
            &MobCategory::MONSTER,
            &BlockPos::new(5, 64, 5),
            false,
        )
        .expect("swamp hut monster");
        assert_eq!(hut_monsters.len(), 1);
        assert_eq!(hut_monsters[0].r#type, "minecraft:witch");
        let hut_creatures = structure_spawn_override_at(
            &swamp_hut,
            &MobCategory::CREATURE,
            &BlockPos::new(5, 64, 5),
            false,
        )
        .expect("swamp hut creature");
        assert_eq!(hut_creatures.len(), 1);
        assert_eq!(hut_creatures[0].r#type, "minecraft:cat");
    }

    #[test]
    fn unlit_campfire_is_not_dangerous_for_spawning() {
        let mut unlit = CampfireLikeProperties::default(&Block::CAMPFIRE);
        unlit.lit = false;
        let unlit_state = BlockState::from_id(unlit.to_state_id(&Block::CAMPFIRE));

        let mut lit = CampfireLikeProperties::default(&Block::CAMPFIRE);
        lit.lit = true;
        let lit_state = BlockState::from_id(lit.to_state_id(&Block::CAMPFIRE));

        assert!(!is_block_dangerous(&EntityType::ZOMBIE, unlit_state));
        assert!(is_block_dangerous(&EntityType::ZOMBIE, lit_state));
        assert!(!is_block_dangerous(&EntityType::BLAZE, lit_state));
    }
}
