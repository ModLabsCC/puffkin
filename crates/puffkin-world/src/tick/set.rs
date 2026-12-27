//! Which blocks or fluids have a tick.

use std::hash::Hash;

use puffkin_util::math::{
    position::{BlockPos, chunk_section_from_pos},
    section_bits::SectionBits,
    vector3::Vector3,
};
use rustc_hash::FxHashMap;

/// A set of blocks of a certain type, with one bit for each in the sections that have any. Large
/// machines ask it several times per tick, for blocks that are close together.
pub struct TickSet<T> {
    sections: FxHashMap<(Vector3<i32>, T), Box<SectionBits>>,
    /// An empty section, so that a small clock doesn't allocate one for each tick.
    spare: Option<Box<SectionBits>>,
    len: usize,
}

impl<T> Default for TickSet<T> {
    fn default() -> Self {
        Self {
            sections: FxHashMap::default(),
            spare: None,
            len: 0,
        }
    }
}

impl<T: Hash + Eq> TickSet<T> {
    /// Returns whether it wasn't there yet.
    pub fn insert(&mut self, pos: &BlockPos, value: T) -> bool {
        let spare = &mut self.spare;
        let is_new = self
            .sections
            .entry((chunk_section_from_pos(pos), value))
            .or_insert_with(|| spare.take().unwrap_or_else(|| Box::new(SectionBits::EMPTY)))
            .insert(SectionBits::index(pos));
        self.len += usize::from(is_new);
        is_new
    }

    pub fn remove(&mut self, pos: &BlockPos, value: T) {
        let key = (chunk_section_from_pos(pos), value);
        let Some(section) = self.sections.get_mut(&key) else {
            return;
        };
        self.len -= usize::from(section.remove(SectionBits::index(pos)));
        if section.is_empty() {
            self.spare = self.sections.remove(&key);
        }
    }

    pub fn contains(&self, pos: &BlockPos, value: T) -> bool {
        self.sections
            .get(&(chunk_section_from_pos(pos), value))
            .is_some_and(|section| section.contains(SectionBits::index(pos)))
    }

    pub fn clear(&mut self) {
        self.sections.clear();
        self.len = 0;
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_differ_by_position_and_type() {
        let mut set = TickSet::default();
        // The same place in different sections, and a place far outside of the world.
        let positions = [
            (1, 2, 3),
            (17, 2, 3),
            (1, -14, 3),
            (1, 2, -13),
            (1, 90_000, 3),
        ]
        .map(|(x, y, z)| BlockPos::new(x, y, z));
        for (count, pos) in positions.iter().enumerate() {
            assert_eq!(set.len(), 2 * count);
            assert!(!set.contains(pos, 'a'));
            assert!(set.insert(pos, 'a'));
            assert!(!set.insert(pos, 'a'));
            assert!(!set.contains(pos, 'b'));
            assert!(set.insert(pos, 'b'));
        }
        set.remove(&positions[0], 'a');
        set.remove(&positions[0], 'a');
        assert!(!set.contains(&positions[0], 'a'));
        assert!(set.contains(&positions[0], 'b'));
        assert_eq!(set.len(), 9);
        // The section it got back is empty.
        assert!(set.insert(&positions[0].up(), 'c'));
        assert!(!set.contains(&positions[0], 'c'));
        set.clear();
        assert!(set.is_empty() && !set.contains(&positions[1], 'a'));
    }
}
