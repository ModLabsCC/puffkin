//! Ticks entities at the same time and still gets the result of ticking them in list order: an
//! entity waits for every earlier one that it can affect or that can affect it.

use std::cell::RefCell;
use std::collections::BinaryHeap;
use std::sync::atomic::{
    AtomicU32, AtomicUsize,
    Ordering::{AcqRel, Relaxed},
};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use puffkin_data::entity::EntityType;
use puffkin_profiler::scope::Tag;
use puffkin_util::math::boundingbox::BoundingBox;
use rustc_hash::FxHashMap;
#[cfg(debug_assertions)]
use rustc_hash::FxHashSet;

use super::entity_islands::{
    Grid, PassiveBlockWrites, PlanningBudget, Query, TickReach, overlaps, union,
};
use crate::entity::EntityBase;
use crate::entity::ai::target_match::TargetMatch;

/// Work that all entities together may cause while the graph is built.
const MAX_WORK: usize = 1 << 20;
/// Entities whose reach one job resolves.
const PLANNED_TOGETHER: usize = 64;
/// Entities without open dependencies that a thread takes at once.
const TAKEN_TOGETHER: usize = 8;
/// Width from which areas in the same [place](place_of) share a resource.
const SHARED_AREA_WIDTH: f64 = 32.0;
const NONE: u32 = u32::MAX;
#[cfg(debug_assertions)]
const MAX_REPORTED_ESCAPES: u32 = 20;

/// An entity that does not tick, but that others can find or change.
#[derive(Clone, Copy, Debug)]
pub struct IdleEntity {
    pub id: i32,
    pub body: BoundingBox,
    pub entity_type: &'static EntityType,
}

/// Something a tick uses: an entity, a player or the blocks in an area.
#[derive(Clone, Copy)]
struct Access {
    resource: u32,
    kind: AccessKind,
}

/// In the order in which [`TickGraph::order`] needs them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AccessKind {
    Change,
    /// Pushes away, which only changes the velocity. The order of several pushes counts.
    Push,
    /// Reads anything but the velocity.
    Read,
}

/// What some successive nodes access, one node after the other.
#[derive(Default)]
struct Accesses {
    /// Where the accesses of each node end.
    ends: Vec<usize>,
    all: Vec<Access>,
}

impl Accesses {
    fn by_node(&self) -> impl Iterator<Item = &[Access]> {
        let starts = std::iter::once(0).chain(self.ends.iter().copied());
        starts
            .zip(&self.ends)
            .map(|(start, end)| &self.all[start..*end])
    }
}

/// Tells which large areas mostly cover each other. A mob with an unknown tick can change blocks
/// far around it, and everybody nearby who looks for a path would read each of those areas.
fn place_of(area: &BoundingBox) -> Option<[i32; 4]> {
    let size = area.max - area.min;
    let width = size.x.max(size.z);
    if width < SHARED_AREA_WIDTH {
        return None;
    }
    let magnitude = width.log2().floor() as i32;
    // At most half as wide as the areas.
    let step = f64::from(magnitude - 1).exp2();
    let center = (area.min + area.max) * (0.5 / step);
    let [x, y, z] = [center.x, center.y, center.z].map(|n| n.floor() as i32);
    Some([magnitude, x, y, z])
}

/// Memory for the next graph.
#[derive(Default)]
pub struct Buffers {
    /// Who waits for whom, as the earlier and the later node.
    edges: Vec<(u32, u32)>,
    /// Readers of a resource as linked lists: the node and the reader before it.
    readers: Vec<(u32, u32)>,
}

/// Entities that one kind of search can find.
struct Findable {
    types: TargetMatch,
    bodies: Grid,
    slots: Vec<u32>,
}

/// Everything the entities of a tick can reach.
struct Surroundings<'a> {
    nodes: &'a [TickReach],
    /// Resources of the entities and players.
    slots: FxHashMap<i32, u32>,
    entities: Grid,
    findable: Vec<Findable>,
    players: Grid,
    first_player: usize,
    /// Areas where blocks can change.
    areas: Grid,
    /// Resource of each area.
    area_resources: Vec<u32>,
    /// Area that a node changes itself.
    own_area: FxHashMap<usize, u32>,
    /// What changes when somebody touches an entity.
    side_effects: FxHashMap<u32, Vec<Access>>,
    resources: usize,
}

impl<'a> Surroundings<'a> {
    fn new(
        ids: &[i32],
        nodes: &'a [TickReach],
        idle_entities: &[IdleEntity],
        players: &[(i32, BoundingBox)],
        passive_writes: &[(i32, PassiveBlockWrites)],
    ) -> Option<Self> {
        let mut budget =
            PlanningBudget::for_entities(nodes.len() + idle_entities.len() + players.len());
        budget.spend(nodes.len() + idle_entities.len() + players.len())?;
        let bodies = || {
            let nodes = nodes.iter().map(|reach| (reach.body, reach.entity_type));
            let idle = idle_entities.iter();
            nodes.chain(idle.map(|idle| (idle.body, Some(idle.entity_type))))
        };
        let first_player = nodes.len() + idle_entities.len();
        let mut entities = Grid::default();
        for (slot, (body, _)) in bodies().enumerate() {
            entities.insert(slot, body, &mut budget)?;
        }
        let ids = ids.iter().copied();
        let ids = ids.chain(idle_entities.iter().map(|idle| idle.id));
        let mut slots: FxHashMap<i32, u32> = ids.zip(0..).collect();
        let mut player_bodies = Grid::default();
        for (offset, (id, body)) in players.iter().enumerate() {
            slots.insert(*id, (first_player + offset) as u32);
            player_bodies.insert(offset, *body, &mut budget)?;
        }
        let mut resources = first_player + players.len();
        for reach in nodes {
            for id in reach.links.iter().chain(&reach.watched) {
                slots.entry(*id).or_insert_with(|| {
                    resources += 1;
                    resources as u32 - 1
                });
            }
        }

        let mut surroundings = Self {
            nodes,
            slots,
            entities,
            findable: Vec::new(),
            players: player_bodies,
            first_player,
            areas: Grid::default(),
            area_resources: Vec::new(),
            own_area: FxHashMap::default(),
            side_effects: FxHashMap::default(),
            resources,
        };
        surroundings.add_searches(bodies, &mut budget)?;
        surroundings.add_changed_areas(passive_writes, &mut budget)?;
        Some(surroundings)
    }

    fn add_searches<T: Iterator<Item = (BoundingBox, Option<&'static EntityType>)>>(
        &mut self,
        bodies: impl Fn() -> T,
        budget: &mut PlanningBudget,
    ) -> Option<()> {
        for reach in self.nodes {
            for (_, types) in &reach.searches {
                if self.findable.iter().any(|known| known.types == *types) {
                    continue;
                }
                let mut findable = Findable {
                    types: *types,
                    bodies: Grid::default(),
                    slots: Vec::new(),
                };
                // Every mob can drop something.
                let finds_drops =
                    types.matches(&EntityType::ITEM) || types.matches(&EntityType::EXPERIENCE_ORB);
                budget.spend(self.entities.len())?;
                for (slot, (body, entity_type)) in bodies().enumerate() {
                    if finds_drops || entity_type.is_none_or(|found| types.matches(found)) {
                        findable.bodies.insert(findable.slots.len(), body, budget)?;
                        findable.slots.push(slot as u32);
                    }
                }
                self.findable.push(findable);
            }
        }
        Some(())
    }

    fn add_changed_areas(
        &mut self,
        passive_writes: &[(i32, PassiveBlockWrites)],
        budget: &mut PlanningBudget,
    ) -> Option<()> {
        let mut areas: Vec<(BoundingBox, u32)> = Vec::new();
        let mut places = FxHashMap::default();
        for (slot, reach) in self.nodes.iter().enumerate() {
            let Some(area) = reach.block_writes else {
                continue;
            };
            let known = place_of(&area).map(|place| *places.entry(place).or_insert(areas.len()));
            let resource = if let Some((shared, resource)) = known.and_then(|i| areas.get_mut(i)) {
                *shared = union(shared, &area);
                *resource
            } else {
                let resource = self.resources as u32;
                self.resources += 1;
                areas.push((area, resource));
                resource
            };
            self.own_area.insert(slot, resource);
        }
        for (area, resource) in areas {
            self.add_area(area, resource, budget)?;
        }

        let mut query = Query::new(self.entities.len());
        let mut shared: Vec<(BoundingBox, u32)> = Vec::new();
        for (id, writes) in passive_writes {
            let owner = *self.slots.get(id)?;
            budget.spend(shared.len())?;
            // Overlapping areas share one resource, so nobody has to wait for only one of them.
            let resource = self.resources as u32;
            self.resources += 1;
            let mut joined = resource;
            for (area, other) in &shared {
                if overlaps(area, &writes.blocks) {
                    joined = joined.min(*other);
                }
            }
            for index in 0..shared.len() {
                let (area, other) = shared[index];
                if overlaps(&area, &writes.blocks) && other != joined {
                    for (_, replaced) in &mut shared {
                        if *replaced == other {
                            *replaced = joined;
                        }
                    }
                }
            }
            shared.push((writes.blocks, joined));

            let mut changed = Vec::new();
            let notified = self
                .entities
                .area_of(owner as usize)?
                .expand_all(writes.notification_radius);
            for area in [&writes.blocks, &notified] {
                self.entities
                    .for_each_overlapping(&mut query, area, budget, |slot| {
                        changed.push(Access {
                            resource: slot as u32,
                            kind: AccessKind::Change,
                        });
                    })?;
            }
            self.side_effects.entry(owner).or_default().extend(changed);
        }
        for ((id, _), (area, resource)) in passive_writes.iter().zip(shared) {
            let owner = *self.slots.get(id)?;
            self.side_effects.entry(owner).or_default().push(Access {
                resource,
                kind: AccessKind::Change,
            });
            self.add_area(area, resource, budget)?;
        }
        Some(())
    }

    fn add_area(
        &mut self,
        area: BoundingBox,
        resource: u32,
        budget: &mut PlanningBudget,
    ) -> Option<()> {
        self.areas.insert(self.area_resources.len(), area, budget)?;
        self.area_resources.push(resource);
        Some(())
    }

    /// Longest list a [`Query`] has to cover.
    fn query_len(&self) -> usize {
        self.entities
            .len()
            .max(self.players.len())
            .max(self.areas.len())
    }

    /// Adds what the tick of `node` can read or change.
    fn accesses_of(
        &self,
        node: usize,
        query: &mut Query,
        found: &mut Vec<Access>,
        budget: &mut PlanningBudget,
    ) -> Option<()> {
        let reach = &self.nodes[node];
        let first = found.len();
        let changed = |slot: usize| Access {
            resource: slot as u32,
            kind: AccessKind::Change,
        };
        let read = |resource: u32| Access {
            resource,
            kind: AccessKind::Read,
        };
        found.push(changed(node));
        let touch = if reach.only_pushes {
            AccessKind::Push
        } else {
            AccessKind::Change
        };
        self.entities
            .for_each_overlapping(query, &reach.entities, budget, |slot| {
                if slot != node {
                    found.push(Access {
                        resource: slot as u32,
                        kind: touch,
                    });
                }
            })?;
        self.players
            .for_each_overlapping(query, &reach.players, budget, |player| {
                found.push(changed(self.first_player + player));
            })?;
        for link in &reach.links {
            found.push(changed(*self.slots.get(link)? as usize));
        }
        if reach.entity_type.is_none() {
            // Hurting somebody can also change whoever belongs to them.
            for index in first..found.len() {
                if let Some(touched) = self.nodes.get(found[index].resource as usize) {
                    budget.spend(touched.links.len())?;
                    for link in &touched.links {
                        found.push(changed(*self.slots.get(link)? as usize));
                    }
                }
            }
        }
        if !self.side_effects.is_empty() {
            for index in first..found.len() {
                if let Some(effects) = self.side_effects.get(&found[index].resource) {
                    budget.spend(effects.len())?;
                    found.extend(effects);
                }
            }
        }
        if let Some(area) = self.own_area.get(&node) {
            found.push(changed(*area as usize));
        }

        for (distance, types) in &reach.searches {
            let findable = self.findable.iter().find(|known| known.types == *types)?;
            let area = reach.body.expand_all(*distance);
            findable
                .bodies
                .for_each_overlapping(query, &area, budget, |index| {
                    found.push(read(findable.slots[index]));
                })?;
        }
        self.players
            .for_each_overlapping(query, &reach.visible_players, budget, |player| {
                found.push(read((self.first_player + player) as u32));
            })?;
        for id in &reach.watched {
            found.push(read(*self.slots.get(id)?));
        }
        self.areas
            .for_each_overlapping(query, &reach.block_reads, budget, |area| {
                found.push(read(self.area_resources[area]));
            })?;
        Some(())
    }

    /// The accesses of [`PLANNED_TOGETHER`] nodes, together with the work they took.
    fn accesses_from(&self, start: usize, query: &mut Query) -> Option<(Accesses, usize)> {
        let mut budget = PlanningBudget::default();
        let mut found = Accesses::default();
        for node in start..self.nodes.len().min(start + PLANNED_TOGETHER) {
            let first = found.all.len();
            self.accesses_of(node, query, &mut found.all, &mut budget)?;
            found.all[first..].sort_unstable_by_key(|access| access.kind);
            found.ends.push(found.all.len());
        }
        let work = budget.spent() + found.all.len();
        Some((found, work))
    }
}

/// The accesses of all nodes. Other threads find them while one already orders the first ones.
struct Planned<'a> {
    surroundings: &'a Surroundings<'a>,
    /// In list order. `None` for those that exceed the budget.
    parts: Vec<OnceLock<Option<Accesses>>>,
    taken: AtomicUsize,
    spent: AtomicUsize,
}

impl<'a> Planned<'a> {
    fn new(surroundings: &'a Surroundings<'a>) -> Self {
        let parts = surroundings.nodes.len().div_ceil(PLANNED_TOGETHER);
        Self {
            surroundings,
            parts: (0..parts).map(|_| OnceLock::new()).collect(),
            taken: AtomicUsize::new(0),
            spent: AtomicUsize::new(0),
        }
    }

    /// Plans the first part that nobody took yet, if any.
    fn plan_next(&self, query: &mut Query) -> bool {
        let index = self.taken.fetch_add(1, Relaxed);
        let Some(part) = self.parts.get(index) else {
            return false;
        };
        let found = self
            .surroundings
            .accesses_from(index * PLANNED_TOGETHER, query)
            .filter(|(_, work)| self.spent.fetch_add(*work, Relaxed) + work <= MAX_WORK);
        part.get_or_init(|| found.map(|(found, _)| found));
        true
    }

    /// Plans other parts until somebody finished this one.
    fn part(&self, index: usize, query: &mut Query) -> Option<&Accesses> {
        loop {
            if let Some(part) = self.parts[index].get() {
                return part.as_ref();
            }
            if !self.plan_next(query) {
                std::thread::yield_now();
            }
        }
    }

    /// Runs `order` with all parts in list order, while other threads plan them.
    fn in_order<T>(
        &self,
        order: impl FnOnce(&mut dyn Iterator<Item = Option<&Accesses>>) -> T,
    ) -> T {
        let new_query = || Query::new(self.surroundings.query_len());
        let tag = Tag::current();
        let threads = rayon::current_num_threads().min(self.parts.len());
        rayon::in_place_scope(|scope| {
            for _ in 1..threads {
                scope.spawn(|_| {
                    let _scope = tag.enter();
                    let mut query = new_query();
                    while self.plan_next(&mut query) {}
                });
            }
            let mut query = new_query();
            let result =
                order(&mut (0..self.parts.len()).map(|index| self.part(index, &mut query)));
            // Nobody needs the parts that are left if it gave up.
            self.taken.store(self.parts.len(), Relaxed);
            result
        })
    }
}

/// Who accessed a resource so far.
#[derive(Clone, Copy)]
struct Accessed {
    /// The last node that changed it.
    changed_by: u32,
    /// The last one that pushed it since then.
    pushed_by: u32,
    /// Newest of the [`Buffers::readers`] since the last change.
    reader: u32,
}

/// Which entities wait for which others in one tick.
pub struct TickGraph {
    /// How many others each entity waits for.
    waits_for: Vec<u32>,
    /// Entities waiting for each one: `waiting[starts[i]..starts[i + 1]]`.
    starts: Vec<u32>,
    waiting: Vec<u32>,
    /// Length of the longest chain of entities that starts with each one.
    chains: Vec<u32>,
    #[cfg(debug_assertions)]
    reachable: Arc<Reachable>,
}

impl TickGraph {
    /// Orders the ticking entities, given in list order by their ids and reaches.
    /// Returns `None` when the tick needs serial execution or planning exceeds its budget.
    #[must_use]
    pub fn new(
        ids: &[i32],
        reaches: &[TickReach],
        idle_entities: &[IdleEntity],
        players: &[(i32, BoundingBox)],
        passive_writes: &[(i32, PassiveBlockWrites)],
        buffers: &mut Buffers,
    ) -> Option<Self> {
        if reaches.iter().any(|reach| reach.global) {
            return None;
        }
        let surroundings = Surroundings::new(ids, reaches, idle_entities, players, passive_writes)?;
        let planned = Planned::new(&surroundings);
        let graph = planned
            .in_order(|parts| Self::order(parts, reaches.len(), surroundings.resources, buffers))?;
        #[cfg(debug_assertions)]
        let graph = Self {
            reachable: Arc::new(Reachable::new(&surroundings.slots, &planned.parts)),
            ..graph
        };
        Some(graph)
    }

    /// Whoever changes something waits for everybody who accessed it before. Whoever only reads
    /// it waits for the last change, and so does who only pushes it, but also for the last push.
    /// `None` if a part of the accesses is missing.
    fn order<'a>(
        accesses: impl Iterator<Item = Option<&'a Accesses>>,
        nodes: usize,
        resources: usize,
        Buffers { edges, readers }: &mut Buffers,
    ) -> Option<Self> {
        edges.clear();
        readers.clear();
        let mut accessed = vec![
            Accessed {
                changed_by: NONE,
                pushed_by: NONE,
                reader: NONE,
            };
            resources
        ];
        let mut waits_for = vec![0; nodes];
        let mut last_waiting = vec![NONE; nodes];
        let mut index = 0;
        for part in accesses {
            for found in part?.by_node() {
                let mut wait_for = |other: u32| {
                    if other != NONE && other != index && last_waiting[other as usize] != index {
                        last_waiting[other as usize] = index;
                        edges.push((other, index));
                        waits_for[index as usize] += 1;
                    }
                };
                for access in found {
                    let state = &mut accessed[access.resource as usize];
                    if access.kind != AccessKind::Change && state.changed_by == index {
                        continue;
                    }
                    // Whoever came after the last change already waits for it.
                    let is_first = match access.kind {
                        AccessKind::Change => state.pushed_by == NONE && state.reader == NONE,
                        AccessKind::Push => state.pushed_by == NONE,
                        AccessKind::Read => true,
                    };
                    if is_first {
                        wait_for(state.changed_by);
                    }
                    match access.kind {
                        AccessKind::Change => {
                            wait_for(state.pushed_by);
                            state.pushed_by = NONE;
                            while state.reader != NONE {
                                let (reader, before) = readers[state.reader as usize];
                                wait_for(reader);
                                state.reader = before;
                            }
                            state.changed_by = index;
                        }
                        AccessKind::Push => {
                            wait_for(state.pushed_by);
                            state.pushed_by = index;
                        }
                        AccessKind::Read => {
                            readers.push((index, state.reader));
                            state.reader = readers.len() as u32 - 1;
                        }
                    }
                }
                index += 1;
            }
        }

        let mut starts = vec![0; nodes + 1];
        for (first, _) in edges.iter() {
            starts[*first as usize + 1] += 1;
        }
        for node in 0..nodes {
            starts[node + 1] += starts[node];
        }
        let mut next = starts.clone();
        let mut waiting = vec![0; edges.len()];
        for &mut (first, then) in edges {
            let position = &mut next[first as usize];
            waiting[*position as usize] = then;
            *position += 1;
        }
        let mut chains = vec![0u32; nodes];
        for node in (0..nodes).rev() {
            let next = &waiting[starts[node] as usize..starts[node + 1] as usize];
            let chain = next.iter().map(|&next| chains[next as usize]).max();
            chains[node] = chain.unwrap_or(0) + 1;
        }
        Some(Self {
            waits_for,
            starts,
            waiting,
            chains,
            #[cfg(debug_assertions)]
            reachable: Arc::default(),
        })
    }

    fn job(&self, node: u32) -> Job {
        (self.chains[node as usize], node)
    }

    /// Entities that have to tick one after another at least.
    #[must_use]
    pub fn longest_chain(&self) -> usize {
        self.chains.iter().copied().max().unwrap_or(0) as usize
    }

    /// Entities that wait for `node`, without the ones that wait for those.
    #[must_use]
    pub fn waiting_for(&self, node: usize) -> &[u32] {
        &self.waiting[self.starts[node] as usize..self.starts[node + 1] as usize]
    }

    /// Whether `later` ticks after `earlier` in every run.
    #[must_use]
    pub fn is_ordered(&self, earlier: usize, later: usize) -> bool {
        let mut pending = vec![earlier as u32];
        let mut seen = vec![false; self.waits_for.len()];
        while let Some(node) = pending.pop() {
            if node as usize == later {
                return true;
            }
            if !std::mem::replace(&mut seen[node as usize], true) {
                pending.extend(self.waiting_for(node as usize));
            }
        }
        false
    }

    /// Ticks every entity once, on as many threads as the order allows. Each thread keeps what
    /// `enter` returns until it is done. Returns what the entities [postponed](postpone), in list
    /// order.
    #[must_use]
    pub fn run<G>(
        &self,
        enter: &(impl Fn() -> G + Sync),
        tick: &(impl Fn(usize) + Sync),
    ) -> Vec<(usize, Postponed)> {
        let mut ready: Vec<_> = (0..self.waits_for.len() as u32)
            .filter(|node| self.waits_for[*node as usize] == 0)
            .map(|node| self.job(node))
            .collect();
        ready.sort_unstable_by(|first, second| second.cmp(first));
        let max_threads = rayon::current_num_threads();
        let threads = ready.len().div_ceil(TAKEN_TOGETHER).min(max_threads);
        let run = Run {
            graph: self,
            waits_for: self.waits_for.iter().copied().map(AtomicU32::new).collect(),
            tick,
            postponed: Mutex::default(),
            ready,
            taken: AtomicUsize::new(0),
            threads: AtomicUsize::new(threads),
            max_threads,
        };
        rayon::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|scope| run.work(scope, enter, BinaryHeap::new()));
            }
        });
        let mut postponed = run
            .postponed
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        // Stable, so the actions of one entity keep their order.
        postponed.sort_by_key(|(node, _)| *node);
        postponed
    }
}

pub type Postponed = Box<dyn FnOnce() + Send>;

thread_local! {
    /// What the ticking entity postponed, or `None` while entities tick in list order.
    static POSTPONED: RefCell<Option<Vec<Postponed>>> = const { RefCell::new(None) };
}

/// Runs `action` once every entity has ticked, because it reaches too far to plan for it. It runs
/// at once while entities tick in list order.
pub fn postpone(action: impl FnOnce() + Send + 'static) {
    let action: Postponed = Box::new(action);
    let action = POSTPONED.with_borrow_mut(|postponed| match postponed {
        Some(postponed) => {
            postponed.push(action);
            None
        }
        None => Some(action),
    });
    if let Some(action) = action {
        action();
    }
}

/// A node that can tick, after the length of the longest chain it starts. The longest one goes
/// first, because the tick cannot end before it.
type Job = (u32, u32);

struct Run<'a, T> {
    graph: &'a TickGraph,
    waits_for: Vec<AtomicU32>,
    tick: &'a T,
    postponed: Mutex<Vec<(usize, Postponed)>>,
    /// The nodes that never waited, of which the first `taken` ones are taken.
    ready: Vec<Job>,
    taken: AtomicUsize,
    /// Threads that tick entities right now.
    threads: AtomicUsize,
    max_threads: usize,
}

impl<T: Fn(usize) + Sync> Run<'_, T> {
    /// Ticks `jobs`, everything that only waited for them, and then others that are ready. Never
    /// blocks: whoever finishes the last entity that another one waits for ticks that one too.
    fn work<'scope, G>(
        &'scope self,
        scope: &rayon::Scope<'scope>,
        enter: &'scope (impl Fn() -> G + Sync),
        mut jobs: BinaryHeap<Job>,
    ) {
        let _entered = enter();
        while let Some((_, node)) = jobs.pop().or_else(|| self.take_ready(&mut jobs)) {
            #[cfg(debug_assertions)]
            enter_node(&self.graph.reachable, node as usize);
            POSTPONED.set(Some(Vec::new()));
            (self.tick)(node as usize);
            let postponed = POSTPONED.take().unwrap_or_default();
            if !postponed.is_empty() {
                self.postponed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend(postponed.into_iter().map(|action| (node as usize, action)));
            }
            #[cfg(debug_assertions)]
            leave();
            for &next in self.graph.waiting_for(node as usize) {
                if self.waits_for[next as usize].fetch_sub(1, AcqRel) == 1 {
                    jobs.push(self.graph.job(next));
                }
            }
            // This thread goes on with the most urgent one, an idle thread can take some others.
            if jobs.len() > 1 && self.add_thread() {
                let mut kept = BinaryHeap::with_capacity(jobs.len());
                let mut given = BinaryHeap::with_capacity(jobs.len());
                while let Some(job) = jobs.pop() {
                    kept.push(job);
                    given.extend(jobs.pop());
                }
                jobs = kept;
                scope.spawn(move |scope| self.work(scope, enter, given));
            }
        }
        self.threads.fetch_sub(1, Relaxed);
    }

    /// Takes some of the nodes that never waited, and returns the first one of them.
    fn take_ready(&self, jobs: &mut BinaryHeap<Job>) -> Option<Job> {
        if self.taken.load(Relaxed) >= self.ready.len() {
            return None;
        }
        let start = self.taken.fetch_add(TAKEN_TOGETHER, Relaxed);
        let end = (start + TAKEN_TOGETHER).min(self.ready.len());
        jobs.extend(self.ready.get(start..end)?);
        jobs.pop()
    }

    /// Counts one more thread if there is an idle one.
    fn add_thread(&self) -> bool {
        self.threads.load(Relaxed) < self.max_threads
            && self
                .threads
                .try_update(Relaxed, Relaxed, |threads| {
                    (threads < self.max_threads).then_some(threads + 1)
                })
                .is_ok()
    }
}

/// What the plan of a tick allows each entity to access.
#[cfg(debug_assertions)]
#[derive(Default)]
struct Reachable {
    slots: FxHashMap<i32, u32>,
    /// Resources of each node.
    accesses: Vec<FxHashSet<u32>>,
}

#[cfg(debug_assertions)]
impl Reachable {
    fn new(slots: &FxHashMap<i32, u32>, parts: &[OnceLock<Option<Accesses>>]) -> Self {
        Self {
            slots: slots.clone(),
            accesses: parts
                .iter()
                .filter_map(|part| part.get()?.as_ref())
                .flat_map(Accesses::by_node)
                .map(|found| found.iter().map(|access| access.resource).collect())
                .collect(),
        }
    }
}

#[cfg(debug_assertions)]
thread_local! {
    static TICKING: std::cell::RefCell<Option<(Arc<Reachable>, usize)>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(debug_assertions)]
static REPORTED_ESCAPES: AtomicU32 = AtomicU32::new(0);

/// Marks `node` as ticking on this thread until [`leave`].
#[cfg(debug_assertions)]
fn enter_node(reachable: &Arc<Reachable>, node: usize) {
    TICKING.set(Some((reachable.clone(), node)));
}

#[cfg(debug_assertions)]
fn leave() {
    TICKING.set(None);
}

/// [`check_reached`] for everybody a search found.
pub fn check_all_reached(entities: &[Arc<dyn EntityBase>]) {
    if cfg!(debug_assertions) {
        for entity in entities {
            check_reached(entity.get_entity().entity_id);
        }
    }
}

/// Warns in debug builds when the ticking entity reaches one that its plan does not include.
#[cfg_attr(
    not(debug_assertions),
    expect(
        clippy::missing_const_for_fn,
        reason = "The debug implementation accesses thread-local state"
    )
)]
pub fn check_reached(entity_id: i32) {
    #[cfg(debug_assertions)]
    TICKING.with_borrow(|ticking| {
        let Some((reachable, node)) = ticking else {
            return;
        };
        // Entities that appeared during the tick are not planned.
        let Some(slot) = reachable.slots.get(&entity_id) else {
            return;
        };
        if !reachable.accesses[*node].contains(slot)
            && REPORTED_ESCAPES.fetch_add(1, Relaxed) < MAX_REPORTED_ESCAPES
        {
            let ticking = reachable
                .slots
                .iter()
                .find_map(|(id, slot)| (*slot as usize == *node).then_some(*id));
            tracing::warn!(
                "Entity {} reached entity {entity_id}, which its tick reach does not include",
                ticking.unwrap_or_default()
            );
        }
    });
    #[cfg(not(debug_assertions))]
    let _ = entity_id;
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::atomic::AtomicBool;

    use puffkin_util::math::vector3::Vector3;
    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::*;

    type Reaches = [(i32, TickReach)];
    type Bodies = [(i32, BoundingBox)];

    pub fn plan(
        nodes: &Reaches,
        idle_entities: &[IdleEntity],
        players: &Bodies,
        passive_writes: &[(i32, PassiveBlockWrites)],
    ) -> Option<TickGraph> {
        let (ids, reaches): (Vec<_>, Vec<_>) = nodes.iter().cloned().unzip();
        let mut buffers = Buffers::default();
        TickGraph::new(
            &ids,
            &reaches,
            idle_entities,
            players,
            passive_writes,
            &mut buffers,
        )
    }

    pub fn cube(x: f64, size: f64) -> BoundingBox {
        BoundingBox::new(
            Vector3::new(x, 64.0, 0.0),
            Vector3::new(x + size, 64.0 + size, size),
        )
    }

    pub fn node(id: i32, x: f64, range: f64) -> (i32, TickReach) {
        let body = cube(x, 1.0);
        let area = body.expand_all(range);
        (
            id,
            TickReach {
                entity_type: Some(&EntityType::PIG),
                body,
                entities: area,
                searches: Vec::new(),
                players: area,
                visible_players: area,
                block_reads: body,
                block_writes: None,
                only_pushes: false,
                global: false,
                links: Vec::new(),
                watched: Vec::new(),
            },
        )
    }

    const fn idle(id: i32, body: BoundingBox) -> IdleEntity {
        IdleEntity {
            id,
            body,
            entity_type: &EntityType::PIG,
        }
    }

    fn pairs(graph: &TickGraph) -> Vec<(usize, usize)> {
        let len = graph.waits_for.len();
        (0..len)
            .flat_map(|first| (first + 1..len).map(move |then| (first, then)))
            .filter(|&(first, then)| graph.is_ordered(first, then))
            .collect()
    }

    /// Every pair that may not tick at the same time.
    #[expect(
        clippy::expect_used,
        reason = "Ordinary fixtures must fit the planning budget."
    )]
    pub fn in_order(
        nodes: &Reaches,
        idle_entities: &[IdleEntity],
        players: &Bodies,
    ) -> Vec<(usize, usize)> {
        let graph = plan(nodes, idle_entities, players, &[])
            .expect("ordinary fixture exceeded the planning budget");
        pairs(&graph)
    }

    fn bounds(random: &mut StdRng) -> BoundingBox {
        let min = Vector3::new(
            f64::from(random.random_range(-16..16)) * 4.0,
            f64::from(random.random_range(-4..4)) * 16.0,
            f64::from(random.random_range(-16..16)) * 4.0,
        );
        let size = [0.25, 4.0, 4.25, 16.0][random.random_range(0..4)];
        BoundingBox::new(min, min + Vector3::new(size, 2.0, size))
    }

    /// 64 entities, 16 of them packed. Every third has an unknown tick.
    fn random_reaches(random: &mut StdRng) -> Vec<(i32, TickReach)> {
        let types = [&EntityType::PIG, &EntityType::ZOMBIE, &EntityType::VILLAGER];
        (0..64)
            .map(|id| {
                let body = if id < 16 {
                    let min = Vector3::new(f64::from(id % 4) * 0.5, 0.0, f64::from(id / 4) * 0.5);
                    BoundingBox::new(min, min + Vector3::new(0.25, 2.0, 0.25))
                } else {
                    bounds(random)
                };
                let searched = [
                    TargetMatch::Type(types[id as usize % 3]),
                    TargetMatch::AnyOf(&[&EntityType::PIG, &EntityType::ZOMBIE]),
                    TargetMatch::Type(&EntityType::ITEM),
                ][random.random_range(0..3)];
                let reach = TickReach {
                    entity_type: (id % 3 != 0).then(|| types[random.random_range(0..3)]),
                    body,
                    entities: body.expand_all(0.5),
                    only_pushes: id % 3 == 1,
                    searches: if id % 5 == 0 {
                        vec![(8.0, searched)]
                    } else {
                        Vec::new()
                    },
                    players: body.expand_all(1.0),
                    visible_players: body.expand_all(4.0),
                    block_reads: bounds(random),
                    block_writes: (id % 8 == 0).then(|| bounds(random)),
                    global: false,
                    links: if id % 21 == 0 { vec![1000] } else { Vec::new() },
                    watched: if id % 11 == 0 {
                        vec![random.random_range(0..64), 1000]
                    } else {
                        Vec::new()
                    },
                };
                (id, reach)
            })
            .collect()
    }

    /// Ids of the entities and players that a tick changes, pushes and reads.
    fn touched(
        nodes: &Reaches,
        idle_entities: &[IdleEntity],
        players: &Bodies,
        node: usize,
    ) -> [Vec<i32>; 3] {
        let (own_id, reach) = &nodes[node];
        let entities: Vec<_> = nodes
            .iter()
            .map(|(id, other)| (*id, other.body, other.entity_type))
            .chain(
                idle_entities
                    .iter()
                    .map(|other| (other.id, other.body, Some(other.entity_type))),
            )
            .collect();
        let mut changes = vec![*own_id];
        let mut pushes = Vec::new();
        let touched = if reach.only_pushes {
            &mut pushes
        } else {
            &mut changes
        };
        touched.extend(
            entities
                .iter()
                .filter(|(_, body, _)| overlaps(&reach.entities, body))
                .map(|(id, ..)| *id),
        );
        if reach.entity_type.is_none() {
            for index in 0..changes.len() {
                if let Some((_, other)) = nodes.iter().find(|(id, _)| *id == changes[index]) {
                    changes.extend(&other.links);
                }
            }
        }
        changes.extend(&reach.links);
        let mut reads = reach.watched.clone();
        for (area, found) in [
            (&reach.players, &mut changes),
            (&reach.visible_players, &mut reads),
        ] {
            found.extend(
                players
                    .iter()
                    .filter(|(_, body)| overlaps(area, body))
                    .map(|(id, _)| *id),
            );
        }
        for (distance, types) in &reach.searches {
            let area = reach.body.expand_all(*distance);
            reads.extend(
                entities
                    .iter()
                    .filter(|(_, body, entity_type)| {
                        overlaps(&area, body)
                            && (types.matches(&EntityType::ITEM)
                                || entity_type.is_none_or(|found| types.matches(found)))
                    })
                    .map(|(id, ..)| *id),
            );
        }
        [changes, pushes, reads]
    }

    /// Large areas share resources, so somebody may wait without a reason, but never the reverse.
    #[test]
    fn whoever_reads_blocks_that_can_change_waits() -> Result<(), &'static str> {
        let mut random = StdRng::seed_from_u64(7);
        let mut area = |widths: std::ops::Range<f64>| {
            let [x, y, z] = [0; 3].map(|_| random.random_range(-60.0..60.0));
            let width = random.random_range(widths);
            let min = Vector3::new(x, y, z);
            BoundingBox::new(min, min + Vector3::new(width, width * 0.5, width))
        };
        for _ in 0..16 {
            let nodes: Vec<_> = (0..96)
                .map(|id| {
                    let (id, mut reach) = node(id, f64::from(id) * 1000.0, 0.0);
                    reach.block_reads = area(1.0..70.0);
                    reach.block_writes = (id % 3 == 0).then(|| area(8.0..150.0));
                    (id, reach)
                })
                .collect();
            let graph = plan(&nodes, &[], &[], &[]).ok_or("too much work")?;
            let changes_read_blocks = |a: usize, b: usize| {
                let changed = nodes[a].1.block_writes;
                changed.is_some_and(|area| overlaps(&area, &nodes[b].1.block_reads))
            };
            for first in 0..nodes.len() {
                for then in first + 1..nodes.len() {
                    assert!(
                        graph.is_ordered(first, then)
                            || !changes_read_blocks(first, then)
                                && !changes_read_blocks(then, first),
                        "{first} and {then}"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn exactly_the_entities_that_affect_each_other_wait() -> Result<(), &'static str> {
        let mut random = StdRng::seed_from_u64(42);
        for _ in 0..32 {
            let nodes = random_reaches(&mut random);
            let idle: Vec<_> = (100..104).map(|id| idle(id, bounds(&mut random))).collect();
            let players: Vec<_> = (200..203).map(|id| (id, bounds(&mut random))).collect();
            let graph = plan(&nodes, &idle, &players, &[]).ok_or("too much work")?;
            let touched: Vec<_> = (0..nodes.len())
                .map(|node| touched(&nodes, &idle, &players, node))
                .collect();
            let common = |a: &[i32], b: &[i32]| a.iter().any(|id| b.contains(id));
            let changes_read_blocks = |a: usize, b: usize| {
                nodes[a]
                    .1
                    .block_writes
                    .is_some_and(|area| overlaps(&area, &nodes[b].1.block_reads))
            };
            for first in 0..nodes.len() {
                for then in first + 1..nodes.len() {
                    let ([changes, pushes, reads], [later_changes, later_pushes, later_reads]) =
                        (&touched[first], &touched[then]);
                    let conflict = [later_changes, later_pushes, later_reads]
                        .iter()
                        .any(|later| common(changes, later))
                        || common(pushes, later_changes)
                        || common(pushes, later_pushes)
                        || common(reads, later_changes)
                        || changes_read_blocks(first, then)
                        || changes_read_blocks(then, first);
                    if conflict {
                        assert!(graph.is_ordered(first, then), "{first} and {then}");
                    } else {
                        assert!(
                            !graph.waiting_for(first).contains(&(then as u32)),
                            "{then} waits for {first} without a reason"
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn every_entity_ticks_once_after_all_it_waits_for() -> Result<(), &'static str> {
        let mut random = StdRng::seed_from_u64(7);
        let nodes = random_reaches(&mut random);
        let graph = plan(&nodes, &[], &[], &[]).ok_or("too much work")?;
        let pairs = pairs(&graph);
        assert!(!pairs.is_empty());
        for _ in 0..64 {
            let ticked: Vec<_> = nodes.iter().map(|_| AtomicBool::new(false)).collect();
            let ticks = AtomicUsize::new(0);
            let postponed = graph.run(&|| (), &|node| {
                assert!(
                    pairs
                        .iter()
                        .filter(|(_, then)| *then == node)
                        .all(|(first, _)| ticked[*first].load(Relaxed))
                );
                postpone(|| {});
                std::thread::yield_now();
                assert!(!ticked[node].swap(true, Relaxed));
                ticks.fetch_add(1, Relaxed);
            });
            assert_eq!(ticks.into_inner(), nodes.len());
            let postponed_by: Vec<_> = postponed.iter().map(|(node, _)| *node).collect();
            assert_eq!(postponed_by, (0..nodes.len()).collect::<Vec<_>>());
        }
        Ok(())
    }

    #[test]
    fn only_entities_in_reach_wait_for_each_other() {
        let nodes = [
            node(10, 0.0, 0.5),
            node(11, 100.0, 0.5),
            node(12, 1.5, 0.5),
            node(13, 200.0, 0.5),
        ];
        assert_eq!(in_order(&nodes, &[], &[]), [(0, 2)]);
    }

    #[test]
    fn one_sided_reach_orders_both_entities() {
        let nodes = [node(10, 0.0, 30.0), node(11, 25.0, 0.0)];
        assert_eq!(in_order(&nodes, &[], &[]), [(0, 1)]);
        let nodes = [node(10, 25.0, 0.0), node(11, 0.0, 30.0)];
        assert_eq!(in_order(&nodes, &[], &[]), [(0, 1)]);
    }

    #[test]
    fn readers_only_wait_for_changes() {
        let mut nodes = [0, 1, 2, 3].map(|id| node(id, f64::from(id) * 50.0, 0.0));
        for reader in [0, 1, 3] {
            nodes[reader].1.watched.push(40);
        }
        assert_eq!(in_order(&nodes, &[], &[]), []);
        nodes[2].1.links.push(40);
        assert_eq!(
            in_order(&nodes, &[], &[]),
            [(0, 2), (0, 3), (1, 2), (1, 3), (2, 3)]
        );
    }

    #[test]
    fn looking_at_somebody_does_not_wait_for_a_push() {
        let mut nodes = [0, 1, 2, 3].map(|id| node(id, f64::from(id) * 50.0, 0.0));
        for pusher in [0, 2] {
            nodes[pusher].1.entities = cube(150.0, 1.0);
            nodes[pusher].1.only_pushes = true;
        }
        nodes[1].1.watched.push(3);
        assert_eq!(in_order(&nodes, &[], &[]), [(0, 2), (0, 3), (1, 3), (2, 3)]);
    }

    #[test]
    fn cells_covered_by_a_large_reach_still_respect_height() {
        let mut low = node(10, 0.0, 0.0);
        low.1.body = BoundingBox::new(Vector3::new(1.0, 0.0, 1.0), Vector3::new(2.0, 1.0, 2.0));
        let mut wide = node(11, 40.0, 0.0);
        wide.1.entities = BoundingBox::new(
            Vector3::new(-64.0, 60.0, -64.0),
            Vector3::new(64.0, 70.0, 64.0),
        );
        assert_eq!(in_order(&[low, wide], &[], &[]), []);
    }

    #[test]
    fn changing_the_same_idle_entity_player_or_link_needs_an_order() {
        let nodes = [node(10, 0.0, 1.0), node(11, 4.0, 1.0)];
        let between = cube(2.0, 1.0);
        assert_eq!(in_order(&nodes, &[], &[]), []);
        assert_eq!(in_order(&nodes, &[idle(20, between)], &[]), [(0, 1)]);
        assert_eq!(in_order(&nodes, &[], &[(30, between)]), [(0, 1)]);
        let mut linked = nodes;
        linked[0].1.links.push(40);
        linked[1].1.links.push(40);
        assert_eq!(in_order(&linked, &[], &[]), [(0, 1)]);
    }

    #[test]
    fn block_changes_order_entities_reading_those_blocks() {
        let mut nodes = [node(10, 0.0, 0.0), node(11, 30.0, 0.0)];
        assert_eq!(in_order(&nodes, &[], &[]), []);
        nodes[0].1.block_writes = Some(nodes[0].1.body.expand_all(17.0));
        nodes[1].1.block_reads = nodes[1].1.body.expand_all(10.0);
        assert_eq!(in_order(&nodes, &[], &[]), []);
        nodes[1].1.block_reads = nodes[1].1.body.expand_all(15.0);
        assert_eq!(in_order(&nodes, &[], &[]), [(0, 1)]);
    }

    #[test]
    fn a_global_entity_serializes_the_tick() {
        let mut nodes = [node(10, 0.0, 0.0), node(11, 300.0, 0.0)];
        nodes[1].1.global = true;
        assert!(plan(&nodes, &[], &[], &[]).is_none());
    }

    #[test]
    fn passive_block_writes_order_attackers_and_remote_readers() -> Result<(), &'static str> {
        let nodes = [
            node(10, 1.0, 1.0),
            node(11, 100.0, 0.0),
            node(12, 500.0, 0.0),
            node(13, 900.0, 1.0),
        ];
        let idle = [idle(20, cube(0.0, 1.0)), idle(21, cube(901.0, 1.0))];
        let writes = [(20, cube(100.0, 2.0)), (21, cube(102.0, 1.0))].map(|(id, blocks)| {
            (
                id,
                PassiveBlockWrites {
                    blocks,
                    notification_radius: 0.0,
                },
            )
        });
        assert_eq!(in_order(&nodes, &idle, &[]), []);
        let graph = plan(&nodes, &idle, &[], &writes).ok_or("ordinary writes exceed the budget")?;
        assert_eq!(pairs(&graph), [(0, 1), (0, 3), (1, 3)]);
        Ok(())
    }

    #[test]
    fn oversized_and_nonfinite_bounds_request_serial_ticking() {
        let plans = |nodes: &Reaches| plan(nodes, &[], &[], &[]).is_some();
        for bound in [1.0e20, f64::INFINITY, f64::NAN] {
            let mut nodes = [node(0, 0.0, 0.0), node(1, 20.0, 0.0)];
            nodes[0].1.entities = nodes[0].1.entities.expand(bound, 0.0, bound);
            assert!(!plans(&nodes));
            nodes[0].1.entities = nodes[0].1.body;
            nodes[0].1.block_reads = nodes[0].1.body.expand(bound, 0.0, bound);
            nodes[1].1.block_writes = Some(nodes[1].1.body);
            assert!(!plans(&nodes));
        }
        let nodes: Vec<_> = (0..2000)
            .map(|id| node(id, f64::from(id) * 4.0, 0.5))
            .collect();
        assert!(plans(&nodes));
    }
}
