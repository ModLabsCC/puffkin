//! Places schematics in worlds, a few sections per tick.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use puffkin_core::{
    entity::r#type::{load_entity_from_nbt, self_and_passengers},
    world::{World, bulk_edit::ChangedChunks},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use rustc_hash::{FxHashMap, FxHashSet};
use uuid::Uuid;

use crate::{
    placement::{PlacedBlocks, Placement},
    schematic::{Schematic, TickTarget},
};

/// Ticks to wait for the chunks.
const PATIENCE: u32 = 2400;

/// What a paste replaced and added.
pub struct Undo {
    pub name: String,
    world: Arc<World>,
    /// The blocks from before, with the lowest corner at `origin`.
    before: Schematic,
    origin: Vector3<i32>,
    entities: Vec<Uuid>,
}

#[derive(Default)]
pub struct Counts {
    pub blocks: usize,
    pub block_entities: usize,
    pub entities: usize,
}

pub enum Progress {
    Working,
    /// The chunks did not load.
    GaveUp,
    Done,
}

pub struct Paste {
    pub world: Arc<World>,
    blocks: PlacedBlocks,
    /// Those that are not done yet, the next one last.
    sections: Vec<Vector3<i32>>,
    /// They stay loaded until everything is done.
    held: Vec<Vector2<i32>>,
    is_loaded: bool,
    waited: u32,
    pub counts: Counts,
    pub undo: Undo,
    /// Entities of the paste that this one takes back.
    removes: Vec<Uuid>,
}

impl Paste {
    pub fn new(name: String, world: Arc<World>, blocks: PlacedBlocks) -> Self {
        let mut sections: Vec<_> = blocks.schematic.sections().collect();
        // One chunk after the other, so that each is sent as few times as possible.
        sections.sort_unstable_by_key(|section| (section.x, section.z, section.y));
        let held: Vec<_> = blocks.chunks().into_iter().collect();
        for chunk in &held {
            world.hold_chunk(*chunk);
        }
        let origin = blocks.placement.origin;
        let size = blocks.placement.size(blocks.schematic.size);
        Self {
            undo: Undo {
                name,
                world: world.clone(),
                before: Schematic::new(size),
                origin,
                entities: Vec::new(),
            },
            world,
            blocks,
            sections,
            held,
            is_loaded: false,
            waited: 0,
            counts: Counts::default(),
            removes: Vec::new(),
        }
    }

    /// Takes back another paste.
    pub fn undo(undo: Undo) -> Self {
        let placement = Placement {
            origin: undo.origin,
            ..Placement::default()
        };
        let blocks = PlacedBlocks::new(Arc::new(undo.before), placement, true);
        Self {
            removes: undo.entities,
            ..Self::new(undo.name, undo.world, blocks)
        }
    }

    /// Works until the deadline, but at least a bit.
    pub fn run(&mut self, changes: &mut ChangedChunks, deadline: Instant) -> Progress {
        if !self.is_loaded {
            let level = &self.world.level;
            self.is_loaded = self.held.iter().all(|chunk| level.is_chunk_loaded(chunk));
            if !self.is_loaded {
                self.waited += 1;
                if self.waited < PATIENCE {
                    return Progress::Working;
                }
                self.release();
                return Progress::GaveUp;
            }
        }
        while let Some(section) = self.sections.pop() {
            self.place_section(section, changes);
            if Instant::now() >= deadline {
                return Progress::Working;
            }
        }
        // All in the same tick, so that no part of a machine starts before the rest is there.
        self.place_block_entities();
        self.place_ticks();
        self.place_entities();
        self.release();
        Progress::Done
    }

    fn release(&mut self) {
        for chunk in self.held.drain(..) {
            self.world.release_chunk(chunk);
        }
    }

    fn place_section(&mut self, section: Vector3<i32>, changes: &mut ChangedChunks) {
        let mut chunks: FxHashMap<Vector2<i32>, Vec<_>> = FxHashMap::default();
        for (position, state) in self.blocks.blocks(section) {
            chunks
                .entry(position.chunk_position())
                .or_default()
                .push((position, state));
        }
        for (chunk, blocks) in chunks {
            self.save(chunk, blocks.iter().map(|(position, _)| *position));
            if let Some(edit) = self.world.set_chunk_blocks(chunk, blocks) {
                self.counts.blocks += edit.blocks;
                if edit.blocks > 0 {
                    changes.add(&self.world, chunk, edit);
                }
            }
        }
    }

    /// Remembers what is at these positions.
    fn save(&mut self, chunk: Vector2<i32>, positions: impl Iterator<Item = BlockPos>) {
        let Some(chunk) = self.world.level.read_chunk_sync(&chunk, Arc::clone) else {
            return;
        };
        for position in positions {
            let Vector3 { x, y, z } = position.0;
            let state = chunk
                .section
                .get_block_absolute_y((x & 15) as usize, y, (z & 15) as usize);
            let Some(state) = state else {
                continue;
            };
            let offset = BlockPos(position.0 - self.undo.origin);
            self.undo.before.set_block(offset, state);
            if state.to_block().has_block_entity()
                && let Some(block_entity) = self.world.get_block_entity(&position)
            {
                let mut nbt = NbtCompound::new();
                block_entity.write_internal(&mut nbt);
                self.undo.before.block_entities.push((offset, nbt));
            }
        }
    }

    fn place_block_entities(&mut self) {
        for (position, nbt) in &self.blocks.schematic.block_entities {
            let position = self.blocks.position(*position);
            if self.world.load_block_entity_nbt(position, nbt).is_some() {
                self.counts.block_entities += 1;
            }
        }
    }

    fn place_ticks(&self) {
        let mut ticks: Vec<_> = self.blocks.schematic.ticks.iter().collect();
        ticks.sort_by_key(|tick| tick.order);
        for tick in ticks {
            let position = self.blocks.position(tick.position);
            match tick.target {
                TickTarget::Block(block) => {
                    if self.world.get_block(&position) == block {
                        self.world
                            .schedule_block_tick(block, position, tick.delay, tick.priority);
                    }
                }
                TickTarget::Fluid(fluid) => {
                    self.world
                        .schedule_fluid_tick(fluid, position, tick.delay, tick.priority);
                }
            }
        }
    }

    fn place_entities(&mut self) {
        for uuid in self.removes.drain(..) {
            if let Some(entity) = self.world.get_entity_by_uuid(uuid) {
                self.world.remove_entity(entity.as_ref());
            }
        }
        let size = self.blocks.schematic.size;
        for (position, nbt) in &self.blocks.schematic.entities {
            let placement = &self.blocks.placement;
            let position = placement.entity_position(size, *position);
            if !World::is_valid(BlockPos::floored_v(position)) {
                continue;
            }
            let mut nbt = nbt.clone();
            placement.place_entity(&mut nbt, position);
            let Some(entity) = load_entity_from_nbt(&nbt, position, &self.world) else {
                continue;
            };
            for entity in self_and_passengers(&entity) {
                let uuid = entity.get_entity().entity_uuid;
                if !self.world.spawn_entity(entity) {
                    break;
                }
                self.counts.entities += 1;
                self.undo.entities.push(uuid);
            }
        }
    }
}

/// The pastes of all worlds and the chunks they changed.
pub struct Queue<T> {
    /// One after the other. The value belongs to whoever started it.
    pastes: Vec<(Paste, T)>,
    changes: FxHashMap<Uuid, (Arc<World>, ChangedChunks)>,
}

/// Time for pastes in one tick, so that large ones don't stop the server.
const PASTE_TIME: Duration = Duration::from_millis(25);
/// Additional time for the light of a world.
const LIGHT_TIME: Duration = Duration::from_millis(10);

/// What one tick did.
pub struct Tick<T> {
    /// A paste that is over, and whether it succeeded.
    pub finished: Option<(Paste, T, bool)>,
    /// The chunks that clients get again.
    pub resent: FxHashSet<Vector2<i32>>,
}

impl<T> Queue<T> {
    pub fn new() -> Self {
        Self {
            pastes: Vec::new(),
            changes: FxHashMap::default(),
        }
    }

    pub fn add(&mut self, paste: Paste, owner: T) {
        self.pastes.push((paste, owner));
    }

    /// Continues with the oldest paste.
    pub fn tick(&mut self) -> Tick<T> {
        let mut finished = None;
        let mut resent = FxHashSet::default();
        if let Some((paste, _)) = self.pastes.first_mut() {
            let world = paste.world.clone();
            let (_, changes) = self
                .changes
                .entry(world.uuid)
                .or_insert_with(|| (world, ChangedChunks::default()));
            let succeeded = match paste.run(changes, Instant::now() + PASTE_TIME) {
                Progress::Working => None,
                Progress::GaveUp => Some(false),
                Progress::Done => Some(true),
            };
            if let Some(succeeded) = succeeded {
                let (paste, owner) = self.pastes.remove(0);
                finished = Some((paste, owner, succeeded));
            }
        }
        for (world, changes) in self.changes.values_mut() {
            let lit = changes.is_dark() && world.finish_light(LIGHT_TIME);
            resent.extend(changes.waiting_chunks());
            changes.send(world, lit, usize::MAX);
        }
        self.changes.retain(|_, (_, changes)| !changes.is_empty());
        Tick { finished, resent }
    }

    pub fn is_empty(&self) -> bool {
        self.pastes.is_empty() && self.changes.is_empty()
    }
}
