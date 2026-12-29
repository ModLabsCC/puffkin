use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicI32, Ordering::Relaxed},
};

use crossbeam::{queue::SegQueue, utils::CachePadded};
use puffkin_nbt::NbtCompound;
use puffkin_profiler::scope::Tag;
use puffkin_util::{math::position::BlockPos, random::RandomSource};
use rayon::prelude::*;
use uuid::Uuid;

/// The random numbers of a world.
pub struct WorldRandom {
    /// Vanilla `Level.random`.
    shared: Arc<RandomSource>,
    /// Vanilla `Level.randValue`, which picks the positions of random ticks.
    rand_value: AtomicI32,
    /// One for each Rayon worker, so that parallel ticks don't share numbers.
    workers: Box<[CachePadded<OnceLock<WorkerRandom>>]>,
    parallel: AtomicBool,
    in_order: AtomicBool,
    entity_seeds: OnceLock<Arc<EntitySeeds>>,
}

struct WorkerRandom {
    source: Arc<RandomSource>,
    rand_value: AtomicI32,
}

impl Default for WorkerRandom {
    fn default() -> Self {
        let source = Arc::<RandomSource>::default();
        let rand_value = AtomicI32::new(source.next_i32());
        Self { source, rand_value }
    }
}

/// Gives new entities the same random numbers in every run, for tests that compare with a
/// recording. The worlds of a server share one.
pub struct EntitySeeds {
    next: SegQueue<i64>,
    stream: RandomSource,
    spawn_searches: SegQueue<i64>,
}

impl EntitySeeds {
    /// Keeps the UUID of an entity apart from its own numbers.
    const UUID_SALT: i64 = 0x5555_5555_5555_5555;

    #[must_use]
    pub const fn new(seed: i64) -> Self {
        Self {
            next: SegQueue::new(),
            stream: RandomSource::from_seed(seed as u64),
            spawn_searches: SegQueue::new(),
        }
    }

    /// The entities after this one get their seeds from a stream that starts with `seed`.
    pub fn restart(&self, seed: i64) {
        self.stream.set_seed(seed as u64);
    }

    /// The next entity gets this `seed`.
    pub fn set_next(&self, seed: i64) {
        self.next.push(seed);
    }

    /// The next search for a place to spawn a player gets this `seed`.
    pub fn add_spawn_search(&self, seed: i64) {
        self.spawn_searches.push(seed);
    }

    /// An entity from a save and its passengers don't use up the stream.
    fn set_saved(&self, nbt: &NbtCompound, time: i64) {
        let uuid = nbt.get_uuid("UUID").map_or(0, |uuid| uuid.as_u64_pair().1);
        self.set_next(uuid.cast_signed() ^ time);
        for passenger in nbt.get_list("Passengers").unwrap_or_default() {
            if let Some(passenger) = passenger.extract_compound() {
                self.set_saved(passenger, time);
            }
        }
    }

    fn next_entity(&self) -> (RandomSource, Uuid) {
        let seed = self.next.pop().unwrap_or_else(|| self.stream.next_i64());
        let uuid = RandomSource::from_seed((seed ^ Self::UUID_SALT) as u64).next_uuid();
        (RandomSource::from_seed(seed as u64), uuid)
    }
}

impl Default for WorldRandom {
    fn default() -> Self {
        let workers = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            shared: Arc::default(),
            rand_value: AtomicI32::new(RandomSource::default().next_i32()),
            workers: (0..workers).map(|_| CachePadded::default()).collect(),
            parallel: AtomicBool::new(false),
            in_order: AtomicBool::new(false),
            entity_seeds: OnceLock::new(),
        }
    }
}

impl WorldRandom {
    /// What a recording starts every source from that isn't part of the world or an entity.
    const SEPARATE_SEED: i64 = 0x5348_5546;

    pub fn get(&self) -> &Arc<RandomSource> {
        self.worker().map_or(&self.shared, |worker| &worker.source)
    }

    /// The numbers of this thread while the world ticks in parallel.
    fn worker(&self) -> Option<&WorkerRandom> {
        if !self.parallel.load(Relaxed) {
            return None;
        }
        let worker = rayon::current_thread_index()?;
        Some(self.workers[worker % self.workers.len()].get_or_init(WorkerRandom::default))
    }

    /// Restarts the numbers. From now on everything ticks one after another, because the same
    /// seed only gives the same result in the same order.
    pub fn seed(&self, seed: i64) {
        self.shared.set_seed(seed as u64);
        self.rand_value.store(seed as i32, Relaxed);
        self.in_order.store(true, Relaxed);
    }

    /// Every new entity gets its random numbers from `seeds`.
    pub fn set_entity_seeds(&self, seeds: Arc<EntitySeeds>) {
        let _ = self.entity_seeds.set(seeds);
    }

    /// The random source and the UUID of a new entity.
    pub fn next_entity(&self) -> (RandomSource, Uuid) {
        self.entity_seeds.get().map_or_else(
            || {
                let random = RandomSource::default();
                let uuid = random.next_uuid();
                (random, uuid)
            },
            |seeds| seeds.next_entity(),
        )
    }

    /// The entity in `nbt` is about to be created from a save.
    pub fn before_saved_entity(&self, nbt: &NbtCompound, time: i64) {
        if let Some(seeds) = self.entity_seeds.get() {
            seeds.set_saved(nbt, time);
        }
    }

    /// A source of its own, like vanilla's shuffled lists have.
    pub fn separate(&self) -> RandomSource {
        self.entity_seeds
            .get()
            .map_or_else(RandomSource::default, |_| {
                RandomSource::from_seed(Self::SEPARATE_SEED as u64)
            })
    }

    /// The source of a new raid.
    pub fn next_raid(&self) -> RandomSource {
        self.entity_seeds
            .get()
            .map_or_else(RandomSource::default, |seeds| {
                RandomSource::from_seed(seeds.stream.next_i64() as u64)
            })
    }

    /// The source of a search for a place to spawn a player.
    pub fn next_spawn_search(&self) -> RandomSource {
        let seed = self
            .entity_seeds
            .get()
            .and_then(|seeds| seeds.spawn_searches.pop());
        seed.map_or_else(
            || self.separate(),
            |seed| RandomSource::from_seed(seed as u64),
        )
    }

    pub fn is_in_order(&self) -> bool {
        self.in_order.load(Relaxed)
    }

    /// Vanilla `Level.getBlockRandomPos`.
    #[inline]
    pub fn next_block_pos(&self, min: BlockPos, y_mask: i32) -> BlockPos {
        const ADDEND: i32 = 1_013_904_223;
        let rand_value = self
            .worker()
            .map_or(&self.rand_value, |worker| &worker.rand_value);
        let next = rand_value
            .load(Relaxed)
            .wrapping_mul(3)
            .wrapping_add(ADDEND);
        rand_value.store(next, Relaxed);
        let value = next >> 2;
        min.add(value & 15, (value >> 16) & y_mask, (value >> 8) & 15)
    }

    /// Runs `tick` for all items, in parallel unless the world is seeded.
    pub fn for_each<T: Sync>(&self, items: &[T], tick: impl Fn(&T) + Sync) {
        if self.is_in_order() {
            items.iter().for_each(tick);
            return;
        }
        let tag = Tag::current();
        self.in_parallel(|| {
            items.par_iter().for_each(|item| {
                let _scope = tag.enter();
                tick(item);
            });
        });
    }

    /// Gives every worker its own source while `run` ticks in parallel.
    pub fn in_parallel<R>(&self, run: impl FnOnce() -> R) -> R {
        self.parallel.store(true, Relaxed);
        let result = run();
        self.parallel.store(false, Relaxed);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_random_tick_positions_like_vanilla() {
        let random = WorldRandom::default();
        random.seed(1234);
        let min = BlockPos::new(-16, 64, 32);
        let positions = [(); 4].map(|()| random.next_block_pos(min, 15));
        // Recorded from the same arithmetic in Java.
        assert_eq!(
            positions,
            [
                BlockPos::new(-11, 75, 32),
                BlockPos::new(-9, 78, 46),
                BlockPos::new(-2, 72, 39),
                BlockPos::new(-14, 69, 35),
            ]
        );
    }
}
