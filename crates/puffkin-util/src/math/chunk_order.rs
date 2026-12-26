use super::vector2::Vector2;

/// Fastutil's `LongOpenHashSet` and `Long2ByteOpenHashMap`, reduced to the order they visit
/// their keys in. Vanilla ticks chunks and places overlapping structures in that order.
struct ChunkMap {
    slots: Vec<Option<i64>>,
    has_zero: bool,
    len: usize,
}

impl ChunkMap {
    /// The slots with fastutil's `DEFAULT_INITIAL_SIZE` and `DEFAULT_LOAD_FACTOR`.
    const INITIAL_SLOTS: usize = 32;

    fn new() -> Self {
        Self {
            slots: vec![None; Self::INITIAL_SLOTS],
            has_zero: false,
            len: 0,
        }
    }

    /// `HashCommon.mix`.
    const fn mix(key: i64) -> usize {
        const LONG_PHI: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut hash = key.cast_unsigned().wrapping_mul(LONG_PHI);
        hash ^= hash >> 32;
        (hash ^ (hash >> 16)) as usize
    }

    const fn place(slots: &mut [Option<i64>], key: i64) {
        let mask = slots.len() - 1;
        let mut slot = Self::mix(key) & mask;
        while slots[slot].is_some() {
            slot = (slot + 1) & mask;
        }
        slots[slot] = Some(key);
    }

    /// Adds a key that is not in the map yet.
    fn insert(&mut self, key: i64) {
        if key == 0 {
            self.has_zero = true;
        } else {
            Self::place(&mut self.slots, key);
        }
        self.len += 1;
        if self.len > self.slots.len() / 4 * 3 {
            let mut grown = vec![None; self.slots.len() * 2];
            for &key in self.slots.iter().rev().flatten() {
                Self::place(&mut grown, key);
            }
            self.slots = grown;
        }
    }

    fn keys(&self) -> impl Iterator<Item = i64> {
        self.has_zero
            .then_some(0)
            .into_iter()
            .chain(self.slots.iter().rev().flatten().copied())
    }
}

/// Vanilla `ChunkPos.pack`.
const fn pack(pos: Vector2<i32>) -> i64 {
    (pos.x as i64 & 0xFFFF_FFFF) | ((pos.y as i64) << 32)
}

/// `chunks` in the order in which vanilla's map or set returns them. Only keys that share a slot can
/// come in another order, because that depends on which of them vanilla added first.
pub fn vanilla_order(chunks: impl IntoIterator<Item = Vector2<i32>>) -> Vec<Vector2<i32>> {
    let mut map = ChunkMap::new();
    for chunk in chunks {
        map.insert(pack(chunk));
    }
    map.keys()
        .map(|key| Vector2::new(key as i32, (key >> 32) as i32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visits_chunks_like_the_java_map() {
        let square = (-2..=2).flat_map(|x| (-2..=2).map(move |z| Vector2::new(x, z)));
        // Printed by fastutil's own map, which grows at the last of these chunks.
        let expected = [
            (0, 0),
            (0, 2),
            (0, -2),
            (-1, 2),
            (-1, 1),
            (1, -2),
            (1, 2),
            (2, -2),
            (-2, 1),
            (-2, -1),
            (2, 0),
            (2, 2),
            (0, 1),
            (0, -1),
            (1, -1),
            (-1, 0),
            (-1, -1),
            (-1, -2),
            (1, 0),
            (1, 1),
            (2, -1),
            (-2, 0),
            (-2, -2),
            (-2, 2),
            (2, 1),
        ];
        assert_eq!(
            vanilla_order(square),
            expected.map(|(x, z)| Vector2::new(x, z))
        );
    }
}
