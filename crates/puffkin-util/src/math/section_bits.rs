//! One bit for each block of a chunk section.

use super::{position::BlockPos, vector3::Vector3};

const WORDS: usize = SectionBits::BLOCKS / u64::BITS as usize;

/// A set of blocks in a chunk section. Smaller and faster than a hash set once there are many.
#[derive(Clone)]
pub struct SectionBits {
    words: [u64; WORDS],
    count: usize,
}

impl SectionBits {
    /// How many blocks a section has.
    pub const BLOCKS: usize = 16 * 16 * 16;

    pub const EMPTY: Self = Self {
        words: [0; WORDS],
        count: 0,
    };

    /// The number of the block at `pos` in its section.
    #[must_use]
    pub const fn index(pos: &BlockPos) -> usize {
        ((pos.0.y as usize & 15) << 8) | ((pos.0.z as usize & 15) << 4) | (pos.0.x as usize & 15)
    }

    /// The block with the number `index` in `section`.
    #[must_use]
    pub const fn position(section: Vector3<i32>, index: usize) -> BlockPos {
        BlockPos::new(
            section.x * 16 + (index & 15) as i32,
            section.y * 16 + (index >> 8) as i32,
            section.z * 16 + (index >> 4 & 15) as i32,
        )
    }

    const fn bit(index: usize) -> (usize, u64) {
        (
            index / u64::BITS as usize,
            1 << (index % u64::BITS as usize),
        )
    }

    #[must_use]
    pub const fn contains(&self, index: usize) -> bool {
        let (word, bit) = Self::bit(index);
        self.words[word] & bit != 0
    }

    /// Returns whether it wasn't there yet.
    pub const fn insert(&mut self, index: usize) -> bool {
        let (word, bit) = Self::bit(index);
        let is_new = self.words[word] & bit == 0;
        self.words[word] |= bit;
        self.count += is_new as usize;
        is_new
    }

    /// Returns whether it was there.
    pub const fn remove(&mut self, index: usize) -> bool {
        let (word, bit) = Self::bit(index);
        let was_there = self.words[word] & bit != 0;
        self.words[word] &= !bit;
        self.count -= was_there as usize;
        was_there
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(word, &bits)| {
            std::iter::successors(Some(bits), |bits| Some(bits & bits.wrapping_sub(1)))
                .take_while(|&bits| bits != 0)
                .map(move |bits| word * u64::BITS as usize + bits.trailing_zeros() as usize)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::position::chunk_section_from_pos;

    #[test]
    fn every_block_of_a_section_has_its_own_bit() {
        let mut bits = SectionBits::EMPTY;
        let section = Vector3::new(-1, -4, 2);
        let mut positions = Vec::new();
        for y in -64..-48 {
            for z in 32..48 {
                for x in -16..0 {
                    let pos = BlockPos::new(x, y, z);
                    assert_eq!(chunk_section_from_pos(&pos), section);
                    assert!(bits.insert(SectionBits::index(&pos)));
                    assert!(!bits.insert(SectionBits::index(&pos)));
                    positions.push(pos);
                }
            }
        }
        let found: Vec<_> = bits
            .iter()
            .map(|index| SectionBits::position(section, index))
            .collect();
        assert_eq!(found, positions);

        let gone = SectionBits::index(&positions[1000]);
        assert!(bits.remove(gone));
        assert!(!bits.remove(gone));
        assert!(!bits.contains(gone));
        assert!(!bits.iter().any(|index| index == gone));
        assert_eq!(bits.len(), SectionBits::BLOCKS - 1);
    }
}
