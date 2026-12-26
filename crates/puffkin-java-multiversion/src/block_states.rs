//! Block states outside of the packets this crate translates.

use puffkin_data::{Block, BlockStateId, packet::CURRENT_MC_VERSION};
use puffkin_util::version::JavaMinecraftVersion;

use crate::translate::{
    block::{direct_bits, remap_state, section_container},
    palette::{self, PaletteFormat},
    tags::BlockIds,
};

/// The block states of an older client, by the ids it uses.
pub struct ClientBlockStates {
    version: JavaMinecraftVersion,
    states: Vec<Option<BlockStateId>>,
    /// Bits per block in a section without a palette.
    pub direct_bits: u8,
}

impl ClientBlockStates {
    /// `None` for versions without a block registry that can be translated.
    #[must_use]
    pub fn new(version: JavaMinecraftVersion) -> Option<Self> {
        if version == CURRENT_MC_VERSION || !crate::supports(version) {
            return None;
        }
        let blocks = BlockIds::new(version)?;
        let mut states = Vec::new();
        // Blocks the client lacks look like another one there. That id has to stay the block
        // it really is.
        for known in [true, false] {
            for id in 0..BlockStateId::COUNT {
                let Some(state) = BlockStateId::new(id) else {
                    continue;
                };
                let block = Block::from_state_id(state).id.as_u16();
                if blocks.mapped(block).is_some() != known {
                    continue;
                }
                let client = remap_state(u32::from(id), version) as usize;
                if states.len() <= client {
                    states.resize(client + 1, None);
                }
                states[client].get_or_insert(state);
            }
        }
        Some(Self {
            version,
            states,
            direct_bits: direct_bits(version),
        })
    }

    /// Whether the version numbers blocks like the current one.
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.states.len() == usize::from(BlockStateId::COUNT)
            && (0..BlockStateId::COUNT)
                .zip(&self.states)
                .all(|(id, state)| *state == BlockStateId::new(id))
    }

    /// The current state behind a client's id.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<BlockStateId> {
        self.states.get(id as usize).copied().flatten()
    }

    /// Rewrites the block palette of a chunk section for the client.
    #[must_use]
    pub fn section_from_current(&self, mut section: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(section.len());
        palette::translate(
            &mut section,
            &mut out,
            &section_container(self.version),
            PaletteFormat::of(self.version),
        )?;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_blocks_stay_the_same_block() {
        for version in [
            JavaMinecraftVersion::V_1_20,
            JavaMinecraftVersion::V_1_21_4,
            JavaMinecraftVersion::V_26_3,
        ] {
            let states = ClientBlockStates::new(version).unwrap();
            for block in [
                &Block::AIR,
                &Block::VOID_AIR,
                &Block::STONE,
                &Block::OAK_STAIRS,
                &Block::COPPER_BLOCK,
                &Block::IRON_BARS,
                &Block::TUFF,
            ] {
                for state in block.states {
                    let client = remap_state(u32::from(state.id.as_u16()), version);
                    assert_eq!(
                        states.get(client),
                        Some(state.id),
                        "{} {version}",
                        block.name
                    );
                }
            }
        }
        let is_current = |version| ClientBlockStates::new(version).unwrap().is_current();
        assert!(is_current(JavaMinecraftVersion::V_26_4));
        assert!(!is_current(JavaMinecraftVersion::V_26_3));
        assert!(ClientBlockStates::new(CURRENT_MC_VERSION).is_none());
        assert!(ClientBlockStates::new(JavaMinecraftVersion::V_1_12_2).is_none());
    }
}
