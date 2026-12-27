use puffkin_util::math::position::BlockPos;

type Entry = (i32, BlockPos);

/// A hash set of [`BlockPos`] with the iteration order of `java.util.HashSet<BlockPos>`.
///
/// Vanilla consumes random numbers while it iterates over such sets.
#[derive(Clone, Debug)]
pub struct JavaBlockPosHashSet {
    buckets: Vec<Bucket>,
    len: usize,
}

impl Default for JavaBlockPosHashSet {
    fn default() -> Self {
        Self::new()
    }
}

impl JavaBlockPosHashSet {
    const DEFAULT_INITIAL_CAPACITY: usize = 16;
    /// A bucket with more entries becomes a tree.
    const TREEIFY_THRESHOLD: usize = 8;
    /// A tree with at most this many entries becomes a list again when the table grows.
    const UNTREEIFY_THRESHOLD: usize = 6;
    /// A smaller table grows instead of getting its first tree.
    const MIN_TREEIFY_CAPACITY: usize = 64;

    #[must_use]
    pub fn new() -> Self {
        Self {
            buckets: vec![Bucket::default(); Self::DEFAULT_INITIAL_CAPACITY],
            len: 0,
        }
    }

    const fn hash(pos: BlockPos) -> i32 {
        let h = pos
            .0
            .y
            .wrapping_add(pos.0.z.wrapping_mul(31))
            .wrapping_mul(31)
            .wrapping_add(pos.0.x);
        h ^ ((h as u32 >> 16) as i32)
    }

    const fn index(&self, hash: i32) -> usize {
        hash as usize & (self.buckets.len() - 1)
    }

    pub fn insert(&mut self, pos: BlockPos) -> bool {
        if self.contains(&pos) {
            return false;
        }
        let hash = Self::hash(pos);
        let index = self.index(hash);
        let bucket = &mut self.buckets[index];
        bucket.push((hash, pos));
        if bucket.tree.is_none() && bucket.entries.len() > Self::TREEIFY_THRESHOLD {
            if self.buckets.len() < Self::MIN_TREEIFY_CAPACITY {
                self.resize();
            } else {
                self.buckets[index].treeify();
            }
        }
        self.len += 1;
        if self.len > self.buckets.len() / 4 * 3 {
            self.resize();
        }
        true
    }

    #[must_use]
    pub fn contains(&self, pos: &BlockPos) -> bool {
        self.buckets[self.index(Self::hash(*pos))]
            .entries
            .iter()
            .any(|(_, entry)| entry == pos)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    pub fn iter(&self) -> impl Iterator<Item = &BlockPos> {
        self.buckets
            .iter()
            .flat_map(|bucket| bucket.entries.iter().map(|(_, pos)| pos))
    }

    #[must_use]
    pub fn into_vec(self) -> Vec<BlockPos> {
        let mut positions = Vec::with_capacity(self.len);
        positions.extend(self.iter());
        positions
    }

    fn resize(&mut self) {
        let old_capacity = self.buckets.len();
        let mut upper = Vec::with_capacity(old_capacity);
        for bucket in &mut self.buckets {
            upper.push(bucket.split_off(old_capacity));
        }
        self.buckets.append(&mut upper);
    }
}

impl FromIterator<BlockPos> for JavaBlockPosHashSet {
    fn from_iter<T: IntoIterator<Item = BlockPos>>(iter: T) -> Self {
        let mut set = Self::new();
        for pos in iter {
            set.insert(pos);
        }
        set
    }
}

impl IntoIterator for JavaBlockPosHashSet {
    type Item = BlockPos;
    type IntoIter = std::vec::IntoIter<BlockPos>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

#[derive(Clone, Debug, Default)]
struct Bucket {
    /// In iteration order.
    entries: Vec<Entry>,
    /// Only decides where in `entries` a new one goes.
    tree: Option<Box<HashTree>>,
}

impl Bucket {
    fn push(&mut self, entry: Entry) {
        let Some(tree) = &mut self.tree else {
            self.entries.push(entry);
            return;
        };
        let parent = tree.insert(entry.0);
        let index = parent.map_or(0, |parent| self.index_of(parent) + 1);
        self.entries.insert(index, entry);
        self.move_root_to_front();
    }

    fn treeify(&mut self) {
        let mut tree = HashTree::default();
        for (hash, _) in &self.entries {
            tree.insert(*hash);
        }
        self.tree = Some(Box::new(tree));
        self.move_root_to_front();
    }

    fn move_root_to_front(&mut self) {
        if let Some(root) = self.tree.as_ref().and_then(|tree| tree.root_hash()) {
            let index = self.index_of(root);
            self.entries[..=index].rotate_right(1);
        }
    }

    fn index_of(&self, hash: i32) -> usize {
        self.entries
            .iter()
            .position(|(entry, _)| *entry == hash)
            .unwrap_or_default()
    }

    /// Takes the entries whose hash has the given bit out of this bucket.
    fn split_off(&mut self, bit: usize) -> Self {
        let is_upper = |(hash, _): &Entry| *hash as usize & bit != 0;
        let upper_len = self.entries.iter().filter(|entry| is_upper(entry)).count();
        let mut upper = Self::default();
        let was_tree = self.tree.is_some();
        if upper_len == self.entries.len() {
            std::mem::swap(self, &mut upper);
        } else if upper_len > 0 {
            self.tree = None;
            upper.entries.reserve_exact(upper_len);
            self.entries.retain(|entry| {
                let is_upper = is_upper(entry);
                if is_upper {
                    upper.entries.push(*entry);
                }
                !is_upper
            });
        }
        for bucket in [&mut *self, &mut upper] {
            if bucket.entries.len() <= JavaBlockPosHashSet::UNTREEIFY_THRESHOLD {
                bucket.tree = None;
            } else if was_tree && bucket.tree.is_none() {
                // A tree that stayed in one piece is kept as it is.
                bucket.treeify();
            }
        }
        upper
    }
}

/// The red-black tree of a `java.util.HashMap` bucket.
///
/// Positions with the same hash are at least 31 blocks apart. Vanilla orders them by their
/// memory address then, so there is no order to reproduce.
#[derive(Clone, Debug, Default)]
struct HashTree {
    nodes: Vec<HashTreeNode>,
    root: Option<usize>,
}

#[derive(Clone, Debug)]
struct HashTreeNode {
    hash: i32,
    parent: Option<usize>,
    children: [Option<usize>; 2],
    red: bool,
}

impl HashTree {
    const LEFT: usize = 0;
    const RIGHT: usize = 1;

    fn root_hash(&self) -> Option<i32> {
        self.root.map(|root| self.nodes[root].hash)
    }

    /// Adds a hash and returns the one it was first attached to.
    fn insert(&mut self, hash: i32) -> Option<i32> {
        let mut parent = None;
        let mut side = Self::LEFT;
        let mut next = self.root;
        while let Some(node) = next {
            side = usize::from(hash > self.nodes[node].hash);
            parent = Some(node);
            next = self.nodes[node].children[side];
        }

        let new = self.nodes.len();
        self.nodes.push(HashTreeNode {
            hash,
            parent,
            children: [None; 2],
            red: true,
        });
        if let Some(parent) = parent {
            self.nodes[parent].children[side] = Some(new);
        } else {
            self.root = Some(new);
        }
        self.balance_insertion(new);
        parent.map(|parent| self.nodes[parent].hash)
    }

    fn balance_insertion(&mut self, mut node: usize) {
        while let Some(mut parent) = self.nodes[node].parent {
            let Some(grandparent) = self.nodes[parent].parent else {
                break;
            };
            if !self.nodes[parent].red {
                break;
            }
            let side = self.side_of(parent, grandparent);
            let uncle = self.nodes[grandparent].children[1 - side];
            if let Some(uncle) = uncle.filter(|uncle| self.nodes[*uncle].red) {
                self.nodes[uncle].red = false;
                self.nodes[parent].red = false;
                self.nodes[grandparent].red = true;
                node = grandparent;
                continue;
            }
            if self.side_of(node, parent) != side {
                self.rotate(parent, side);
                parent = node;
            }
            self.nodes[parent].red = false;
            self.nodes[grandparent].red = true;
            self.rotate(grandparent, 1 - side);
            break;
        }
        if let Some(root) = self.root {
            self.nodes[root].red = false;
        }
    }

    fn side_of(&self, node: usize, parent: usize) -> usize {
        usize::from(self.nodes[parent].children[Self::RIGHT] == Some(node))
    }

    /// Moves a node down to the given side. Its child on the other side takes its place.
    fn rotate(&mut self, node: usize, side: usize) {
        let Some(child) = self.nodes[node].children[1 - side] else {
            return;
        };
        let inner = self.nodes[child].children[side];
        self.nodes[node].children[1 - side] = inner;
        if let Some(inner) = inner {
            self.nodes[inner].parent = Some(node);
        }
        let parent = self.nodes[node].parent;
        self.nodes[child].parent = parent;
        if let Some(parent) = parent {
            let node_side = self.side_of(node, parent);
            self.nodes[parent].children[node_side] = Some(child);
        } else {
            self.root = Some(child);
        }
        self.nodes[child].children[side] = Some(node);
        self.nodes[node].parent = Some(child);
    }
}

#[cfg(test)]
mod tests {
    use super::JavaBlockPosHashSet;
    use puffkin_util::math::position::BlockPos;

    /// The expected order comes from `java.util.HashSet` in `OpenJDK` 25.
    #[test]
    fn long_buckets_keep_the_order_of_java() {
        let mut set = JavaBlockPosHashSet::new();
        for x in 0..=8 {
            for z in 0..=8 {
                if (x + z) % 2 == 0 {
                    set.insert(BlockPos::new(x, 0, z));
                }
            }
        }

        let order: Vec<_> = set.iter().map(|pos| (pos.0.x, pos.0.z)).collect();
        #[rustfmt::skip]
        let expected = [
            (0, 0), (0, 2), (1, 1), (2, 0), (0, 4), (1, 3), (2, 2), (3, 1), (4, 0), (0, 6), (1, 5),
            (2, 4), (3, 3), (4, 2), (5, 1), (6, 0), (3, 5), (0, 8), (1, 7), (2, 6), (4, 4), (5, 3),
            (6, 2), (7, 1), (8, 0), (2, 8), (3, 7), (4, 6), (5, 5), (6, 4), (7, 3), (8, 2), (4, 8),
            (5, 7), (6, 6), (7, 5), (8, 4), (6, 8), (7, 7), (8, 6), (8, 8),
        ];
        assert_eq!(order, expected);
    }
}
