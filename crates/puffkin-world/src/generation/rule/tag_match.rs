use puffkin_data::{BlockStateId, loaded_tags::HolderSet};

#[derive(Debug)]
pub struct TagMatchRuleTest {
    pub tag: HolderSet,
}

impl TagMatchRuleTest {
    #[must_use]
    pub fn test(&self, state: BlockStateId) -> bool {
        self.tag.contains(state.to_block_id().as_u16())
    }
}
