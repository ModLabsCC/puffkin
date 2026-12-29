use std::num::NonZero;

use puffkin_util::{
    math::pool::{Pool, Weighted},
    random::{RandomGenerator, RandomImpl},
    y_offset::YOffset,
};
use tracing::warn;

#[derive(Debug)]
pub enum HeightProvider {
    Uniform(UniformHeightProvider),
    Trapezoid(TrapezoidHeightProvider),
    BiasedToBottom(BiasedToBottomHeightProvider),
    VeryBiasedToBottom(VeryBiasedToBottomHeightProvider),
    WeightedList(Vec<Weighted<Self>>),
}

impl HeightProvider {
    pub fn get(&self, random: &mut RandomGenerator, min_y: i16, height: u16) -> i32 {
        match self {
            Self::Uniform(provider) => provider.get(random, min_y, height),
            Self::Trapezoid(provider) => provider.get(random, min_y, height),
            Self::BiasedToBottom(provider) => provider.get(random, min_y, height),
            Self::VeryBiasedToBottom(provider) => provider.get(random, min_y, height),
            Self::WeightedList(distribution) => Pool::get(distribution, random)
                .map_or(i32::from(min_y), |provider| {
                    provider.get(random, min_y, height)
                }),
        }
    }
}

#[derive(Debug)]
pub struct BiasedToBottomHeightProvider {
    pub min_inclusive: YOffset,
    pub max_inclusive: YOffset,
    pub inner: i32,
}

impl BiasedToBottomHeightProvider {
    pub fn get(&self, random: &mut RandomGenerator, min_y: i16, height: u16) -> i32 {
        let min = self.min_inclusive.get_y(min_y, height);
        let max = self.max_inclusive.get_y(min_y, height);
        let range = (max - min + 1).saturating_sub(self.inner);
        if range <= 0 {
            warn!(
                "Empty height range: min={min}, max={max}, inner={}",
                self.inner
            );
            return min;
        }

        let limit = random.next_bounded_i32(range);
        random.next_bounded_i32(limit + self.inner) + min
    }
}

#[derive(Debug)]
pub struct VeryBiasedToBottomHeightProvider {
    pub min_inclusive: YOffset,
    pub max_inclusive: YOffset,
    pub inner: Option<NonZero<u32>>,
}

impl VeryBiasedToBottomHeightProvider {
    pub fn get(&self, random: &mut RandomGenerator, min_y: i16, height: u16) -> i32 {
        let min = self.min_inclusive.get_y(min_y, height);
        let max = self.max_inclusive.get_y(min_y, height);
        let inner = self.inner.map_or(1, std::num::NonZero::get) as i32;

        if max - min - inner < 0 {
            warn!("Empty height range: min={min}, max={max}, inner={inner}");
            return min;
        }

        let upper_inclusive = random.next_inbetween_i32(min + inner, max);
        let biased_upper_inclusive = random.next_inbetween_i32(min, upper_inclusive - 1);
        random.next_inbetween_i32(min, biased_upper_inclusive - 1 + inner)
    }
}

#[derive(Debug)]
pub struct UniformHeightProvider {
    pub min_inclusive: YOffset,
    pub max_inclusive: YOffset,
}

impl UniformHeightProvider {
    pub fn get(&self, random: &mut RandomGenerator, min_y: i16, height: u16) -> i32 {
        let min = self.min_inclusive.get_y(min_y, height);
        let max = self.max_inclusive.get_y(min_y, height);

        if min > max {
            // TODO: investigate why min > max occurs (e.g. min=136, max=127)
            return min;
        }

        random.next_inbetween_i32(min, max)
    }
}

#[derive(Debug)]
pub struct TrapezoidHeightProvider {
    pub min_inclusive: YOffset,
    pub max_inclusive: YOffset,
    pub plateau: Option<i32>,
}

impl TrapezoidHeightProvider {
    pub fn get(&self, random: &mut RandomGenerator, min_y: i16, height: u16) -> i32 {
        let plateau = self.plateau.unwrap_or(0);
        let i = self.min_inclusive.get_y(min_y, height);
        let j = self.max_inclusive.get_y(min_y, height);

        if i > j {
            warn!("Empty height range");
            return i;
        }

        let k = j - i;
        if plateau >= k {
            return random.next_inbetween_i32(i, j);
        }

        let l = (k - plateau) / 2;
        let m = k - l;
        i + random.next_inbetween_i32(0, m) + random.next_inbetween_i32(0, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_util::random::xoroshiro128::Xoroshiro;
    use puffkin_util::y_offset::{AboveBottom, BelowTop};

    #[test]
    fn very_biased_to_bottom_parity() {
        let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(12345));
        let provider = VeryBiasedToBottomHeightProvider {
            min_inclusive: YOffset::AboveBottom(AboveBottom { above_bottom: 10 }),
            max_inclusive: YOffset::BelowTop(BelowTop { below_top: 10 }),
            inner: NonZero::new(8),
        };

        // Nether height 128, min_y 0 -> min = 10, max = 118
        for _ in 0..1000 {
            let y = provider.get(&mut random, 0, 128);
            assert!((10..=118).contains(&y), "y out of bounds: {y}");
        }

        // Empty height range
        let empty_provider = VeryBiasedToBottomHeightProvider {
            min_inclusive: YOffset::AboveBottom(AboveBottom { above_bottom: 100 }),
            max_inclusive: YOffset::AboveBottom(AboveBottom { above_bottom: 10 }),
            inner: NonZero::new(8),
        };
        assert_eq!(empty_provider.get(&mut random, 0, 128), 100);
    }
}
