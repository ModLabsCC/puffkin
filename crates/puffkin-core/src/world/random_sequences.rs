use std::collections::HashMap;
use std::sync::{Arc, PoisonError};

use puffkin_util::identifier::Identifier;
use puffkin_util::random::xoroshiro128::Xoroshiro;
use puffkin_util::random::{RandomDeriver, RandomImpl};

use crate::server::Server;

/// A single random sequence wrapper.
pub struct RandomSequence {
    pub(crate) rng: Xoroshiro,
}

impl RandomSequence {
    fn new(seed: i64, sequence: Option<&Identifier>) -> Self {
        let seed = seed as u64;
        Self {
            rng: sequence.map_or_else(
                || Xoroshiro::from_seed(seed),
                |sequence| Xoroshiro::from_seed_and_name(seed, &sequence.to_string()),
            ),
        }
    }

    pub fn random_between_inclusive(&mut self, min: i32, max: i32) -> i32 {
        if min >= max {
            return min;
        }
        self.rng.next_inbetween_i32(min, max)
    }
}

/// Persistent/runtime manager for server random sequences.
pub struct RandomSequences {
    salt: i32,
    include_world_seed: bool,
    include_sequence_id: bool,
    sequences: HashMap<String, RandomSequence>,
}

impl Default for RandomSequences {
    fn default() -> Self {
        Self::new()
    }
}

impl RandomSequences {
    #[must_use]
    pub fn new() -> Self {
        Self {
            salt: 0,
            include_world_seed: true,
            include_sequence_id: true,
            sequences: HashMap::new(),
        }
    }

    fn create_sequence(
        sequence: &Identifier,
        world_seed: i64,
        salt: i32,
        include_world_seed: bool,
        include_sequence_id: bool,
    ) -> RandomSequence {
        let world_seed = if include_world_seed { world_seed } else { 0 };
        RandomSequence::new(
            world_seed ^ i64::from(salt),
            include_sequence_id.then_some(sequence),
        )
    }

    pub fn get_or_create(&mut self, sequence: &Identifier, world_seed: i64) -> &mut RandomSequence {
        let key = sequence.to_string();
        let salt = self.salt;
        let include_world_seed = self.include_world_seed;
        let include_sequence_id = self.include_sequence_id;
        self.sequences.entry(key).or_insert_with(|| {
            Self::create_sequence(
                sequence,
                world_seed,
                salt,
                include_world_seed,
                include_sequence_id,
            )
        })
    }

    pub fn reset(&mut self, sequence: &Identifier, world_seed: i64) {
        let key = sequence.to_string();
        let created = Self::create_sequence(
            sequence,
            world_seed,
            self.salt,
            self.include_world_seed,
            self.include_sequence_id,
        );
        self.sequences.insert(key, created);
    }

    pub fn reset_with_options(
        &mut self,
        sequence: &Identifier,
        world_seed: i64,
        salt: i32,
        include_world_seed: bool,
        include_sequence_id: bool,
    ) {
        let key = sequence.to_string();
        let created = Self::create_sequence(
            sequence,
            world_seed,
            salt,
            include_world_seed,
            include_sequence_id,
        );
        self.sequences.insert(key, created);
    }

    pub fn clear(&mut self) -> usize {
        let count = self.sequences.len();
        self.sequences.clear();
        count
    }

    pub const fn set_seed_defaults(
        &mut self,
        salt: i32,
        include_world_seed: bool,
        include_sequence_id: bool,
    ) {
        self.salt = salt;
        self.include_world_seed = include_world_seed;
        self.include_sequence_id = include_sequence_id;
    }

    #[must_use]
    pub fn get_sequence_keys(&self) -> Vec<String> {
        self.sequences.keys().cloned().collect()
    }
}

/// A sequence of the server as random source. It locks the sequences for one number at a time,
/// because a loot table reads entities and the world in between.
pub(super) struct SequenceRandom {
    server: Arc<Server>,
    sequence: Identifier,
}

impl SequenceRandom {
    pub(super) const fn new(server: Arc<Server>, sequence: Identifier) -> Self {
        Self { server, sequence }
    }

    fn draw<T>(&self, draw: impl FnOnce(&mut Xoroshiro) -> T) -> T {
        let world_seed = self.server.level_info.load().world_gen_settings.seed;
        let mut sequences = self
            .server
            .random_sequences
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        draw(&mut sequences.get_or_create(&self.sequence, world_seed).rng)
    }
}

impl RandomImpl for SequenceRandom {
    fn next_splitter(&mut self) -> RandomDeriver {
        self.draw(<Xoroshiro as RandomImpl>::next_splitter)
    }

    fn next_i32(&mut self) -> i32 {
        self.draw(Xoroshiro::next_i32)
    }

    fn next_bounded_i32(&mut self, bound: i32) -> i32 {
        self.draw(|random| random.next_bounded_i32(bound))
    }

    fn next_i64(&mut self) -> i64 {
        self.draw(Xoroshiro::next_i64)
    }

    fn next_bool(&mut self) -> bool {
        self.draw(Xoroshiro::next_bool)
    }

    fn next_f32(&mut self) -> f32 {
        self.draw(Xoroshiro::next_f32)
    }

    fn next_f64(&mut self) -> f64 {
        self.draw(Xoroshiro::next_f64)
    }

    fn next_gaussian(&mut self) -> f64 {
        self.draw(Xoroshiro::next_gaussian)
    }
}
