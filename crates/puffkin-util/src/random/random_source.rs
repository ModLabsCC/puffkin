use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use super::{
    RandomDeriver, RandomImpl, gaussian::GaussianGenerator, get_seed, legacy_rand::LegacyRand,
    xoroshiro128::Xoroshiro,
};

/// Stands for no stored gaussian. A stored one is never NaN.
const NO_GAUSSIAN: u64 = u64::MAX;

/// Vanilla's `RandomSource` of a world, an entity or a region of new chunks, which draws through
/// `&self`.
///
/// Threads that draw at the same time can get the same number, but always a valid one.
pub struct RandomSource {
    state: State,
    /// Bits of the gaussian the last pair left over.
    next_gaussian: AtomicU64,
}

enum State {
    /// A [`LegacyRand`], which worlds and entities have.
    Legacy(AtomicU64),
    /// The two halves of a [`Xoroshiro`], which most dimensions generate their chunks with.
    Xoroshiro(AtomicU64, AtomicU64),
}

/// Runs the expression with the random number generator behind a [`RandomSource`].
macro_rules! draw {
    ($source:expr, $random:ident => $draw:expr) => {
        match &$source.state {
            State::Legacy(seed) => {
                let mut generator = LegacyRand::from_state(seed.load(Relaxed));
                let $random = &mut generator;
                let value = $draw;
                seed.store(generator.state(), Relaxed);
                value
            }
            State::Xoroshiro(lo, hi) => {
                let mut generator = Xoroshiro::new(lo.load(Relaxed), hi.load(Relaxed));
                let $random = &mut generator;
                let value = $draw;
                let state = generator.state();
                lo.store(state.0, Relaxed);
                hi.store(state.1, Relaxed);
                value
            }
        }
    };
}

impl Default for RandomSource {
    /// Vanilla `RandomSource.create()`, with a unique seed.
    fn default() -> Self {
        Self::from_seed(get_seed())
    }
}

impl RandomSource {
    #[must_use]
    pub const fn from_seed(seed: u64) -> Self {
        Self {
            state: State::Legacy(AtomicU64::new(LegacyRand::scramble(seed))),
            next_gaussian: AtomicU64::new(NO_GAUSSIAN),
        }
    }

    /// Vanilla `RandomSource.setSeed`.
    pub fn set_seed(&self, seed: u64) {
        match &self.state {
            State::Legacy(state) => state.store(LegacyRand::scramble(seed), Relaxed),
            State::Xoroshiro(lo, hi) => {
                let state = Xoroshiro::from_seed(seed).state();
                lo.store(state.0, Relaxed);
                hi.store(state.1, Relaxed);
            }
        }
        self.next_gaussian.store(NO_GAUSSIAN, Relaxed);
    }

    /// The 48 bits the next number depends on, or half of the bits of a [`Xoroshiro`].
    #[must_use]
    pub fn state(&self) -> u64 {
        match &self.state {
            State::Legacy(state) | State::Xoroshiro(state, _) => state.load(Relaxed),
        }
    }

    pub fn next_i32(&self) -> i32 {
        draw!(self, random => random.next_i32())
    }

    /// Vanilla `nextInt(bound)`.
    pub fn next_bounded_i32(&self, bound: i32) -> i32 {
        draw!(self, random => random.next_bounded_i32(bound))
    }

    /// Vanilla `nextIntBetweenInclusive`.
    pub fn next_inbetween_i32(&self, min: i32, max: i32) -> i32 {
        draw!(self, random => random.next_inbetween_i32(min, max))
    }

    /// Vanilla `nextInt(origin, bound)`.
    pub fn next_inbetween_i32_exclusive(&self, min: i32, max: i32) -> i32 {
        draw!(self, random => random.next_inbetween_i32_exclusive(min, max))
    }

    /// Vanilla `Mth.randomBetween`.
    pub fn next_inbetween_f32(&self, min: f32, max: f32) -> f32 {
        draw!(self, random => random.next_inbetween_f32(min, max))
    }

    pub fn next_i64(&self) -> i64 {
        draw!(self, random => random.next_i64())
    }

    pub fn next_bool(&self) -> bool {
        draw!(self, random => random.next_bool())
    }

    pub fn next_f32(&self) -> f32 {
        draw!(self, random => random.next_f32())
    }

    pub fn next_f64(&self) -> f64 {
        draw!(self, random => random.next_f64())
    }

    pub fn next_gaussian(&self) -> f64 {
        let stored = self.next_gaussian.swap(NO_GAUSSIAN, Relaxed);
        if stored != NO_GAUSSIAN {
            return f64::from_bits(stored);
        }
        draw!(self, random => {
            let gaussian = random.next_gaussian();
            let left = random
                .stored_next_gaussian()
                .map_or(NO_GAUSSIAN, f64::to_bits);
            self.next_gaussian.store(left, Relaxed);
            gaussian
        })
    }

    /// Vanilla `triangle(double, double)`.
    pub fn next_triangular(&self, mean: f64, spread: f64) -> f64 {
        draw!(self, random => random.next_triangular(mean, spread))
    }

    /// Vanilla `triangle(float, float)`.
    pub fn next_triangular_f32(&self, mean: f32, spread: f32) -> f32 {
        draw!(self, random => mean + spread * (random.next_f32() - random.next_f32()))
    }

    /// Index into a list of `len` elements, like vanilla's `Util.getRandom`.
    ///
    /// # Panics
    /// If the list is empty.
    pub fn next_index(&self, len: usize) -> usize {
        self.next_bounded_i32(len as i32) as usize
    }

    /// Vanilla `Util.getRandomSafe`.
    pub fn choose<'a, T>(&self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.next_index(items.len())])
    }

    /// Vanilla `Util.shuffle`.
    pub fn shuffle<T>(&self, items: &mut [T]) {
        for i in (2..=items.len()).rev() {
            items.swap(i - 1, self.next_index(i));
        }
    }

    /// Drops `count` numbers that vanilla draws for something only clients see. `next_f64` and
    /// `next_i64` are two numbers of a [`LegacyRand`].
    pub fn skip(&self, count: i32) {
        draw!(self, random => random.skip(count));
    }

    /// Vanilla `Mth.createInsecureUUID`.
    pub fn next_uuid(&self) -> uuid::Uuid {
        let most = self.next_i64() as u64;
        let least = self.next_i64() as u64;
        uuid::Builder::from_random_bytes(
            ((u128::from(most) << 64) | u128::from(least)).to_be_bytes(),
        )
        .into_uuid()
    }
}

impl From<Xoroshiro> for RandomSource {
    fn from(random: Xoroshiro) -> Self {
        let (lo, hi) = random.state();
        Self {
            state: State::Xoroshiro(AtomicU64::new(lo), AtomicU64::new(hi)),
            next_gaussian: AtomicU64::new(NO_GAUSSIAN),
        }
    }
}

impl From<LegacyRand> for RandomSource {
    fn from(random: LegacyRand) -> Self {
        Self {
            state: State::Legacy(AtomicU64::new(random.state())),
            next_gaussian: AtomicU64::new(NO_GAUSSIAN),
        }
    }
}

/// For the functions that take any random source.
macro_rules! draw_through {
    ($source:ty) => {
        impl RandomImpl for $source {
            fn next_splitter(&mut self) -> RandomDeriver {
                draw!(**self, random => RandomImpl::next_splitter(random))
            }

            fn next_i32(&mut self) -> i32 {
                (**self).next_i32()
            }

            fn next_bounded_i32(&mut self, bound: i32) -> i32 {
                (**self).next_bounded_i32(bound)
            }

            fn next_i64(&mut self) -> i64 {
                (**self).next_i64()
            }

            fn next_bool(&mut self) -> bool {
                (**self).next_bool()
            }

            fn next_f32(&mut self) -> f32 {
                (**self).next_f32()
            }

            fn next_f64(&mut self) -> f64 {
                (**self).next_f64()
            }

            fn next_gaussian(&mut self) -> f64 {
                (**self).next_gaussian()
            }

            fn skip(&mut self, count: i32) {
                (**self).skip(count);
            }
        }
    };
}

draw_through!(&RandomSource);
draw_through!(Arc<RandomSource>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_the_numbers_of_the_legacy_random() {
        let shared = RandomSource::from_seed(42);
        let mut legacy = LegacyRand::from_seed(42);
        for bound in 1..50 {
            assert_eq!(
                shared.next_bounded_i32(bound),
                legacy.next_bounded_i32(bound)
            );
            assert_eq!(shared.next_gaussian(), legacy.next_gaussian());
            assert_eq!(shared.next_f64(), legacy.next_f64());
            assert_eq!(shared.next_i64(), legacy.next_i64());
        }
        // One gaussian is left over, which a new seed drops.
        shared.set_seed(7);
        assert_eq!(
            shared.next_gaussian(),
            LegacyRand::from_seed(7).next_gaussian()
        );
    }

    #[test]
    fn draws_the_numbers_of_the_xoroshiro() {
        let shared = RandomSource::from(Xoroshiro::from_seed(42));
        let mut xoroshiro = Xoroshiro::from_seed(42);
        for bound in 1..50 {
            assert_eq!(
                shared.next_bounded_i32(bound),
                xoroshiro.next_bounded_i32(bound)
            );
            assert_eq!(shared.next_gaussian(), xoroshiro.next_gaussian());
            assert_eq!(shared.next_f32(), xoroshiro.next_f32());
            assert_eq!(shared.next_i64(), xoroshiro.next_i64());
        }
        shared.set_seed(7);
        assert_eq!(
            shared.next_gaussian(),
            Xoroshiro::from_seed(7).next_gaussian()
        );
    }

    #[test]
    fn shuffles_and_makes_uuids_like_vanilla() {
        // Recorded from vanilla's `Util.shuffle` and `Mth.createInsecureUUID` with seed 1234.
        let mut items: Vec<_> = (0..8).collect();
        RandomSource::from_seed(1234).shuffle(&mut items);
        assert_eq!(items, [1, 6, 4, 3, 0, 7, 2, 5]);
        assert_eq!(
            RandomSource::from_seed(1234).next_uuid().to_string(),
            "a58668a8-4281-47d2-b38c-2dda3cc8eb78"
        );
    }
}
