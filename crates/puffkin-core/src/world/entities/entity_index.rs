use std::cell::RefCell;
use std::sync::{Arc, Mutex, Weak};

use puffkin_data::entity::EntityType;
use puffkin_util::math::{boundingbox::BoundingBox, floor_to_i32};
use puffkin_util::wide_cell::WideCell;
use rustc_hash::{FxHashMap, FxHashSet};
use uuid::Uuid;

use super::entity_list::{EntityList, Registry};
use crate::entity::EntityBase;
use crate::entity::marker::MarkerEntity;
use crate::entity::mob::has_game_event_listener;
use crate::entity::player::Player;
use crossbeam::sync::ShardedLock;

type PlayerRegistry = Vec<Arc<Player>>;
type Cell = [i32; 3];

const CELL_SIZE: f64 = 4.0;
// This limits index allocation, not entity size or query coverage.
const MAX_ENTITY_CELLS: u64 = 64;
/// Players that can be compared one by one in the time of looking up one cell.
const PLAYERS_PER_CELL_LOOKUP: u64 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
struct CellRange {
    min: Cell,
    max: Cell,
}

impl CellRange {
    fn of(area: &BoundingBox) -> Option<Self> {
        let min = [area.min.x, area.min.y, area.min.z];
        let max = [area.max.x, area.max.y, area.max.z];
        if min
            .iter()
            .zip(max)
            .any(|(min, max)| !min.is_finite() || !max.is_finite() || *min > max)
        {
            return None;
        }
        Some(Self {
            min: min.map(|n| floor_to_i32(n / CELL_SIZE)),
            max: max.map(|n| floor_to_i32(n / CELL_SIZE)),
        })
    }

    fn count(self) -> u64 {
        self.min
            .into_iter()
            .zip(self.max)
            .fold(1u64, |count, (min, max)| {
                count.saturating_mul((i64::from(max) - i64::from(min) + 1) as u64)
            })
    }

    fn cells(self) -> impl Iterator<Item = Cell> {
        (self.min[0]..=self.max[0]).flat_map(move |x| {
            (self.min[1]..=self.max[1])
                .flat_map(move |y| (self.min[2]..=self.max[2]).map(move |z| [x, y, z]))
        })
    }

    fn contains(self, cell: Cell) -> bool {
        (0..3).all(|axis| self.min[axis] <= cell[axis] && cell[axis] <= self.max[axis])
    }

    fn cells_outside(self, other: Option<Self>) -> impl Iterator<Item = Cell> {
        self.cells()
            .filter(move |&cell| other.is_none_or(|other| !other.contains(cell)))
    }
}

/// Whether an entity listed in the cells of `listed` can also be found at `next`. Staying in a
/// cell it has left costs less than a new entry whenever it crosses a border.
fn still_covers(listed: Option<CellRange>, next: Option<CellRange>) -> bool {
    match (listed, next) {
        (Some(listed), Some(next)) => listed.contains(next.min) && listed.contains(next.max),
        (None, None) => true,
        _ => false,
    }
}

thread_local! {
    /// Reused by every query, so that searching does not allocate.
    static FOUND: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Passes `query` the slots that `search` finds, in registry order.
fn with_found<T>(search: impl FnOnce(&mut Vec<usize>), query: impl FnOnce(&[usize]) -> T) -> T {
    FOUND.with_borrow_mut(|slots| {
        slots.clear();
        search(slots);
        // An entity can span several cells.
        slots.sort_unstable();
        slots.dedup();
        query(slots)
    })
}

/// Collects the members of `cells` in `range` that `accept` lets through.
fn search_cells(
    cells: &FxHashMap<Cell, Vec<usize>>,
    range: CellRange,
    accept: impl Fn(&usize) -> bool,
    slots: &mut Vec<usize>,
) {
    if range.count() <= cells.len() as u64 {
        for cell in range.cells() {
            if let Some(members) = cells.get(&cell) {
                slots.extend(members.iter().copied().filter(&accept));
            }
        }
    } else {
        for (&cell, members) in cells {
            if range.contains(cell) {
                slots.extend(members.iter().copied().filter(&accept));
            }
        }
    }
}

/// Non-player entities by key. Keys grow with registry order: a push appends one, a removal
/// leaves a hole, so key order is registry order and a spawn or removal updates the index in
/// place instead of rebuilding it. Any other change to the registry rebuilds it.
#[derive(Default)]
struct Index {
    /// The [`EntityList`] version this index describes; `None` until the next rebuild.
    version: Option<u64>,
    entities: Vec<Weak<dyn EntityBase>>,
    alive: Vec<bool>,
    ids: Vec<i32>,
    entity_uuids: Vec<Uuid>,
    live: usize,
    /// An id or UUID is registered twice: removals then rebuild, to keep the lookup rules.
    duplicates: bool,
    slots: FxHashMap<i32, usize>,
    uuids: FxHashMap<Uuid, usize>,
    ranges: Vec<Option<CellRange>>,
    /// Copy of each entity's bounds, so exact tests skip the entity itself.
    bounds: Vec<WideCell<BoundingBox>>,
    types: Vec<&'static EntityType>,
    /// Entities of each type by its id, in list order.
    by_type: FxHashMap<u16, Vec<usize>>,
    /// Entities that can block the way of others, in list order.
    collidable: Vec<usize>,
    /// Mobs with game event listeners, in list order.
    listeners: Vec<usize>,
    /// Mobs, in list order.
    mobs: Vec<usize>,
    // Parts by the key of their owner. They can extend beyond the parent box. Keep them out of
    // ticking and saving.
    parts: Vec<(usize, Weak<dyn EntityBase>)>,
    cells: FxHashMap<Cell, Vec<usize>>,
    oversized: Vec<usize>,
    #[cfg(test)]
    rebuilds: usize,
}

impl Index {
    fn rebuild(&mut self, registry: &Registry, version: u64) {
        self.entities.clear();
        self.alive.clear();
        self.ids.clear();
        self.entity_uuids.clear();
        self.live = 0;
        self.duplicates = false;
        self.slots.clear();
        self.uuids.clear();
        self.ranges.clear();
        self.cells.clear();
        self.oversized.clear();
        self.types.clear();
        self.by_type.clear();
        self.bounds.clear();
        self.collidable.clear();
        self.listeners.clear();
        self.mobs.clear();
        self.parts.clear();
        for registered in registry {
            self.push(registered);
        }
        self.version = Some(version);
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
    }

    /// Appends `registered` as the last entity in registry order.
    fn push(&mut self, registered: &Arc<dyn EntityBase>) {
        let key = self.entities.len();
        let entity = registered.get_entity();
        // The last id wins and the first UUID, like the rebuild always did.
        if self.slots.insert(entity.entity_id, key).is_some() {
            self.duplicates = true;
        }
        match self.uuids.entry(entity.entity_uuid) {
            std::collections::hash_map::Entry::Occupied(_) => self.duplicates = true,
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(key);
            }
        }
        self.entities.push(Arc::downgrade(registered));
        self.alive.push(true);
        self.ids.push(entity.entity_id);
        self.entity_uuids.push(entity.entity_uuid);
        self.types.push(entity.entity_type);
        self.by_type
            .entry(entity.entity_type.id)
            .or_default()
            .push(key);
        if registered.may_be_collidable() {
            self.collidable.push(key);
        }
        if let Some(mob) = registered.get_mob() {
            self.mobs.push(key);
            if has_game_event_listener(mob) {
                self.listeners.push(key);
            }
            let mut parts = Vec::new();
            mob.collect_sub_entities(&mut parts);
            self.parts.extend(parts.into_iter().map(|part| (key, part)));
        }
        let bounds = entity.bounding_box.load();
        self.bounds.push(WideCell::new(bounds));
        let range = Self::entity_range(&bounds);
        self.ranges.push(range);
        self.insert(key, range, None);
        self.live += 1;
    }

    /// Takes the entity with `key` out, leaving a hole so later keys keep their order.
    fn remove(&mut self, key: usize) {
        if !self.alive[key] {
            return;
        }
        self.alive[key] = false;
        self.live -= 1;
        // An unupgradable reference would still keep the entity's memory allocated.
        self.entities[key] = Weak::<MarkerEntity>::new();
        if self.slots.get(&self.ids[key]) == Some(&key) {
            self.slots.remove(&self.ids[key]);
        }
        if self.uuids.get(&self.entity_uuids[key]) == Some(&key) {
            self.uuids.remove(&self.entity_uuids[key]);
        }
        self.unlink(key, self.ranges[key], None);
        self.ranges[key] = None;
        let same_type = self.by_type.get_mut(&self.types[key].id);
        for list in [&mut self.collidable, &mut self.listeners, &mut self.mobs]
            .into_iter()
            .chain(same_type)
        {
            if let Ok(position) = list.binary_search(&key) {
                list.remove(position);
            }
        }
        self.parts.retain(|(owner, _)| *owner != key);
    }

    /// Holes left by removals, past which a removal compacts the keys with a rebuild.
    fn too_sparse(&self) -> bool {
        self.entities.len() - self.live > self.live.max(1024)
    }

    fn entity_range(area: &BoundingBox) -> Option<CellRange> {
        CellRange::of(area).filter(|range| range.count() <= MAX_ENTITY_CELLS)
    }

    /// Lists the entity in the cells of `range` but those of `listed`, which have it already.
    fn insert(&mut self, slot: usize, range: Option<CellRange>, listed: Option<CellRange>) {
        if let Some(range) = range {
            for cell in range.cells_outside(listed) {
                self.cells.entry(cell).or_default().push(slot);
            }
        } else {
            self.oversized.push(slot);
        }
    }

    /// Takes the entity out of the cells of `range` but those of `kept`.
    fn unlink(&mut self, slot: usize, range: Option<CellRange>, kept: Option<CellRange>) {
        if let Some(range) = range {
            for cell in range.cells_outside(kept) {
                if let std::collections::hash_map::Entry::Occupied(mut entry) =
                    self.cells.entry(cell)
                {
                    let members = entry.get_mut();
                    // Queries sort what they find, so the order in a cell means nothing.
                    if let Some(at) = members.iter().position(|member| *member == slot) {
                        members.swap_remove(at);
                    }
                    if entry.get().is_empty() {
                        entry.remove();
                    }
                }
            }
        } else {
            self.oversized.retain(|member| *member != slot);
        }
    }

    fn update(&mut self, entity_id: i32, area: &BoundingBox) {
        let Some(&slot) = self.slots.get(&entity_id) else {
            return;
        };
        self.bounds[slot].store(*area);
        let next = Self::entity_range(area);
        let previous = self.ranges[slot];
        if still_covers(previous, next) {
            return;
        }
        self.unlink(slot, previous, next);
        self.ranges[slot] = next;
        self.insert(slot, next, previous);
    }

    fn intersects(&self, slot: usize, area: &BoundingBox) -> bool {
        area.intersects(&self.bounds[slot].load())
    }

    fn entity(&self, slot: usize) -> Option<Arc<dyn EntityBase>> {
        self.entities[slot].upgrade()
    }

    /// Entities at `area` that `matches` accepts by their slot, in registry order.
    fn intersecting(
        &self,
        area: &BoundingBox,
        matches: impl Fn(usize) -> bool,
    ) -> Vec<Arc<dyn EntityBase>> {
        let accept = |slot: &usize| matches(*slot) && self.intersects(*slot, area);
        self.found(|slots| {
            if let Some(range) = CellRange::of(area) {
                slots.extend(self.oversized.iter().copied().filter(&accept));
                search_cells(&self.cells, range, accept, slots);
            } else {
                let alive = (0..self.types.len()).filter(|slot| self.alive[*slot]);
                slots.extend(alive.filter(&accept));
            }
        })
    }

    /// Entities whose slots `search` finds, in registry order.
    fn found(&self, search: impl FnOnce(&mut Vec<usize>)) -> Vec<Arc<dyn EntityBase>> {
        with_found(search, |slots| {
            let mut entities = Vec::with_capacity(slots.len());
            entities.extend(slots.iter().filter_map(|&slot| self.entity(slot)));
            entities
        })
    }
}

#[derive(Default)]
struct PlayerIndex {
    registry: Weak<PlayerRegistry>,
    slots: FxHashMap<i32, usize>,
    uuids: FxHashMap<Uuid, usize>,
    ranges: Vec<Option<CellRange>>,
    bounds: Vec<WideCell<BoundingBox>>,
    cells: FxHashMap<Cell, Vec<usize>>,
    oversized: Vec<usize>,
}

impl PlayerIndex {
    fn matches(&self, registry: &Arc<PlayerRegistry>) -> bool {
        self.registry.as_ptr() == Arc::as_ptr(registry)
    }

    fn rebuild(&mut self, registry: &Arc<PlayerRegistry>) {
        self.slots.clear();
        self.uuids.clear();
        self.ranges.clear();
        self.cells.clear();
        self.oversized.clear();
        self.bounds.clear();
        for (slot, player) in registry.iter().enumerate() {
            let entity = player.get_entity();
            self.slots.insert(entity.entity_id, slot);
            self.uuids.entry(player.gameprofile.id).or_insert(slot);
            let bounds = entity.bounding_box.load();
            self.bounds.push(WideCell::new(bounds));
            let range = Index::entity_range(&bounds);
            self.ranges.push(range);
            self.insert(slot, range);
        }
        self.registry = Arc::downgrade(registry);
    }

    fn insert(&mut self, slot: usize, range: Option<CellRange>) {
        if let Some(range) = range {
            for cell in range.cells() {
                self.cells.entry(cell).or_default().push(slot);
            }
        } else {
            self.oversized.push(slot);
        }
    }

    fn update(&mut self, entity_id: i32, area: &BoundingBox) {
        let Some(&slot) = self.slots.get(&entity_id) else {
            return;
        };
        self.bounds[slot].store(*area);
        let next = Index::entity_range(area);
        let previous = self.ranges[slot];
        if still_covers(previous, next) {
            return;
        }
        if let Some(previous) = previous {
            for cell in previous.cells() {
                if let std::collections::hash_map::Entry::Occupied(mut entry) =
                    self.cells.entry(cell)
                {
                    entry.get_mut().retain(|member| *member != slot);
                    if entry.get().is_empty() {
                        entry.remove();
                    }
                }
            }
        } else {
            self.oversized.retain(|member| *member != slot);
        }
        self.ranges[slot] = next;
        self.insert(slot, next);
    }

    fn intersects(&self, slot: usize, area: &BoundingBox) -> bool {
        area.intersects(&self.bounds[slot].load())
    }

    /// Players of `registry` at `area`, in registry order.
    fn intersecting(&self, registry: &PlayerRegistry, area: &BoundingBox) -> Vec<Arc<Player>> {
        let accept = |slot: &usize| self.intersects(*slot, area);
        let count = self.bounds.len() as u64;
        with_found(
            |slots| {
                if let Some(range) = CellRange::of(area)
                    && range.count().saturating_mul(PLAYERS_PER_CELL_LOOKUP) < count
                {
                    slots.extend(self.oversized.iter().copied().filter(&accept));
                    search_cells(&self.cells, range, accept, slots);
                } else {
                    slots.extend((0..self.bounds.len()).filter(&accept));
                }
            },
            |slots| slots.iter().map(|&slot| registry[slot].clone()).collect(),
        )
    }
}

/// Releases a reserved entity UUID when `World::add_entity_silent` finishes or unwinds.
pub struct PendingUuidGuard<'a> {
    pending_uuids: &'a Mutex<FxHashSet<Uuid>>,
    uuid: Uuid,
}

impl Drop for PendingUuidGuard<'_> {
    fn drop(&mut self) {
        self.pending_uuids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.uuid);
    }
}

/// Live broad phase for the world's non-player entity queries.
#[derive(Default)]
pub struct EntityIndex {
    // Many threads search at the same time and few entities enter another cell.
    inner: ShardedLock<Index>,
    players: ShardedLock<PlayerIndex>,
    pending_uuids: Mutex<FxHashSet<Uuid>>,
}

impl EntityIndex {
    /// Atomically reserves `uuid` if neither another pending registration nor `is_taken` owns it.
    pub fn try_claim_entity_uuid(
        &self,
        uuid: Uuid,
        is_taken: impl FnOnce() -> bool,
    ) -> Option<PendingUuidGuard<'_>> {
        let mut pending = self
            .pending_uuids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.contains(&uuid) || is_taken() {
            return None;
        }
        pending.insert(uuid);
        drop(pending);
        Some(PendingUuidGuard {
            pending_uuids: &self.pending_uuids,
            uuid,
        })
    }

    /// Runs `query` on an index that describes `list`, rebuilding it first if it does not.
    ///
    /// A spawn or removal changes the index before the version of the list, so the index can be
    /// ahead for a moment.
    fn with_index<T>(&self, list: &EntityList, query: impl FnOnce(&Index) -> T) -> T {
        let index = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if index.version >= Some(list.version()) {
            return query(&index);
        }
        drop(index);
        // Read before locking the index: a spawn holds the list's lock, then the index's.
        let (registry, version) = list.snapshot();
        let mut index = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if index.version < Some(list.version()) {
            index.rebuild(&registry, version);
        }
        query(&index)
    }

    fn with_players<T>(
        &self,
        registry: &Arc<PlayerRegistry>,
        query: impl FnOnce(&PlayerIndex) -> T,
    ) -> T {
        let index = self
            .players
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if index.matches(registry) {
            return query(&index);
        }
        drop(index);
        let mut index = self
            .players
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !index.matches(registry) {
            index.rebuild(registry);
        }
        query(&index)
    }

    pub fn query(&self, list: &EntityList, area: &BoundingBox) -> Vec<Arc<dyn EntityBase>> {
        self.query_slots(list, area, |_, _| true)
    }

    /// Like [`Self::query`], without the entity with this `id` and its parts.
    pub fn query_others(
        &self,
        list: &EntityList,
        area: &BoundingBox,
        id: i32,
    ) -> Vec<Arc<dyn EntityBase>> {
        self.query_slots(list, area, |index, slot| index.ids[slot] != id)
    }

    fn query_slots(
        &self,
        list: &EntityList,
        area: &BoundingBox,
        matches: impl Fn(&Index, usize) -> bool,
    ) -> Vec<Arc<dyn EntityBase>> {
        self.with_index(list, |index| {
            let mut entities = index.intersecting(area, |slot| matches(index, slot));
            let parts = index
                .parts
                .iter()
                .filter(|(owner, _)| matches(index, *owner))
                .filter_map(|(_, part)| part.upgrade());
            entities.extend(
                parts.filter(|part| part.get_entity().bounding_box.load().intersects(area)),
            );
            entities
        })
    }

    /// Like [`Self::query`], limited to entities that can block the way of others.
    pub fn query_collidable(
        &self,
        list: &EntityList,
        area: &BoundingBox,
    ) -> Vec<Arc<dyn EntityBase>> {
        self.with_index(list, |index| {
            if index.collidable.is_empty() {
                return Vec::new();
            }
            index.intersecting(area, |slot| index.collidable.binary_search(&slot).is_ok())
        })
    }

    pub(in crate::world) fn part_by_id(
        &self,
        list: &EntityList,
        id: i32,
    ) -> Option<Arc<dyn EntityBase>> {
        self.with_index(list, |index| {
            index
                .parts
                .iter()
                .filter_map(|(_, part)| part.upgrade())
                .find(|part| part.get_entity().entity_id == id)
        })
    }

    /// Like [`Self::query`], limited to entity types that pass `matches`. It runs under the
    /// index lock, so it must not read the world.
    pub fn query_types(
        &self,
        list: &EntityList,
        area: &BoundingBox,
        matches: impl Fn(&'static EntityType) -> bool,
    ) -> Vec<Arc<dyn EntityBase>> {
        self.with_index(list, |index| {
            let members = || {
                index.by_type.values().filter(|members| {
                    members
                        .first()
                        .is_some_and(|&slot| matches(index.types[slot]))
                })
            };
            // Mobs look for a few types in a large area.
            let cells = CellRange::of(area).map_or(u64::MAX, CellRange::count);
            let count: usize = members().map(Vec::len).sum();
            if count as u64 <= cells.min(index.cells.len() as u64) {
                index.found(|slots| {
                    for members in members() {
                        let found = members.iter().copied();
                        slots.extend(found.filter(|&slot| index.intersects(slot, area)));
                    }
                })
            } else {
                index.intersecting(area, |slot| matches(index.types[slot]))
            }
        })
    }

    pub fn query_players(
        &self,
        registry: &Arc<PlayerRegistry>,
        area: &BoundingBox,
    ) -> Vec<Arc<Player>> {
        self.with_players(registry, |index| index.intersecting(registry, area))
    }

    /// Mobs with game event listeners whose body overlaps `area`, in list order.
    pub fn listeners(
        &self,
        list: &EntityList,
        area: BoundingBox,
    ) -> impl Iterator<Item = Arc<dyn EntityBase>> + use<> {
        let entities: Vec<_> = self.with_index(list, |index| {
            index
                .listeners
                .iter()
                .copied()
                .filter(|&slot| index.intersects(slot, &area))
                .filter_map(|slot| index.entity(slot))
                .collect()
        });
        entities.into_iter()
    }

    /// Every mob, in list order, without walking the other entities.
    pub fn mobs(&self, list: &EntityList) -> Vec<Arc<dyn EntityBase>> {
        self.with_index(list, |index| {
            index
                .mobs
                .iter()
                .filter_map(|&slot| index.entity(slot))
                .collect()
        })
    }

    pub fn by_id(&self, list: &EntityList, id: i32) -> Option<Arc<dyn EntityBase>> {
        self.with_index(list, |index| {
            index.slots.get(&id).and_then(|&slot| index.entity(slot))
        })
    }

    /// The first entity with `uuid` in registry order, without a scan.
    pub fn by_uuid(&self, list: &EntityList, uuid: Uuid) -> Option<Arc<dyn EntityBase>> {
        self.with_index(list, |index| {
            index.uuids.get(&uuid).and_then(|&slot| index.entity(slot))
        })
    }

    /// The list at `version` gets `entity` appended: indexes it in place when the index
    /// describes that version, otherwise leaves the next query to rebuild it.
    pub(super) fn pushed(&self, version: u64, entity: &Arc<dyn EntityBase>) {
        let mut index = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if index.version != Some(version) {
            return;
        }
        index.push(entity);
        index.version = Some(version + 1);
    }

    /// The list at `version` loses the entities with `entity_id`: updates the index in place when
    /// it describes that version, otherwise leaves the next query to rebuild it. Duplicate
    /// registrations and too many holes also leave it to a rebuild.
    pub(super) fn removed(&self, version: u64, entity_id: i32) {
        let mut index = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if index.version != Some(version) {
            return;
        }
        if index.duplicates {
            index.version = None;
            return;
        }
        if let Some(&slot) = index.slots.get(&entity_id) {
            index.remove(slot);
        }
        index.version = if index.too_sparse() {
            None
        } else {
            Some(version + 1)
        };
    }

    #[cfg(test)]
    fn rebuilds(&self) -> usize {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .rebuilds
    }

    pub fn player_by_id(&self, registry: &Arc<PlayerRegistry>, id: i32) -> Option<Arc<Player>> {
        let slot = self.with_players(registry, |index| index.slots.get(&id).copied())?;
        Some(registry[slot].clone())
    }

    pub fn player_by_uuid(
        &self,
        registry: &Arc<PlayerRegistry>,
        uuid: Uuid,
    ) -> Option<Arc<Player>> {
        let slot = self.with_players(registry, |index| index.uuids.get(&uuid).copied())?;
        Some(registry[slot].clone())
    }

    pub fn set_bounds(&self, entity_id: i32, bounds: &WideCell<BoundingBox>, area: BoundingBox) {
        let index = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = Index::entity_range(&area);
        match index.slots.get(&entity_id) {
            None => {
                bounds.store(area);
                return;
            }
            Some(&slot) if still_covers(index.ranges[slot], next) => {
                index.bounds[slot].store(area);
                bounds.store(area);
                return;
            }
            Some(_) => {}
        }
        drop(index);
        let mut index = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        index.update(entity_id, &area);
        bounds.store(area);
    }

    pub fn set_player_bounds(
        &self,
        entity_id: i32,
        bounds: &WideCell<BoundingBox>,
        area: BoundingBox,
    ) {
        let index = self
            .players
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = Index::entity_range(&area);
        match index.slots.get(&entity_id) {
            None => {
                bounds.store(area);
                return;
            }
            Some(&slot) if still_covers(index.ranges[slot], next) => {
                index.bounds[slot].store(area);
                bounds.store(area);
                return;
            }
            Some(_) => {}
        }
        drop(index);
        let mut index = self
            .players
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        index.update(entity_id, &area);
        bounds.store(area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::mob::{Mob, MobEntity};
    use crate::entity::{Entity, interaction::InteractionEntity};
    use crate::test_support::world;
    use puffkin_data::entity::EntityType;
    use puffkin_util::math::vector3::Vector3;

    fn ids(world: &crate::world::World, area: &BoundingBox) -> Vec<i32> {
        world
            .get_entities_at_box(area)
            .iter()
            .map(|entity| entity.get_entity().entity_id)
            .collect()
    }

    struct MobWithPart(MobEntity, Arc<InteractionEntity>);

    impl Mob for MobWithPart {
        fn get_mob_entity(&self) -> &MobEntity {
            &self.0
        }

        fn collect_sub_entities(&self, parts: &mut Vec<Weak<dyn EntityBase>>) {
            parts.push(Arc::downgrade(&self.1) as Weak<dyn EntityBase>);
        }
    }

    #[tokio::test]
    async fn others_do_not_include_the_parts_of_the_entity()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let entity =
            |entity_type| Entity::new(world.clone(), Vector3::new(0.0, 64.0, 0.0), entity_type);
        let part = InteractionEntity::new(entity(&EntityType::INTERACTION));
        let owner = Arc::new(MobWithPart(
            MobEntity::new(entity(&EntityType::COW)),
            part.clone(),
        ));
        let other = InteractionEntity::new(entity(&EntityType::INTERACTION));
        world
            .entities
            .store(Arc::new(vec![owner.clone(), other.clone()]));
        let [owner, part, other] = [
            owner.get_entity().entity_id,
            part.entity.entity_id,
            other.entity.entity_id,
        ];
        let area = BoundingBox::new(Vector3::new(-1.0, 63.0, -1.0), Vector3::new(1.0, 66.0, 1.0));
        let others = |id| {
            let found = world.entity_index.query_others(&world.entities, &area, id);
            let ids = found.iter().map(|entity| entity.get_entity().entity_id);
            ids.collect::<Vec<_>>()
        };
        assert_eq!(others(owner), [other]);
        assert_eq!(others(other), [owner, part]);
        world.level.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn queries_keep_order_and_coverage_across_cells_and_oversized_bounds()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let near = InteractionEntity::new(Entity::new(
            world.clone(),
            Vector3::new(-0.1, 64.0, 0.0),
            &EntityType::INTERACTION,
        ));
        let wide = InteractionEntity::new(Entity::new(
            world.clone(),
            Vector3::new(100.0, 64.0, 0.0),
            &EntityType::INTERACTION,
        ));
        wide.set_width(220.0);
        world
            .entities
            .store(Arc::new(vec![wide.clone(), near.clone()]));
        let area = BoundingBox::new(Vector3::new(-1.0, 63.0, -1.0), Vector3::new(1.0, 66.0, 1.0));
        assert_eq!(
            ids(&world, &area),
            [wide.entity.entity_id, near.entity.entity_id]
        );
        let huge = BoundingBox::new(
            Vector3::new(-1e20, -1e20, -1e20),
            Vector3::new(1e20, 1e20, 1e20),
        );
        assert_eq!(
            ids(&world, &huge),
            [wide.entity.entity_id, near.entity.entity_id]
        );
        // Registry order can change independently of bounds, including island spawn ordering.
        world
            .entities
            .store(Arc::new(vec![near.clone(), wide.clone()]));
        assert_eq!(
            ids(&world, &area),
            [near.entity.entity_id, wide.entity.entity_id]
        );
        wide.set_width(1.0);
        assert_eq!(ids(&world, &area), [near.entity.entity_id]);
        let mut found = Vec::new();
        world.extend_entities_in_box_where(&mut found, usize::MAX, area, |_| true);
        assert_eq!(
            found
                .iter()
                .map(|entity| entity.get_entity().entity_id)
                .collect::<Vec<_>>(),
            [near.entity.entity_id]
        );
        world.level.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod incremental_tests {
    use std::sync::Arc;

    use puffkin_data::entity::EntityType;
    use puffkin_util::math::{boundingbox::BoundingBox, vector3::Vector3};

    use crate::entity::{Entity, EntityBase, interaction::InteractionEntity, mob::MobEntity};
    use crate::test_support::{ProbeMob, world};
    use crate::world::World;

    /// Small deterministic generator, so a failure replays.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }
        fn coord(&mut self) -> f64 {
            (self.next() % 6400) as f64 / 100.0 - 32.0
        }
    }

    fn ids(entities: &[Arc<dyn EntityBase>]) -> Vec<i32> {
        entities.iter().map(|e| e.get_entity().entity_id).collect()
    }

    /// The index's answers against a linear scan of the entity list.
    fn assert_matches_scan(world: &World, rng: &mut Lcg) {
        let list = world.entities.load_full();
        for _ in 0..8 {
            let (x, z) = (rng.coord(), rng.coord());
            let area = BoundingBox::new(
                Vector3::new(x - 6.0, 60.0, z - 6.0),
                Vector3::new(x + 6.0, 70.0, z + 6.0),
            );
            let expected: Vec<i32> = list
                .iter()
                .filter(|e| area.intersects(&e.get_entity().bounding_box.load()))
                .map(|e| e.get_entity().entity_id)
                .collect();
            assert_eq!(ids(&world.get_entities_at_box(&area)), expected);
        }
        let mobs: Vec<i32> = list
            .iter()
            .filter(|e| e.get_mob().is_some())
            .map(|e| e.get_entity().entity_id)
            .collect();
        assert_eq!(ids(&world.entity_index.mobs(&world.entities)), mobs);
        for entity in list.iter() {
            let base = entity.get_entity();
            let by_id = world
                .get_entity_by_id(base.entity_id)
                .map(|e| e.get_entity().entity_id);
            assert_eq!(by_id, Some(base.entity_id));
            let by_uuid = world
                .get_entity_by_uuid(base.entity_uuid)
                .map(|e| e.get_entity().entity_uuid);
            assert_eq!(by_uuid, Some(base.entity_uuid));
        }
    }

    fn spawn(world: &Arc<World>, rng: &mut Lcg) -> Arc<dyn EntityBase> {
        let pos = Vector3::new(rng.coord(), 64.0, rng.coord());
        let entity: Arc<dyn EntityBase> = if rng.next().is_multiple_of(2) {
            Arc::new(ProbeMob(MobEntity::new(Entity::new(
                world.clone(),
                pos,
                &EntityType::COW,
            ))))
        } else {
            InteractionEntity::new(Entity::new(world.clone(), pos, &EntityType::INTERACTION))
        };
        world.spawn_entity(entity.clone());
        entity
    }

    /// The index changes before the version of the list does. Searches in between use it as it is.
    #[tokio::test]
    async fn a_search_during_a_spawn_does_not_rebuild_the_index()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let entity = |x| -> Arc<dyn EntityBase> {
            let position = Vector3::new(x, 64.0, 0.0);
            let entity = Entity::new(world.clone(), position, &EntityType::INTERACTION);
            InteractionEntity::new(entity)
        };
        world.spawn_entity(entity(0.0));
        let area = BoundingBox::new(Vector3::new(-9.0, 60.0, -9.0), Vector3::new(9.0, 70.0, 9.0));
        assert_eq!(ids(&world.get_entities_at_box(&area)).len(), 1);
        let rebuilds = world.entity_index.rebuilds();

        let spawning = entity(1.0);
        let version = world.entities.version();
        world.entity_index.pushed(version, &spawning);
        assert_eq!(ids(&world.get_entities_at_box(&area)).len(), 2);
        assert_eq!(world.entity_index.rebuilds(), rebuilds);
        world.level.shutdown().await;
        Ok(())
    }

    /// Spawns and removals update the index in place: answers stay those of a linear scan,
    /// in list order, and the index is not rebuilt for each change.
    #[tokio::test]
    async fn spawns_and_removals_update_the_index_in_place()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let mut rng = Lcg(42);
        let mut live: Vec<Arc<dyn EntityBase>> = Vec::new();
        for _ in 0..50 {
            live.push(spawn(&world, &mut rng));
        }
        assert_matches_scan(&world, &mut rng);
        let rebuilds = world.entity_index.rebuilds();

        for step in 0..600 {
            if live.is_empty() || !rng.next().is_multiple_of(3) {
                live.push(spawn(&world, &mut rng));
            } else {
                let victim = live.swap_remove((rng.next() as usize) % live.len());
                world.remove_entity(victim.as_ref());
                assert!(
                    world
                        .get_entity_by_id(victim.get_entity().entity_id)
                        .is_none()
                );
            }
            // Entities move between queries, too. Most only cross the border of a cell.
            if let Some(mover) = live.get((rng.next() as usize) % live.len().max(1)) {
                let mover = mover.get_entity();
                let to = Vector3::new(rng.coord(), rng.coord(), rng.coord());
                mover.set_pos(if step % 5 == 0 {
                    Vector3::new(to.x, 64.0, to.z)
                } else {
                    mover.pos.load() + to * 0.1
                });
            }
            if step % 25 == 0 {
                assert_matches_scan(&world, &mut rng);
            }
        }
        assert_matches_scan(&world, &mut rng);
        assert_eq!(
            world.entity_index.rebuilds(),
            rebuilds,
            "spawning and removing must not rebuild the index"
        );

        // Enough removals compact the keys with one rebuild, and answers stay right.
        for _ in 0..1500 {
            live.push(spawn(&world, &mut rng));
        }
        while live.len() > 100 {
            let victim = live.pop().ok_or("empty")?;
            world.remove_entity(victim.as_ref());
        }
        assert_matches_scan(&world, &mut rng);
        assert!(world.entity_index.rebuilds() > rebuilds);

        // The same entity registered twice: a removal takes both out, like the list's retain.
        let twice = spawn(&world, &mut rng);
        world.spawn_entity_non_save(twice.clone());
        assert_matches_scan(&world, &mut rng);
        world.remove_entity(twice.as_ref());
        assert!(
            world
                .get_entity_by_id(twice.get_entity().entity_id)
                .is_none()
        );
        assert_matches_scan(&world, &mut rng);

        world.level.shutdown().await;
        Ok(())
    }
}
