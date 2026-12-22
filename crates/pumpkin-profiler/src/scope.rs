//! Marks which world and tick phase a thread is working for.

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};

use crate::alloc;
use crate::clock::now_ns;
use crate::cost::CostTable;
use crate::os;

/// A part of the tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    None,
    /// Datapack tick functions, plugin loaders and other work outside a world.
    Server,
    Packets,
    /// Active chunks, time, weather and raids.
    Environment,
    Lighting,
    /// Scheduled block and fluid ticks and block events.
    ScheduledTicks,
    RandomTicks,
    Spawning,
    Players,
    Entities,
    EntityTracking,
    BlockEntities,
    ChunkSending,
}

impl Phase {
    pub const COUNT: usize = 13;
    pub const ALL: [Self; Self::COUNT] = [
        Self::None,
        Self::Server,
        Self::Packets,
        Self::Environment,
        Self::Lighting,
        Self::ScheduledTicks,
        Self::RandomTicks,
        Self::Spawning,
        Self::Players,
        Self::Entities,
        Self::EntityTracking,
        Self::BlockEntities,
        Self::ChunkSending,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "outside tick phases",
            Self::Server => "server",
            Self::Packets => "packets",
            Self::Environment => "environment",
            Self::Lighting => "lighting",
            Self::ScheduledTicks => "scheduled ticks",
            Self::RandomTicks => "random ticks",
            Self::Spawning => "mob spawning",
            Self::Players => "players",
            Self::Entities => "entities",
            Self::EntityTracking => "entity tracking",
            Self::BlockEntities => "block entities",
            Self::ChunkSending => "chunk sending",
        }
    }
}

const MAX_WORLDS: usize = 64;

/// A world in the profiler's tables. Zero stands for "no world".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorldId(u8);

static WORLDS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PHASE_NANOS: [[AtomicU64; Phase::COUNT]; MAX_WORLDS] =
    [const { [const { AtomicU64::new(0) }; Phase::COUNT] }; MAX_WORLDS];

impl WorldId {
    pub const NONE: Self = Self(0);

    /// Returns the id for `name`. Worlds past the table's end share [`Self::NONE`].
    #[must_use]
    pub fn register(name: &str) -> Self {
        let mut worlds = WORLDS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(index) = worlds.iter().position(|world| world == name) {
            return Self(index as u8 + 1);
        }
        if worlds.len() + 1 >= MAX_WORLDS {
            return Self::NONE;
        }
        worlds.push(name.to_owned());
        Self(worlds.len() as u8)
    }

    #[must_use]
    pub fn name(self) -> String {
        if self == Self::NONE {
            return "server".to_owned();
        }
        WORLDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(self.0 as usize - 1)
            .cloned()
            .unwrap_or_default()
    }

    /// Every registered world, after the "no world" entry.
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        let count = WORLDS.lock().unwrap_or_else(PoisonError::into_inner).len();
        (0..=count as u8).map(Self)
    }
}

/// The world and phase a thread works for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Tag(u32);

impl Tag {
    #[must_use]
    pub const fn new(world: WorldId, phase: Phase) -> Self {
        Self((world.0 as u32) << 8 | phase as u32)
    }

    /// The tag of the calling thread. Capture it before a parallel iterator and
    /// [`enter`](Self::enter) it in the closure, because any worker can run the closure.
    #[must_use]
    pub fn current() -> Self {
        SLOT.try_with(|slot| Self(slot.0.tag.load(Relaxed)))
            .unwrap_or_default()
    }

    /// Marks the calling thread until the guard drops.
    #[must_use]
    pub fn enter(self) -> Scope {
        let previous = SLOT
            .try_with(|slot| {
                let previous = slot.0.tag.load(Relaxed);
                slot.0.tag.store(self.0, Relaxed);
                previous
            })
            .unwrap_or_default();
        Scope {
            previous,
            not_send: PhantomData,
        }
    }

    #[must_use]
    pub const fn world(self) -> WorldId {
        WorldId((self.0 >> 8) as u8)
    }

    #[must_use]
    pub fn phase(self) -> Phase {
        Phase::ALL
            .get((self.0 & 0xFF) as usize)
            .copied()
            .unwrap_or(Phase::None)
    }

    pub(crate) const fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Restores the previous tag when dropped.
pub struct Scope {
    previous: u32,
    not_send: PhantomData<*const ()>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        let _ = SLOT.try_with(|slot| slot.0.tag.store(self.previous, Relaxed));
    }
}

/// A [`Scope`] that also adds its wall time to the phase totals.
pub struct Timer {
    tag: Tag,
    started_ns: u64,
    _scope: Scope,
}

/// Marks and times a phase. Use it on the thread that drives the world tick.
#[must_use]
pub fn time(world: WorldId, phase: Phase) -> Timer {
    let tag = Tag::new(world, phase);
    Timer {
        tag,
        started_ns: now_ns(),
        _scope: tag.enter(),
    }
}

impl Timer {
    /// Ends the current phase and starts another one in the same world.
    pub fn switch(&mut self, phase: Phase) {
        self.finish_phase();
        self.tag = Tag::new(self.tag.world(), phase);
        with_slot(|slot| slot.tag.store(self.tag.0, Relaxed));
    }

    fn finish_phase(&mut self) {
        let now = now_ns();
        PHASE_NANOS[self.tag.world().0 as usize][self.tag.phase() as usize]
            .fetch_add(now.saturating_sub(self.started_ns), Relaxed);
        self.started_ns = now;
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.finish_phase();
    }
}

/// Wall time per world and phase since the process started.
#[derive(Clone, Debug, Default)]
pub struct PhaseTotals(Vec<[u64; Phase::COUNT]>);

impl PhaseTotals {
    #[must_use]
    pub fn now() -> Self {
        Self(
            WorldId::all()
                .map(|world| {
                    std::array::from_fn(|phase| PHASE_NANOS[world.0 as usize][phase].load(Relaxed))
                })
                .collect(),
        )
    }

    /// Non-zero `(world, phase, nanoseconds)` entries added since `earlier`.
    pub fn since(&self, earlier: &Self) -> impl Iterator<Item = (WorldId, Phase, u64)> {
        self.0.iter().enumerate().flat_map(move |(world, phases)| {
            let before = earlier.0.get(world);
            Phase::ALL.into_iter().filter_map(move |phase| {
                let index = phase as usize;
                let nanos = phases[index] - before.map_or(0, |before| before[index]);
                (nanos > 0).then_some((WorldId(world as u8), phase, nanos))
            })
        })
    }
}

/// What other threads can see of a marked thread.
pub struct ThreadSlot {
    #[allow(dead_code, reason = "only the sampler needs it")]
    pub(crate) thread: u64,
    tag: AtomicU32,
    alive: AtomicBool,
    pub(crate) costs: Mutex<CostTable>,
}

impl ThreadSlot {
    #[allow(dead_code, reason = "only the sampler needs it")]
    pub(crate) fn tag(&self) -> Tag {
        Tag(self.tag.load(Relaxed))
    }
}

struct SlotHandle(Arc<ThreadSlot>);

impl Drop for SlotHandle {
    fn drop(&mut self) {
        self.0.alive.store(false, Relaxed);
    }
}

static SLOTS: Mutex<Vec<Arc<ThreadSlot>>> = Mutex::new(Vec::new());

thread_local! {
    // Recording an allocation reads the tag, which would come back here with `SLOTS` locked.
    static SLOT: SlotHandle = alloc::without_recording(|| {
        let slot = Arc::new(ThreadSlot {
            thread: os::current_thread(),
            tag: AtomicU32::new(0),
            alive: AtomicBool::new(true),
            costs: Mutex::default(),
        });
        let mut slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|slot| slot.alive.load(Relaxed));
        slots.push(slot.clone());
        SlotHandle(slot)
    });
}

pub(crate) fn slots() -> Vec<Arc<ThreadSlot>> {
    SLOTS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub(crate) fn with_slot(action: impl FnOnce(&ThreadSlot)) {
    let _ = SLOT.try_with(|slot| action(&slot.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_scopes_restore_the_outer_tag() {
        let world = WorldId::register("nested");
        let outer = Tag::new(world, Phase::Entities);
        let _outer = outer.enter();
        // A worker that waits for its own job can pick up another world's.
        let other = Tag::new(WorldId::register("other"), Phase::Players);
        let inner = other.enter();
        assert_eq!(Tag::current(), other);
        drop(inner);
        assert_eq!(Tag::current(), outer);
        assert_eq!(Tag::current().world().name(), "nested");
        assert_eq!(Tag::current().phase(), Phase::Entities);
    }

    #[test]
    fn timers_add_to_their_own_phase() {
        let world = WorldId::register("timed");
        let before = PhaseTotals::now();
        let mut timer = time(world, Phase::Lighting);
        std::thread::sleep(std::time::Duration::from_millis(5));
        timer.switch(Phase::Players);
        assert_eq!(Tag::current(), Tag::new(world, Phase::Players));
        drop(timer);
        assert_eq!(Tag::current(), Tag::default());
        let after = PhaseTotals::now();
        let entries: Vec<_> = after
            .since(&before)
            .filter(|(id, ..)| *id == world)
            .collect();
        assert_eq!(entries[0].1, Phase::Lighting);
        assert!(entries[0].2 >= 5_000_000);
        assert!(entries[1..].iter().all(|(.., nanos)| *nanos < 5_000_000));
    }
}
