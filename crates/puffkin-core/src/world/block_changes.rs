//! Block changes that clients don't know yet.

use puffkin_data::BlockStateId;
use puffkin_util::math::{
    position::{BlockPos, chunk_section_from_pos},
    section_bits::SectionBits,
    vector3::Vector3,
};
use rustc_hash::FxHashMap;

/// The newest state of each changed block, by chunk section like the packets.
#[derive(Default)]
pub(super) struct BlockChanges {
    sections: FxHashMap<Vector3<i32>, Box<SectionChanges>>,
}

pub(super) struct SectionChanges {
    changed: SectionBits,
    states: [BlockStateId; SectionBits::BLOCKS],
}

impl BlockChanges {
    pub(super) fn insert(&mut self, pos: &BlockPos, state: BlockStateId) {
        let section = self
            .sections
            .entry(chunk_section_from_pos(pos))
            .or_insert_with(|| {
                Box::new(SectionChanges {
                    changed: SectionBits::EMPTY,
                    states: [BlockStateId::AIR; SectionBits::BLOCKS],
                })
            });
        let index = SectionBits::index(pos);
        section.changed.insert(index);
        section.states[index] = state;
    }

    /// Changes the state of a block that is there.
    pub(super) fn update(&mut self, pos: &BlockPos, state: BlockStateId) {
        if let Some(section) = self.sections.get_mut(&chunk_section_from_pos(pos)) {
            // The states of the others aren't used.
            section.states[SectionBits::index(pos)] = state;
        }
    }

    pub(super) fn remove(&mut self, pos: &BlockPos) -> Option<BlockStateId> {
        let section = self.sections.get_mut(&chunk_section_from_pos(pos))?;
        let index = SectionBits::index(pos);
        section.changed.remove(index).then(|| section.states[index])
    }

    /// Takes all changes out, sorted by chunk.
    pub(super) fn take(&mut self) -> Vec<(Vector3<i32>, Box<SectionChanges>)> {
        let mut sections: Vec<_> = self.sections.drain().collect();
        sections.retain(|(_, changes)| !changes.changed.is_empty());
        sections.sort_unstable_by_key(|(section, _)| (section.x, section.z, section.y));
        sections
    }
}

impl SectionChanges {
    pub(super) fn iter(
        &self,
        section: Vector3<i32>,
    ) -> impl Iterator<Item = (BlockPos, BlockStateId)> + '_ {
        self.changed
            .iter()
            .map(move |index| (SectionBits::position(section, index), self.states[index]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_come_out_by_section_with_their_newest_state() {
        let state = |id| BlockStateId::new(id).unwrap();
        let mut changes = BlockChanges::default();
        let (a, b, c) = (
            BlockPos::new(40, 3, -1),
            BlockPos::new(-1, 70, 5),
            BlockPos::new(-2, 70, 5),
        );
        changes.insert(&a, state(1));
        changes.insert(&b, state(2));
        changes.insert(&b, state(3));
        changes.insert(&c, state(4));
        changes.update(&a, state(5));
        // It isn't there, so clients don't have to know.
        changes.update(&a.up(), state(6));
        assert_eq!(changes.remove(&c), Some(state(4)));
        assert_eq!(changes.remove(&c), None);
        let taken: Vec<Vec<_>> = changes
            .take()
            .iter()
            .map(|(section, changes)| changes.iter(*section).collect())
            .collect();
        assert_eq!(taken, [vec![(b, state(3))], vec![(a, state(5))]]);
        assert!(changes.take().is_empty());
    }
}
