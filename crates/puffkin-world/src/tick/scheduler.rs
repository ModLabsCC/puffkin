//! Scheduled block and fluid ticks, like vanilla `LevelTicks` and `LevelChunkTicks`.
//! Diagram: `scheduler.svg` next to this file.
//!
//! # What is a scheduled tick?
//! A block or fluid asks to be called again after some ticks: "run my
//! `on_scheduled_tick` in 2 ticks". Repeaters, observers, torches, falling sand and
//! flowing water all work this way. Redstone timing depends on *when* and *in which
//! order* these ticks run, so this module copies vanilla's rules exactly.
//!
//! # Terms
//! - `now`: the current level tick, counted by `Level::tick_clock`. It grows by one
//!   every game tick.
//! - `delay`: how many ticks to wait, given by the caller (repeater: 2 per step).
//! - `trigger_tick`: `now + delay`, the absolute tick the tick is due at. Storing the
//!   absolute tick instead of a countdown means nothing has to be decremented each tick.
//! - `priority` ([`TickPriority`](super::TickPriority)): ties between ticks due at the
//!   same tick. Lower runs first. A repeater pointing into a diode that faces another
//!   way uses `ExtremelyHigh`, for example.
//! - `sub_tick_order`: the order ticks were scheduled in, one counter per level. It ties
//!   ticks that have the same trigger tick and priority: first scheduled, first run.
//! - Redstone clock: a second `now`, counted by `Level::redstone_clock`. In optimized
//!   redstone mode, the ticks of some blocks count on it, see `Level::set_tick_speeds`. It
//!   grows with the level tick, and by one more for every extra redstone step
//!   (`World::run_extra_redstone_steps` in puffkin-core).
//! - Overdue tick: `trigger_tick < now`. This happens when the chunk stopped ticking for
//!   a while. The tick runs as soon as the chunk ticks again.
//! - Ticking chunk: vanilla `tickCheck`. The chunk is in block ticking range (an entity
//!   ticking chunk from `active_chunks` or the ring around them) and its entities are live.
//!   Entities loaded or unloaded meanwhile count from the start of the next tick on
//!   (`Level::queue_entity_tick_update`), so the block and fluid phases agree, like vanilla.
//!
//! # Main parts
//! - [`ChunkTickScheduler`]: the ticks of one chunk. Every chunk has two, one for blocks
//!   and one for fluids. Inside one mutex it holds:
//!   - `game` and `redstone`: the ticks of each clock, sorted by `(trigger_tick, priority,
//!     sub_tick_order)`. Ticks with the same first two are in one bucket, where a new tick
//!     goes to the end. Next to it `now`, the last tick of that clock this chunk has seen,
//!     used to turn `trigger_tick` back into a delay when saving.
//!   - `queued_ticks`: a [`TickSet`] of position and type. Scheduling the same block twice
//!     keeps only the first tick, like vanilla.
//!   - `pending`: ticks loaded from disk. They don't have a `trigger_tick` yet and wait
//!     here until the chunk comes into block ticking range.
//! - `Level::scheduled_chunks`: the chunks that may have ticks. Each tick only visits
//!   these, not every loaded chunk.
//! - `TickData`: reused buffers holding the ticks due in the current tick.
//!
//! # Important functions
//! - `Level::schedule_block_tick` / `schedule_fluid_tick`: the entry point for blocks.
//!   Takes the next `sub_tick_order`, registers the chunk in `scheduled_chunks` and
//!   calls [`ChunkTickScheduler::schedule_tick`].
//! - `Level::is_block_tick_scheduled` ([`ChunkTickScheduler::is_scheduled`]): "do I
//!   already have a tick waiting?". Observers use it, for example.
//! - `drain_due` takes due ticks until another chunk goes first or the budget runs out.
//! - [`ChunkTickScheduler::start_ticking`]: unpacks `pending` for a chunk in range whose
//!   entities aren't live yet, so its ticks count down but don't run.
//! - [`ChunkTickScheduler::advance_clock`]: only moves `now` for a chunk out of range, so
//!   its saved delays stay correct.
//! - [`ChunkTickScheduler::to_vec`]: the ticks to write to disk.
//! - `Level::get_tick_data`: collects the due block ticks of the level, in vanilla order.
//! - `Level::collect_fluid_ticks`: the same for fluid ticks, once the block ticks ran.
//! - `Level::collect_redstone_ticks`: the block ticks of an extra redstone step.
//! - `World::tick_chunks` (puffkin-core): runs them.
//!
//! # One game tick, step by step (`Level::get_tick_data`)
//! 1. `now` goes up by one, for both clocks.
//! 2. Every chunk in `scheduled_chunks` is visited, sorted by position so the result is
//!    the same every run:
//!    - Chunk is ticking: `due_head` first moves `pending` ticks into the queues. They
//!      get negative `sub_tick_order`s, so they run before ticks scheduled later. Then
//!      it reports the first due tick without removing it.
//!    - Chunk is in range, but its entities aren't live yet: `start_ticking` unpacks
//!      `pending`, so the wait counts as delay, like vanilla `startTickingChunk`.
//!    - Chunk is out of range: `advance_clock` only. Its ticks wait and become overdue.
//! 3. `ChunkTickMerge` combines the ticks of all chunks like vanilla `drainContainers`.
//!    Each chunk keeps its own order: of both queues, the tick that is overdue for longer goes
//!    first. As long as the clocks run at the same speed, that is the order of one queue. The
//!    chunks take turns by
//!    `(priority, sub_tick_order)` of their next tick. After 65,536 ticks the rest stay queued.
//! 4. `World::tick_chunks` runs the block ticks one at a time (never in parallel; that
//!    would break redstone timing). Then `Level::collect_fluid_ticks` does steps 2 and 3
//!    for the fluid queues, and the fluid ticks run the same way. Collecting them only
//!    now keeps waiting fluid ticks scheduled during the block ticks, like vanilla.
//!    Chunks without ticks left are removed from `scheduled_chunks`.
//!    - A tick is skipped when the block or fluid at its position is no longer the one
//!      that scheduled it.
//!    - `will_block_tick_this_tick` answers "is my tick still coming later in this
//!      game tick?". Repeaters, comparators and torches use it.
//!    - Ticks that run can schedule new ones. Those land in the queue and run in a later
//!      game tick, never in the same one.
//!
//! # Saving and loading
//! - Saving ([`ChunkTickScheduler::to_vec`]): `pending` ticks first, then the queues in
//!   `sub_tick_order` order, each with `t = trigger_tick - now`. `t` is negative for an
//!   overdue tick, exactly like vanilla's saved `t`.
//! - Loading: the ticks go to `pending` with their delay frozen. The chunk is registered
//!   in `scheduled_chunks`. The ticks get their `trigger_tick` when the chunk first
//!   comes into block ticking range (vanilla `unpack`), so time spent unloaded or out of
//!   range doesn't count. Ticks scheduled later count down from the start, as in vanilla.
//! - Saved ticks outside the chunk are dropped (vanilla `filterTickListForChunk`).
//! - Running, skipping or waiting on ticks does not mark the chunk dirty. Like vanilla
//!   (`LevelChunkTicks` never calls `markUnsaved`), the ticks are only written when
//!   something else marks the chunk unsaved, usually the block change a tick makes.
//!   Persistent ticks (`schedule_persistent_block_tick`) are a Puffkin addition that
//!   marks the chunk dirty when scheduled.
//!
//! # Locks
//! - Always lock in this order: a `loaded_chunks` shard, then `scheduled_chunks`, then
//!   a scheduler. Any other order can deadlock.
//! - The ticks and `now` share one mutex, so a save running on another thread sees both
//!   from the same moment.

use std::{
    cmp::Reverse,
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
};

use puffkin_util::math::position::BlockPos;

use crate::tick::{
    MAX_SCHEDULED_TICKS_PER_TICK, OrderedTick, ScheduledTick, TickPriority, set::TickSet,
};

/// What the delay of a tick counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickClock {
    Game,
    Redstone,
}

/// The clocks that go on in a step, with the tick they are at.
#[derive(Clone, Copy)]
pub struct Clocks {
    pub game: Option<i64>,
    pub redstone: Option<i64>,
}

impl Clocks {
    #[must_use]
    pub const fn game(now: i64) -> Self {
        Self {
            game: Some(now),
            redstone: None,
        }
    }
}

/// Scheduled ticks of one chunk, like vanilla `LevelChunkTicks`. See the module docs for the
/// whole flow. Buffers keep their capacity until the chunk has no ticks left.
pub struct ChunkTickScheduler<T> {
    inner: Mutex<ChunkTickSchedulerInner<T>>,
}

/// The ticks that run at the same tick with the same priority, in the order they run in.
struct Bucket<T> {
    trigger_tick: i64,
    priority: TickPriority,
    ticks: VecDeque<BucketTick<T>>,
}

struct BucketTick<T> {
    sub_tick_order: i64,
    position: BlockPos,
    value: T,
}

/// The ticks that count on one clock.
struct ClockQueue<T> {
    /// Never empty ones. The next to run is the last.
    buckets: Vec<Bucket<T>>,
    /// The memory of buckets that ran.
    spare: Vec<VecDeque<BucketTick<T>>>,
    /// Tick of the last schedule or step, used to save delays. Under the same lock as the
    /// ticks, so a save sees both from the same moment.
    now: i64,
}

impl<T> Default for ClockQueue<T> {
    fn default() -> Self {
        Self {
            buckets: Vec::new(),
            spare: Vec::new(),
            now: 0,
        }
    }
}

impl<T: Copy> ClockQueue<T> {
    fn push(&mut self, tick: &ScheduledTick<T>, now: i64, sub_tick_order: i64) {
        let trigger_tick = now + i64::from(tick.delay);
        let index = match self
            .buckets
            .binary_search_by_key(&Reverse((trigger_tick, tick.priority)), |bucket| {
                Reverse((bucket.trigger_tick, bucket.priority))
            }) {
            Ok(index) => index,
            Err(index) => {
                let bucket = Bucket {
                    trigger_tick,
                    priority: tick.priority,
                    ticks: self.spare.pop().unwrap_or_default(),
                };
                self.buckets.insert(index, bucket);
                index
            }
        };
        let ticks = &mut self.buckets[index].ticks;
        // Only loaded ticks and those of entities that tick in parallel come out of order.
        let index = if ticks
            .back()
            .is_none_or(|last| last.sub_tick_order <= sub_tick_order)
        {
            ticks.len()
        } else {
            ticks.partition_point(|other| other.sub_tick_order <= sub_tick_order)
        };
        ticks.insert(
            index,
            BucketTick {
                sub_tick_order,
                position: tick.position,
                value: tick.value,
            },
        );
    }

    fn pop(&mut self) -> Option<OrderedTick<T>> {
        let bucket = self.buckets.last_mut()?;
        let tick = bucket.ticks.pop_front()?;
        let tick = OrderedTick {
            trigger_tick: bucket.trigger_tick,
            priority: bucket.priority,
            sub_tick_order: tick.sub_tick_order,
            position: tick.position,
            value: tick.value,
        };
        if bucket.ticks.is_empty() {
            self.spare
                .extend(self.buckets.pop().map(|bucket| bucket.ticks));
        }
        Some(tick)
    }

    /// Vanilla `DRAIN_ORDER` of the next tick if it is due. The first number says since when it
    /// is overdue, below 0.
    fn due(&self, now: Option<i64>) -> Option<(i64, TickPriority, i64)> {
        let bucket = self.buckets.last()?;
        let overdue = bucket.trigger_tick - now?;
        if overdue > 0 {
            return None;
        }
        Some((
            overdue,
            bucket.priority,
            bucket.ticks.front()?.sub_tick_order,
        ))
    }

    fn retain(&mut self, keep: impl Fn(&BlockPos) -> bool) {
        for bucket in &mut self.buckets {
            bucket.ticks.retain(|tick| keep(&tick.position));
        }
        self.buckets.retain(|bucket| !bucket.ticks.is_empty());
    }
}

struct ChunkTickSchedulerInner<T> {
    game: ClockQueue<T>,
    redstone: ClockQueue<T>,
    queued_ticks: TickSet<T>,
    /// Loaded ticks waiting for the level tick, vanilla `LevelChunkTicks.pendingTicks`.
    pending: Vec<ScheduledTick<T>>,
}

impl<T: Copy> ChunkTickSchedulerInner<T> {
    const fn queue(&mut self, clock: TickClock) -> &mut ClockQueue<T> {
        match clock {
            TickClock::Game => &mut self.game,
            TickClock::Redstone => &mut self.redstone,
        }
    }

    const fn advance(&mut self, clocks: Clocks) {
        if let Some(now) = clocks.game {
            self.game.now = now;
        }
        if let Some(now) = clocks.redstone {
            self.redstone.now = now;
        }
    }

    /// Vanilla `LevelChunkTicks.unpack`: loaded ticks run before new ones. Their delay counts
    /// from the tick before this one.
    fn unpack(&mut self, clocks: Clocks, clock_of: impl Fn(T) -> TickClock) {
        // Only a level tick starts them, not an extra redstone step.
        if self.pending.is_empty() || clocks.game.is_none() {
            return;
        }
        let first = -(self.pending.len() as i64);
        for (sub_tick_order, tick) in (first..).zip(std::mem::take(&mut self.pending)) {
            let queue = self.queue(clock_of(tick.value));
            let now = queue.now - 1;
            queue.push(&tick, now, sub_tick_order);
        }
    }

    /// The clock whose next tick runs first, and the order of this tick among other chunks.
    fn next_due(&self, clocks: Clocks) -> Option<(TickClock, (TickPriority, i64))> {
        let game = self.game.due(clocks.game);
        let redstone = self.redstone.due(clocks.redstone);
        let (clock, (_, priority, order)) = match (game, redstone) {
            (Some(game), Some(redstone)) if redstone < game => (TickClock::Redstone, redstone),
            (Some(game), _) => (TickClock::Game, game),
            (None, redstone) => (TickClock::Redstone, redstone?),
        };
        Some((clock, (priority, order)))
    }
}

impl<'a, T: std::hash::Hash + Eq> ChunkTickScheduler<&'a T> {
    fn lock(&self) -> MutexGuard<'_, ChunkTickSchedulerInner<&'a T>> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `clock_of` says which clock a loaded tick belongs to.
    pub(crate) fn due_head(
        &self,
        clocks: Clocks,
        clock_of: impl Fn(&'a T) -> TickClock,
    ) -> Option<(TickPriority, i64)> {
        let mut inner = self.lock();
        inner.advance(clocks);
        inner.unpack(clocks, clock_of);
        inner.next_due(clocks).map(|(_, key)| key)
    }

    /// Vanilla `drainFromCurrentContainer` leaves unselected ticks scheduled for deduplication.
    pub(crate) fn lock_ticks(&self) -> LockedTicks<'_, &'a T> {
        LockedTicks(self.lock())
    }

    /// Vanilla `startTickingChunk` for a chunk that may not run its ticks yet: saved ticks
    /// start counting down, nothing runs. Returns whether ticks are left.
    pub fn start_ticking(&self, clocks: Clocks, clock_of: impl Fn(&'a T) -> TickClock) -> bool {
        let mut inner = self.lock();
        inner.advance(clocks);
        inner.unpack(clocks, clock_of);
        !inner.queued_ticks.is_empty()
    }

    /// Advances the save clocks of a chunk that doesn't tick, without running anything.
    /// Returns whether ticks are left.
    pub fn advance_clock(&self, clocks: Clocks) -> bool {
        let mut inner = self.lock();
        inner.advance(clocks);
        !inner.queued_ticks.is_empty()
    }

    pub fn schedule_tick(
        &self,
        tick: &ScheduledTick<&'a T>,
        now: i64,
        sub_tick_order: i64,
    ) -> bool {
        self.schedule_on(TickClock::Game, tick, now, sub_tick_order)
    }

    /// `now` is the tick that `clock` is at. Returns whether the level may not know yet that the
    /// chunk has ticks.
    pub fn schedule_on(
        &self,
        clock: TickClock,
        tick: &ScheduledTick<&'a T>,
        now: i64,
        sub_tick_order: i64,
    ) -> bool {
        let mut inner = self.lock();
        let is_unknown = inner.queued_ticks.is_empty() || !inner.pending.is_empty();
        let is_new = inner.queued_ticks.insert(&tick.position, tick.value);
        let queue = inner.queue(clock);
        queue.now = queue.now.max(now);
        if is_new {
            queue.push(tick, now, sub_tick_order);
        }
        is_unknown
    }

    pub fn is_scheduled(&self, pos: BlockPos, value: &T) -> bool {
        self.lock().queued_ticks.contains(&pos, value)
    }

    pub fn clear_area(&self, min: &BlockPos, max: &BlockPos) {
        let contains = |position: &BlockPos| {
            position.0.x >= min.0.x
                && position.0.x < max.0.x
                && position.0.y >= min.0.y
                && position.0.y < max.0.y
                && position.0.z >= min.0.z
                && position.0.z < max.0.z
        };

        let mut inner = self.lock();
        for clock in [TickClock::Game, TickClock::Redstone] {
            inner.queue(clock).retain(|position| !contains(position));
        }
        inner.pending.retain(|tick| !contains(&tick.position));

        let inner = &mut *inner;
        inner.queued_ticks.clear();
        for tick in &inner.pending {
            inner.queued_ticks.insert(&tick.position, tick.value);
        }
        for bucket in [&inner.game, &inner.redstone]
            .into_iter()
            .flat_map(|queue| &queue.buckets)
        {
            for tick in &bucket.ticks {
                inner.queued_ticks.insert(&tick.position, tick.value);
            }
        }
    }

    pub fn has_ticks(&self) -> bool {
        !self.lock().queued_ticks.is_empty()
    }

    /// Frees the buffers if there are no ticks.
    pub fn shrink(&self) {
        let mut inner = self.lock();
        if inner.queued_ticks.is_empty() {
            for clock in [TickClock::Game, TickClock::Redstone] {
                let queue = inner.queue(clock);
                queue.buckets = Vec::new();
                queue.spare = Vec::new();
            }
            inner.queued_ticks = TickSet::default();
        }
    }

    pub fn scheduled_count(&self) -> usize {
        self.lock().queued_ticks.len()
    }

    /// Ticks to save, with delays from the last known level tick. Vanilla `pack`: pending
    /// ticks first, then the rest in schedule order.
    #[must_use]
    pub fn to_vec(&self) -> Vec<ScheduledTick<&'a T>> {
        let inner = self.lock();
        let mut ticks = Vec::with_capacity(inner.queued_ticks.len());
        for queue in [&inner.game, &inner.redstone] {
            for bucket in &queue.buckets {
                // Like vanilla `SavedTick`: negative when overdue, so the trigger order survives.
                let delay = (bucket.trigger_tick - queue.now)
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                    as i32;
                ticks.extend(bucket.ticks.iter().map(|tick| {
                    let saved = ScheduledTick {
                        delay,
                        priority: bucket.priority,
                        position: tick.position,
                        value: tick.value,
                    };
                    (tick.sub_tick_order, saved)
                }));
            }
        }
        ticks.sort_unstable_by_key(|(sub_tick_order, _)| *sub_tick_order);

        let mut res = inner.pending.clone();
        res.extend(ticks.into_iter().map(|(_, tick)| tick));
        res
    }
}

/// The ticks of a chunk that takes part in a [`ChunkTickMerge`](super::ChunkTickMerge).
pub(crate) struct LockedTicks<'a, T>(MutexGuard<'a, ChunkTickSchedulerInner<T>>);

impl<T: std::hash::Hash + Eq + Copy> LockedTicks<'_, T> {
    /// Vanilla `drainFromCurrentContainer` leaves unselected ticks scheduled for deduplication.
    pub(crate) fn drain_due(
        &mut self,
        clocks: Clocks,
        next_best: Option<(TickPriority, i64)>,
        out: &mut Vec<OrderedTick<T>>,
    ) -> Option<(TickPriority, i64)> {
        let inner = &mut *self.0;
        while out.len() < MAX_SCHEDULED_TICKS_PER_TICK {
            let (clock, key) = inner.next_due(clocks)?;
            if next_best.is_some_and(|best| key > best) {
                return Some(key);
            }
            let tick = inner.queue(clock).pop()?;
            inner.queued_ticks.remove(&tick.position, tick.value);
            out.push(tick);
        }
        None
    }
}

impl<'a, T: std::hash::Hash + Eq + 'static> FromIterator<ScheduledTick<&'a T>>
    for ChunkTickScheduler<&'a T>
{
    /// Loaded ticks stay pending until the level tick is known.
    fn from_iter<I: IntoIterator<Item = ScheduledTick<&'a T>>>(iter: I) -> Self {
        let scheduler = Self::default();
        {
            let mut inner = scheduler.lock();
            for tick in iter {
                if inner.queued_ticks.insert(&tick.position, tick.value) {
                    inner.pending.push(tick);
                }
            }
        }
        scheduler
    }
}

impl<T> Default for ChunkTickScheduler<T> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(ChunkTickSchedulerInner {
                game: ClockQueue::default(),
                redstone: ClockQueue::default(),
                queued_ticks: TickSet::default(),
                pending: Vec::new(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static A: u8 = 0;
    static B: u8 = 1;

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "the scheduler keys on static refs"
    )]
    fn tick(x: i32, delay: i32, value: &'static u8) -> ScheduledTick<&'static u8> {
        ScheduledTick {
            delay,
            priority: TickPriority::Normal,
            position: BlockPos::new(x, 0, 0),
            value,
        }
    }

    fn step(scheduler: &ChunkTickScheduler<&'static u8>, now: i64) -> Vec<i32> {
        let mut out = Vec::new();
        let clocks = Clocks::game(now);
        scheduler.due_head(clocks, |_| TickClock::Game);
        scheduler.lock_ticks().drain_due(clocks, None, &mut out);
        out.iter().map(|t| t.position.0.x).collect()
    }

    #[test]
    fn due_ticks_run_in_priority_then_schedule_order() {
        let scheduler = ChunkTickScheduler::default();
        scheduler.schedule_tick(&tick(1, 2, &A), 10, 5);
        scheduler.schedule_tick(&tick(2, 2, &A), 10, 3);
        let mut high = tick(3, 2, &A);
        high.priority = TickPriority::High;
        scheduler.schedule_tick(&high, 10, 9);
        assert!(step(&scheduler, 11).is_empty());
        assert_eq!(step(&scheduler, 12), vec![3, 2, 1]);
        assert!(!scheduler.has_ticks());
    }

    /// Entities that tick in parallel schedule with orders that are handed out in advance.
    #[test]
    fn ticks_that_come_out_of_order_still_run_in_order() {
        let scheduler = ChunkTickScheduler::default();
        for (x, order) in [(1, 5), (2, 9), (3, 7), (4, 2), (5, 8)] {
            scheduler.schedule_tick(&tick(x, 2, &A), 0, order);
        }
        assert_eq!(step(&scheduler, 2), vec![4, 1, 3, 5, 2]);
        // The next ticks use the same memory again.
        scheduler.schedule_tick(&tick(6, 1, &A), 2, 10);
        assert_eq!(step(&scheduler, 3), vec![6]);
        assert!(step(&scheduler, 4).is_empty());
    }

    #[test]
    fn only_the_first_tick_makes_the_chunk_known() {
        let scheduler = ChunkTickScheduler::default();
        assert!(scheduler.schedule_tick(&tick(1, 2, &A), 0, 0));
        assert!(!scheduler.schedule_tick(&tick(2, 2, &A), 0, 1));
        step(&scheduler, 2);
        assert!(scheduler.schedule_tick(&tick(1, 2, &A), 2, 2));
        // Loaded ticks may not be known yet.
        let loaded: ChunkTickScheduler<_> = scheduler.to_vec().into_iter().collect();
        assert!(loaded.schedule_tick(&tick(3, 2, &A), 2, 3));
    }

    #[test]
    fn a_cleared_area_keeps_the_other_ticks() {
        let scheduler = ChunkTickScheduler::default();
        for (order, x) in (0..4).zip(1..) {
            scheduler.schedule_tick(&tick(x, x, &A), 0, order);
        }
        scheduler.clear_area(&BlockPos::new(1, 0, 0), &BlockPos::new(3, 1, 1));
        assert!(!scheduler.is_scheduled(BlockPos::new(2, 0, 0), &A));
        assert_eq!(step(&scheduler, 4), vec![3, 4]);
        assert!(!scheduler.has_ticks());
    }

    #[test]
    fn a_position_holds_one_tick_per_value() {
        let scheduler = ChunkTickScheduler::default();
        scheduler.schedule_tick(&tick(1, 2, &A), 0, 0);
        scheduler.schedule_tick(&tick(1, 5, &A), 0, 1);
        scheduler.schedule_tick(&tick(1, 5, &B), 0, 2);
        assert!(scheduler.is_scheduled(BlockPos::new(1, 0, 0), &A));
        assert_eq!(step(&scheduler, 2), vec![1]);
        assert!(!scheduler.is_scheduled(BlockPos::new(1, 0, 0), &A));
        assert!(scheduler.is_scheduled(BlockPos::new(1, 0, 0), &B));
    }

    #[test]
    fn overdue_ticks_run_when_the_chunk_ticks_again() {
        let scheduler = ChunkTickScheduler::default();
        scheduler.schedule_tick(&tick(1, 1, &A), 0, 0);
        scheduler.schedule_tick(&tick(2, 3, &A), 0, 1);
        scheduler.schedule_tick(&tick(3, 200, &A), 0, 2);
        scheduler.advance_clock(Clocks::game(50));
        assert_eq!(step(&scheduler, 51), vec![1, 2]);
        assert_eq!(scheduler.to_vec()[0].delay, 149);
    }

    #[test]
    fn loaded_ticks_run_before_new_ones_in_saved_order() {
        let saved = ChunkTickScheduler::default();
        saved.schedule_tick(&tick(1, 4, &A), 0, 7);
        saved.schedule_tick(&tick(2, 4, &A), 0, 3);
        saved.schedule_tick(&tick(3, 2, &A), 0, 9);
        let loaded: ChunkTickScheduler<_> = saved.to_vec().into_iter().collect();
        assert!(loaded.is_scheduled(BlockPos::new(1, 0, 0), &A));
        loaded.schedule_tick(&tick(4, 4, &A), 101, 0);
        // Unpacked at 101: tick 3 at 103, ticks 2 and 1 at 105.
        assert!(step(&loaded, 102).is_empty());
        assert_eq!(step(&loaded, 103), vec![3]);
        assert_eq!(step(&loaded, 105), vec![2, 1, 4]);
    }

    #[test]
    fn loaded_ticks_wait_until_the_chunk_ticks() {
        let saved = ChunkTickScheduler::default();
        saved.schedule_tick(&tick(1, 2, &A), 0, 0);
        let loaded: ChunkTickScheduler<_> = saved.to_vec().into_iter().collect();
        assert!(loaded.advance_clock(Clocks::game(10)));
        assert_eq!(loaded.to_vec()[0].delay, 2);
        assert!(step(&loaded, 11).is_empty());
        assert_eq!(step(&loaded, 12), vec![1]);
    }

    #[test]
    fn trigger_tick_comes_before_priority() {
        // Vanilla `DRAIN_ORDER`: an overdue tick runs before a more urgent one due later.
        let scheduler = ChunkTickScheduler::default();
        scheduler.schedule_tick(&tick(1, 1, &A), 0, 5);
        let mut urgent = tick(2, 2, &A);
        urgent.priority = TickPriority::ExtremelyHigh;
        scheduler.schedule_tick(&urgent, 0, 1);
        scheduler.advance_clock(Clocks::game(1));
        assert_eq!(step(&scheduler, 2), vec![1, 2]);
    }

    #[test]
    fn loaded_ticks_block_duplicates_and_save_first() {
        // Vanilla `LevelChunkTicks`: pending ticks count as scheduled and `pack` writes them
        // before the queue.
        let saved = ChunkTickScheduler::default();
        saved.schedule_tick(&tick(1, 4, &A), 0, 0);
        let loaded: ChunkTickScheduler<_> = saved.to_vec().into_iter().collect();
        loaded.schedule_tick(&tick(1, 1, &A), 0, 3);
        loaded.schedule_tick(&tick(2, 1, &A), 0, 4);
        let order: Vec<_> = loaded
            .to_vec()
            .iter()
            .map(|t| (t.position.0.x, t.delay))
            .collect();
        assert_eq!(order, vec![(1, 4), (2, 1)]);
    }

    /// Steps with `B` on the redstone clock.
    fn step_both(
        scheduler: &ChunkTickScheduler<&'static u8>,
        game: Option<i64>,
        redstone: i64,
    ) -> Vec<i32> {
        let clocks = Clocks {
            game,
            redstone: Some(redstone),
        };
        let clock_of = |value: &u8| {
            if *value == B {
                TickClock::Redstone
            } else {
                TickClock::Game
            }
        };
        let mut out = Vec::new();
        scheduler.due_head(clocks, clock_of);
        scheduler.lock_ticks().drain_due(clocks, None, &mut out);
        out.iter().map(|t| t.position.0.x).collect()
    }

    #[test]
    fn clocks_at_the_same_speed_keep_one_order() {
        let scheduler = ChunkTickScheduler::default();
        // The redstone clock is 100 ahead from extra steps in the past.
        scheduler.schedule_tick(&tick(1, 2, &A), 0, 0);
        scheduler.schedule_on(TickClock::Redstone, &tick(2, 2, &B), 100, 1);
        scheduler.schedule_tick(&tick(3, 2, &A), 0, 2);
        scheduler.schedule_on(TickClock::Redstone, &tick(4, 1, &B), 100, 3);
        // An overdue tick runs first, whatever its clock.
        scheduler.advance_clock(Clocks {
            game: Some(1),
            redstone: Some(101),
        });
        assert_eq!(step_both(&scheduler, Some(2), 102), vec![4, 1, 2, 3]);
    }

    #[test]
    fn an_extra_step_only_runs_redstone() {
        let scheduler = ChunkTickScheduler::default();
        scheduler.schedule_tick(&tick(1, 1, &A), 0, 0);
        scheduler.schedule_on(TickClock::Redstone, &tick(2, 2, &B), 0, 1);
        assert!(step_both(&scheduler, None, 1).is_empty());
        assert_eq!(step_both(&scheduler, None, 2), vec![2]);
        assert_eq!(step_both(&scheduler, Some(1), 3), vec![1]);
    }

    #[test]
    fn loaded_ticks_go_back_to_their_clock() {
        let saved = ChunkTickScheduler::default();
        saved.schedule_tick(&tick(1, 4, &A), 0, 0);
        saved.schedule_on(TickClock::Redstone, &tick(2, 4, &B), 50, 1);
        saved.advance_clock(Clocks {
            game: Some(1),
            redstone: Some(52),
        });
        let delays: Vec<_> = saved.to_vec().iter().map(|t| t.delay).collect();
        assert_eq!(delays, [3, 2]);
        let loaded: ChunkTickScheduler<_> = saved.to_vec().into_iter().collect();
        // The extra step doesn't start them, the level tick does.
        assert!(step_both(&loaded, None, 7).is_empty());
        assert!(step_both(&loaded, Some(1), 8).is_empty());
        assert_eq!(step_both(&loaded, None, 9), vec![2]);
        assert!(step_both(&loaded, Some(2), 10).is_empty());
        assert_eq!(step_both(&loaded, Some(3), 11), vec![1]);
    }

    #[test]
    fn saved_ticks_keep_schedule_order() {
        let saved = ChunkTickScheduler::default();
        saved.schedule_tick(&tick(1, 1, &A), 0, 5);
        saved.schedule_tick(&tick(2, 9, &A), 0, 2);
        let order: Vec<_> = saved.to_vec().iter().map(|t| t.position.0.x).collect();
        assert_eq!(order, vec![2, 1]);
    }
}
