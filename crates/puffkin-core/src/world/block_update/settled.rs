//! Positions where another neighbour update does nothing.
//!
//! One dust that changes sends 42 updates to 25 positions, and nearly all of them only find out
//! that the power there is still right.

use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

use crate::world::surroundings::REACH;

/// Positions share a slot if they are this far apart, so that those of one circuit rarely do.
const SIZE: Vector3<i32> = Vector3::new(16, 8, 16);
const SLOTS: usize = (SIZE.x * SIZE.y * SIZE.z) as usize;

const fn slot(position: Vector3<i32>) -> usize {
    let (x, y, z) = (
        position.x & (SIZE.x - 1),
        position.y & (SIZE.y - 1),
        position.z & (SIZE.z - 1),
    );
    ((y * SIZE.z + z) * SIZE.x + x) as usize
}

/// Holds for one world and until a block at most [`REACH`] steps away changes.
pub(super) struct Settled {
    /// The position in each slot and the round it was added in. Empty until the first use.
    slots: Vec<(BlockPos, u32)>,
    /// Entries of other rounds are outdated.
    round: u32,
    /// The world's count of block changes that the entries are up to date with.
    changes: u64,
}

impl Settled {
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            round: 1,
            changes: 0,
        }
    }

    /// Forgets all positions. The next ones are added at `changes`.
    pub fn restart(&mut self, changes: u64) {
        self.changes = changes;
        if self.slots.is_empty() {
            return;
        }
        self.round = self.round.checked_add(1).unwrap_or_else(|| {
            self.slots.clear();
            1
        });
    }

    /// Adds a position that was looked at after the last call of any of these methods.
    pub fn insert(&mut self, position: &BlockPos, changes: u64) {
        if self.changes != changes {
            // Another thread changed a block, maybe one that was already looked at.
            self.restart(changes);
            return;
        }
        if self.slots.is_empty() {
            self.slots.resize(SLOTS, (BlockPos::ZERO, 0));
        }
        self.slots[slot(position.0)] = (*position, self.round);
    }

    pub fn contains(&mut self, position: &BlockPos, changes: u64) -> bool {
        if self.slots.get(slot(position.0)) != Some(&(*position, self.round)) {
            return false;
        }
        if self.changes != changes {
            self.restart(changes);
            return false;
        }
        true
    }

    /// This thread changed the block at `position` when `changes` blocks had changed before.
    pub fn block_changed(&mut self, position: &BlockPos, changes: u64) {
        if self.changes != changes {
            return;
        }
        self.changes += 1;
        if self.slots.is_empty() {
            return;
        }
        for y in -REACH..=REACH {
            let reach_z = REACH - y.abs();
            for z in -reach_z..=reach_z {
                let reach_x = reach_z - z.abs();
                for x in -reach_x..=reach_x {
                    self.slots[slot(position.0.add_raw(x, y, z))].1 = 0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_is_settled_until_a_block_near_it_changes() {
        let mut settled = Settled::new();
        let position = BlockPos::new(-1, 64, 15);
        assert!(!settled.contains(&position, 0));
        settled.insert(&position, 0);
        assert!(settled.contains(&position, 0));
        // Shares the slot.
        assert!(!settled.contains(&BlockPos::new(15, 64, 15), 0));

        settled.block_changed(&BlockPos::new(1, 65, 15), 0);
        assert!(settled.contains(&position, 1));
        settled.block_changed(&BlockPos::new(0, 65, 15), 1);
        assert!(!settled.contains(&position, 2));
    }

    #[test]
    fn changes_of_other_threads_unsettle_everything() {
        let mut settled = Settled::new();
        let (position, far) = (BlockPos::new(1, 64, 1), BlockPos::new(100, 64, 100));
        settled.insert(&position, 0);
        assert!(!settled.contains(&position, 1));

        settled.insert(&position, 1);
        // The change of another thread comes before the own one.
        settled.block_changed(&far, 2);
        assert!(!settled.contains(&position, 3));

        // It came while the position was looked at.
        settled.insert(&position, 4);
        assert!(!settled.contains(&position, 4));

        settled.insert(&position, 4);
        settled.restart(4);
        assert!(!settled.contains(&position, 4));
    }
}
