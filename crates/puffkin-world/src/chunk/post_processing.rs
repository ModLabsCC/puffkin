//! Vanilla's `ChunkAccess.postProcessing`: positions that adapt to their surroundings once the
//! chunks around them are complete. Until then they are part of the tags a chunk is saved with.

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::position::BlockPos;

use super::{CHUNK_WIDTH, ChunkData, io::Dirtiable};

const TAG: &str = "PostProcessing";

/// Vanilla `ProtoChunk.packOffsetCoordinates`.
const fn pack(pos: &BlockPos) -> NbtTag {
    let packed = pos.0.x & 15 | (pos.0.y & 15) << 4 | (pos.0.z & 15) << 8;
    NbtTag::Short(packed as i16)
}

/// Saves the positions of each section in the order they were marked.
pub fn store(tags: &mut NbtCompound, marked: &[BlockPos], min_y: i32, height: u16) {
    if marked.is_empty() {
        return;
    }
    let mut sections = vec![Vec::new(); usize::from(height) / CHUNK_WIDTH];
    for pos in marked {
        let section = (pos.0.y - min_y) as usize / CHUNK_WIDTH;
        sections[section].push(pack(pos));
    }
    tags.put_list(TAG, sections.into_iter().map(NbtTag::List).collect());
}

/// Removes the positions from the tags, section by section from the bottom.
pub fn take(tags: &mut NbtCompound, chunk: &ChunkData) -> Vec<BlockPos> {
    let Some(NbtTag::List(sections)) = tags.child_tags.remove(TAG) else {
        return Vec::new();
    };
    let mut marked = Vec::new();
    for (section, positions) in (0..).zip(sections) {
        let NbtTag::List(positions) = positions else {
            continue;
        };
        let start = BlockPos::new(
            chunk.x * 16,
            chunk.section.min_y + section * 16,
            chunk.z * 16,
        );
        marked.extend(
            positions
                .iter()
                .filter_map(NbtTag::extract_short)
                .map(|packed| {
                    let packed = i32::from(packed);
                    start.add(packed & 15, packed >> 4 & 15, packed >> 8 & 15)
                }),
        );
    }
    marked
}

impl ChunkData {
    /// Whether positions of the chunk still wait for vanilla's `postProcessGeneration`.
    #[must_use]
    pub fn needs_post_processing(&self) -> bool {
        self.preserved_tags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_list(TAG)
            .into_iter()
            .flatten()
            .filter_map(NbtTag::extract_list)
            .any(|marked| !marked.is_empty())
    }

    /// Marks one more position, unless it already is.
    pub fn mark_for_post_processing(&self, pos: BlockPos) {
        let section = (pos.0.y - self.section.min_y) as usize / CHUNK_WIDTH;
        let mut tags = self
            .preserved_tags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if tags
            .get_list(TAG)
            .is_none_or(|sections| sections.len() != self.section.count)
        {
            tags.put_list(TAG, vec![NbtTag::List(Vec::new()); self.section.count]);
        }
        let Some(NbtTag::List(sections)) = tags.child_tags.get_mut(TAG) else {
            return;
        };
        if let Some(NbtTag::List(marked)) = sections.get_mut(section)
            && !marked.contains(&pack(&pos))
        {
            marked.push(pack(&pos));
            drop(tags);
            self.mark_dirty(true);
        }
    }

    /// Takes those positions in the order vanilla looks at them.
    #[must_use]
    pub fn take_post_processing(&self) -> Vec<BlockPos> {
        let marked = take(
            &mut self
                .preserved_tags
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            self,
        );
        self.mark_dirty(true);
        marked
    }
}
