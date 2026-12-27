//! Values of several machine words that many threads read and write.

use std::fmt;
use std::sync::atomic::{
    AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
    fence,
};

use crate::math::{
    boundingbox::{BoundingBox, EntityDimensions},
    position::BlockPos,
    vector3::Vector3,
};

/// Attempts before a thread lets others run.
const SPINS: u32 = 64;

/// A cell for values too wide for one atomic. Every cell has its own lock. crossbeam's
/// `AtomicCell` shares a few locks between all of them, so threads that write unrelated values
/// slow each other down.
pub struct WideCell<T: Wide> {
    /// Odd while somebody writes.
    version: AtomicU32,
    words: <T::Words as Words>::Shared,
}

/// A value that fits into a [`WideCell`].
pub trait Wide: Copy {
    type Words: Words;

    fn into_words(self) -> Self::Words;
    fn from_words(words: Self::Words) -> Self;
}

pub trait Words: Copy {
    type Shared: Send + Sync;

    fn share(self) -> Self::Shared;
    fn read(shared: &Self::Shared) -> Self;
    fn write(self, shared: &Self::Shared);
}

impl<const N: usize> Words for [u64; N] {
    type Shared = [AtomicU64; N];

    fn share(self) -> Self::Shared {
        self.map(AtomicU64::new)
    }

    #[inline]
    fn read(shared: &Self::Shared) -> Self {
        std::array::from_fn(|index| shared[index].load(Relaxed))
    }

    #[inline]
    fn write(self, shared: &Self::Shared) {
        for (word, shared) in self.into_iter().zip(shared) {
            shared.store(word, Relaxed);
        }
    }
}

impl<T: Wide> WideCell<T> {
    #[must_use]
    pub fn new(value: T) -> Self {
        Self {
            version: AtomicU32::new(0),
            words: value.into_words().share(),
        }
    }

    #[inline]
    #[must_use]
    pub fn load(&self) -> T {
        let mut spins = 0;
        loop {
            let version = self.version.load(Acquire);
            if version.is_multiple_of(2) {
                let words = T::Words::read(&self.words);
                // The words have to be read before the version is checked again.
                fence(Acquire);
                if self.version.load(Relaxed) == version {
                    return T::from_words(words);
                }
            }
            wait(&mut spins);
        }
    }

    #[inline]
    pub fn store(&self, value: T) {
        let version = self.lock();
        value.into_words().write(&self.words);
        self.version.store(version.wrapping_add(2), Release);
    }

    /// Stores `value` and returns the one before it.
    pub fn swap(&self, value: T) -> T {
        let version = self.lock();
        let previous = T::Words::read(&self.words);
        value.into_words().write(&self.words);
        self.version.store(version.wrapping_add(2), Release);
        T::from_words(previous)
    }

    /// Returns the version before the lock.
    #[inline]
    fn lock(&self) -> u32 {
        let mut spins = 0;
        loop {
            let version = self.version.load(Relaxed);
            if version.is_multiple_of(2)
                && self
                    .version
                    .compare_exchange_weak(version, version.wrapping_add(1), Acquire, Relaxed)
                    .is_ok()
            {
                // Readers that see a new word have to see the odd version too.
                fence(Release);
                return version;
            }
            wait(&mut spins);
        }
    }
}

#[cold]
fn wait(spins: &mut u32) {
    if *spins < SPINS {
        *spins += 1;
        std::hint::spin_loop();
    } else {
        std::thread::yield_now();
    }
}

impl<T: Wide + Default> Default for WideCell<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Wide + fmt::Debug> fmt::Debug for WideCell<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.load().fmt(formatter)
    }
}

const fn pack(high: u32, low: u32) -> u64 {
    (high as u64) << 32 | low as u64
}

const fn unpack(word: u64) -> (u32, u32) {
    ((word >> 32) as u32, word as u32)
}

impl Wide for Vector3<f64> {
    type Words = [u64; 3];

    #[inline]
    fn into_words(self) -> Self::Words {
        [self.x, self.y, self.z].map(f64::to_bits)
    }

    #[inline]
    fn from_words(words: Self::Words) -> Self {
        let [x, y, z] = words.map(f64::from_bits);
        Self { x, y, z }
    }
}

impl Wide for BoundingBox {
    type Words = [u64; 6];

    #[inline]
    fn into_words(self) -> Self::Words {
        let (min, max) = (self.min, self.max);
        [min.x, min.y, min.z, max.x, max.y, max.z].map(f64::to_bits)
    }

    #[inline]
    fn from_words(words: Self::Words) -> Self {
        let [min_x, min_y, min_z, max_x, max_y, max_z] = words.map(f64::from_bits);
        Self {
            min: Vector3::new(min_x, min_y, min_z),
            max: Vector3::new(max_x, max_y, max_z),
        }
    }
}

impl Wide for EntityDimensions {
    type Words = [u64; 2];

    #[inline]
    fn into_words(self) -> Self::Words {
        [
            pack(self.width.to_bits(), self.height.to_bits()),
            u64::from(self.eye_height.to_bits()),
        ]
    }

    #[inline]
    fn from_words([size, eye_height]: Self::Words) -> Self {
        let (width, height) = unpack(size);
        Self {
            width: f32::from_bits(width),
            height: f32::from_bits(height),
            eye_height: f32::from_bits(eye_height as u32),
        }
    }
}

impl Wide for BlockPos {
    type Words = [u64; 2];

    #[inline]
    fn into_words(self) -> Self::Words {
        [
            pack(self.0.x as u32, self.0.y as u32),
            u64::from(self.0.z as u32),
        ]
    }

    #[inline]
    fn from_words([start, z]: Self::Words) -> Self {
        let (x, y) = unpack(start);
        Self::new(x as i32, y as i32, z as u32 as i32)
    }
}

/// Marks the last word of a value that is there.
const SOME: u64 = 1 << 32;

impl Wide for Option<BlockPos> {
    type Words = [u64; 2];

    #[inline]
    fn into_words(self) -> Self::Words {
        self.map_or([0, 0], |pos| {
            let [start, z] = pos.into_words();
            [start, z | SOME]
        })
    }

    #[inline]
    fn from_words([start, z]: Self::Words) -> Self {
        (z & SOME != 0).then(|| BlockPos::from_words([start, z]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_back_unchanged() {
        fn round_trip<T: Wide + PartialEq + fmt::Debug>(values: &[T]) {
            for value in values {
                let cell = WideCell::new(values[0]);
                assert_eq!(cell.swap(*value), values[0]);
                assert_eq!(cell.load(), *value);
            }
        }
        let low = Vector3::new(-0.5, f64::MIN, 3.25);
        let high = Vector3::new(f64::MAX, -0.0, f64::INFINITY);
        round_trip(&[low, high]);
        round_trip(&[BoundingBox {
            min: low,
            max: high,
        }]);
        round_trip(&[EntityDimensions {
            width: 0.6,
            height: 1.8,
            eye_height: 1.62,
        }]);
        let positions = [
            BlockPos::new(0, 0, 0),
            BlockPos::new(-1, -64, -30_000_000),
            BlockPos::new(i32::MIN, i32::MAX, -1),
        ];
        round_trip(&positions);
        round_trip(&[
            None,
            Some(positions[0]),
            Some(positions[1]),
            Some(positions[2]),
        ]);
    }

    #[test]
    fn readers_never_see_half_a_write() {
        const WRITES: i32 = 20_000;
        let cell = WideCell::new(Vector3::new(0.0, 0.0, 0.0));
        std::thread::scope(|scope| {
            for writer in 0..2 {
                let cell = &cell;
                scope.spawn(move || {
                    for write in 0..WRITES {
                        let value = f64::from(write * 2 + writer);
                        cell.store(Vector3::new(value, value, value));
                    }
                });
            }
            scope.spawn(|| {
                for _ in 0..WRITES {
                    let seen = cell.load();
                    assert!(seen.x == seen.y && seen.y == seen.z, "{seen:?}");
                }
            });
        });
        assert_eq!(cell.version.load(Relaxed), 4 * WRITES as u32);
    }
}
