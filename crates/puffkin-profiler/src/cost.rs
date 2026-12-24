//! Time per entity type, block type and chunk while a capture runs.

use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rustc_hash::FxHashMap;

use crate::clock::now_ns;
use crate::scope::{self, Tag, WorldId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CostKind {
    Entity,
    BlockEntity,
    ScheduledBlock,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    pub count: u64,
    pub nanos: u64,
}

impl Cost {
    const fn add(&mut self, other: Self) {
        self.count += other.count;
        self.nanos += other.nanos;
    }
}

#[derive(Default)]
pub struct CostTable {
    pub types: FxHashMap<(CostKind, &'static str), Cost>,
    pub chunks: FxHashMap<(WorldId, i32, i32), Cost>,
}

impl CostTable {
    fn merge(&mut self, other: Self) {
        for (key, cost) in other.types {
            self.types.entry(key).or_default().add(cost);
        }
        for (key, cost) in other.chunks {
            self.chunks.entry(key).or_default().add(cost);
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Runs `tick` and, during a capture, charges its time to `name` and the chunk.
pub fn measure(
    kind: CostKind,
    name: &'static str,
    chunk: impl FnOnce() -> (i32, i32),
    tick: impl FnOnce(),
) {
    if !ENABLED.load(Relaxed) {
        tick();
        return;
    }
    let (chunk_x, chunk_z) = chunk();
    let started = now_ns();
    tick();
    let cost = Cost {
        count: 1,
        nanos: now_ns().saturating_sub(started),
    };
    let world = Tag::current().world();
    scope::with_slot(|slot| {
        let mut table = slot.costs.lock().unwrap_or_else(PoisonError::into_inner);
        table.types.entry((kind, name)).or_default().add(cost);
        table
            .chunks
            .entry((world, chunk_x, chunk_z))
            .or_default()
            .add(cost);
    });
}

pub(crate) fn start() {
    drop(take());
    ENABLED.store(true, Relaxed);
}

pub(crate) fn stop() -> CostTable {
    ENABLED.store(false, Relaxed);
    take()
}

fn take() -> CostTable {
    let mut merged = CostTable::default();
    for slot in scope::slots() {
        let table = std::mem::take(&mut *slot.costs.lock().unwrap_or_else(PoisonError::into_inner));
        merged.merge(table);
    }
    merged
}
