//! What a plugin shows only to players. It ends with the plugin.

use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

use puffkin_core::entity::{
    EntityBase,
    player::{Player, entity_texts::EntityText, sidebar::Sidebar},
};
use uuid::Uuid;

/// Entries that are kept before the first look for those that are gone.
const MIN_PRUNED_AT: usize = 64;

type View = (Weak<Player>, Weak<dyn EntityBase>);

pub struct Views {
    shown_entities: HashMap<Uuid, Weak<dyn EntityBase>>,
    /// Players who see an entity in another way than everyone else, by the UUIDs of both.
    changed: HashMap<(Uuid, Uuid), View>,
    sidebars: Vec<Weak<Sidebar>>,
    pruned_at: usize,
}

impl Default for Views {
    fn default() -> Self {
        Self {
            shown_entities: HashMap::new(),
            changed: HashMap::new(),
            sidebars: Vec::new(),
            pruned_at: MIN_PRUNED_AT,
        }
    }
}

impl Views {
    pub fn add_shown_entity(&mut self, entity: &Arc<dyn EntityBase>) {
        self.prune();
        let uuid = entity.get_entity().entity_uuid;
        self.shown_entities.insert(uuid, Arc::downgrade(entity));
    }

    pub fn add_changed(&mut self, player: &Arc<Player>, entity: &Arc<dyn EntityBase>) {
        self.prune();
        let key = (player.gameprofile.id, entity.get_entity().entity_uuid);
        let view = (Arc::downgrade(player), Arc::downgrade(entity));
        self.changed.insert(key, view);
    }

    pub fn add_sidebar(&mut self, sidebar: &Arc<Sidebar>) {
        self.prune();
        self.sidebars.push(Arc::downgrade(sidebar));
    }

    fn len(&self) -> usize {
        self.shown_entities.len() + self.changed.len() + self.sidebars.len()
    }

    fn prune(&mut self) {
        if self.len() < self.pruned_at {
            return;
        }
        (self.shown_entities).retain(|_, entity| entity.strong_count() > 0);
        (self.changed).retain(|_, (player, _)| player.strong_count() > 0);
        self.sidebars.retain(|sidebar| sidebar.strong_count() > 0);
        self.pruned_at = (self.len() * 2).max(MIN_PRUNED_AT);
    }
}

impl Drop for Views {
    fn drop(&mut self) {
        for sidebar in self.sidebars.iter().filter_map(Weak::upgrade) {
            sidebar.hide_from_all();
        }
        for entity in self.shown_entities.values().filter_map(Weak::upgrade) {
            entity.get_entity().remove();
        }
        for ((_, uuid), (player, entity)) in &self.changed {
            let Some(player) = player.upgrade() else {
                continue;
            };
            // It can be saved with its chunk and come back.
            let Some(entity) = entity.upgrade() else {
                player.forget_entity(uuid);
                continue;
            };
            for text in [
                EntityText::Name,
                EntityText::Description,
                EntityText::Display,
            ] {
                player.set_entity_text(entity.as_ref(), text, None);
            }
            player.hide_entity(entity.as_ref(), false);
        }
    }
}
