//! What the config allows.

use std::{collections::HashSet, sync::Arc};

use puffkin_command::{
    argument_types::{argument_type::ArgumentType, block_predicate::BlockPredicateArgumentType},
    string_reader::StringReader,
};
use puffkin_config::AxiomConfig;
use puffkin_core::command::context::command_source::CommandSource;
use puffkin_data::{Block, BlockStateId, entity::EntityType};
use rustc_hash::{FxBuildHasher, FxHashSet};
use tracing::warn;

use crate::wire::BlockSet;

/// The lists of the config in a form that is quick to check.
pub struct Rules {
    allowed_worlds: HashSet<String>,
    blocked_worlds: HashSet<String>,
    allowed_entities: FxHashSet<u16>,
    blocked_entities: FxHashSet<u16>,
    pub disallowed_blocks: Arc<BlockSet>,
}

impl Rules {
    pub fn new(config: &AxiomConfig) -> Self {
        Self {
            allowed_worlds: names(&config.allowed_worlds).collect(),
            blocked_worlds: names(&config.blocked_worlds).collect(),
            allowed_entities: entities(&config.allowed_entities),
            blocked_entities: entities(&config.blocked_entities),
            disallowed_blocks: Arc::new(blocks(&config.disallowed_blocks)),
        }
    }

    pub fn allows_world(&self, name: &str) -> bool {
        (self.allowed_worlds.is_empty() || self.allowed_worlds.contains(name))
            && !self.blocked_worlds.contains(name)
    }

    /// Players are never entities one can edit.
    pub fn allows_entity(&self, entity_type: &EntityType) -> bool {
        entity_type != &EntityType::PLAYER
            && (self.allowed_entities.is_empty() || self.allowed_entities.contains(&entity_type.id))
            && !self.blocked_entities.contains(&entity_type.id)
    }
}

fn names(list: &[String]) -> impl Iterator<Item = String> + '_ {
    list.iter().map(|name| {
        if name.contains(':') {
            name.clone()
        } else {
            format!("minecraft:{name}")
        }
    })
}

pub fn entity_type(name: &str) -> Option<&'static EntityType> {
    EntityType::from_name(name.strip_prefix("minecraft:").unwrap_or(name))
}

fn entities(list: &[String]) -> FxHashSet<u16> {
    list.iter()
        .filter_map(|name| {
            let entity_type = entity_type(name);
            if entity_type.is_none() {
                warn!("Unknown entity '{name}' in the Axiom config");
            }
            entity_type.map(|entity_type| entity_type.id)
        })
        .collect()
}

fn blocks(list: &[String]) -> BlockSet {
    let mut disallowed = BlockSet::with_hasher(FxBuildHasher);
    for name in list {
        let predicate = ArgumentType::<CommandSource>::parse(
            &BlockPredicateArgumentType,
            &mut StringReader::new(name.as_str()),
        );
        let Ok(predicate) = predicate else {
            warn!("Unknown block '{name}' in the Axiom config");
            continue;
        };
        disallowed.extend(
            (0..BlockStateId::COUNT)
                .filter_map(BlockStateId::new)
                .filter(|state| predicate.test(*state, || None)),
        );
    }
    // Breaking blocks always works.
    disallowed.remove(&Block::AIR.default_state.id);
    disallowed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(change: impl FnOnce(&mut AxiomConfig)) -> Rules {
        let mut config = AxiomConfig::default();
        change(&mut config);
        Rules::new(&config)
    }

    #[test]
    fn blocks_can_be_limited_to_some_states() {
        let rules = rules(|config| {
            config.disallowed_blocks = vec![
                "minecraft:oak_slab[waterlogged=true]".to_string(),
                "tnt".to_string(),
                "minecraft:nothing".to_string(),
            ];
        });
        // Top, bottom and double slabs, stable and unstable TNT.
        assert_eq!(rules.disallowed_blocks.len(), 5);
        let default = Block::OAK_SLAB.default_state.id;
        assert!(!rules.disallowed_blocks.contains(&default));
    }

    #[test]
    fn blocked_entries_win_over_allowed_ones() {
        let rules = rules(|config| {
            config.allowed_worlds = vec!["overworld".to_string(), "minecraft:the_end".to_string()];
            config.blocked_worlds = vec!["the_end".to_string()];
            config.blocked_entities = vec!["minecraft:wither".to_string()];
        });
        assert!(rules.allows_world("minecraft:overworld"));
        assert!(!rules.allows_world("minecraft:the_nether"));
        assert!(!rules.allows_world("minecraft:the_end"));
        assert!(rules.allows_entity(&EntityType::PIG));
        assert!(!rules.allows_entity(&EntityType::WITHER));
        assert!(!rules.allows_entity(&EntityType::PLAYER));
    }
}
