use super::{MemoryModuleId, types};

/// A set of memory types.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct MemorySet(u128);

const _: () = assert!(types::MEMORY_TYPE_COUNT <= u128::BITS as usize);

impl MemorySet {
    const fn bit(id: MemoryModuleId) -> u128 {
        1 << id.index()
    }

    #[must_use]
    pub const fn contains(self, id: MemoryModuleId) -> bool {
        self.0 & Self::bit(id) != 0
    }

    pub const fn insert(&mut self, id: MemoryModuleId) {
        self.0 |= Self::bit(id);
    }

    pub const fn remove(&mut self, id: MemoryModuleId) {
        self.0 &= !Self::bit(id);
    }

    #[must_use]
    pub const fn contains_all(self, other: Self) -> bool {
        other.0 & !self.0 == 0
    }

    #[must_use]
    pub const fn contains_any(self, other: Self) -> bool {
        other.0 & self.0 != 0
    }

    pub fn iter(self) -> impl Iterator<Item = MemoryModuleId> {
        let mut left = self.0;
        std::iter::from_fn(move || {
            let index = left.trailing_zeros();
            // Clears the lowest one.
            left &= left.checked_sub(1)?;
            Some(MemoryModuleId::new(index as u8))
        })
    }
}
