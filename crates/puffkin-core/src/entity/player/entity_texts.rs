//! Texts of entities that a plugin shows only one player.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use puffkin_data::{entity::EntityType, packet::CURRENT_MC_VERSION, tracked_data};
use puffkin_protocol::java::client::play::Metadata;
use puffkin_util::text::TextComponent;
use rustc_hash::FxHashMap;
use uuid::Uuid;

use super::Player;
use crate::entity::{
    EntityBase,
    decoration::{display::TextDisplayEntity, mannequin::MannequinEntity},
};

/// A text of an entity that can be a different one for each player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityText {
    /// The custom name.
    Name,
    /// The line below the name of a mannequin.
    Description,
    /// The text of a text display.
    Display,
}

/// The texts of one entity. Those that are `None` are the ones that everyone sees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntityTexts {
    pub name: Option<TextComponent>,
    pub description: Option<TextComponent>,
    pub display: Option<TextComponent>,
}

impl EntityTexts {
    /// What everyone sees who has no text of their own.
    fn of(entity: &dyn EntityBase) -> Self {
        let any = entity.cast_any();
        Self {
            name: (**entity.get_entity().custom_name.load()).clone(),
            description: any
                .downcast_ref::<MannequinEntity>()
                .and_then(MannequinEntity::get_description),
            display: any
                .downcast_ref::<TextDisplayEntity>()
                .map(TextDisplayEntity::get_text),
        }
    }

    const fn text_mut(&mut self, text: EntityText) -> &mut Option<TextComponent> {
        match text {
            EntityText::Name => &mut self.name,
            EntityText::Description => &mut self.description,
            EntityText::Display => &mut self.display,
        }
    }

    const fn is_empty(&self) -> bool {
        self.name.is_none() && self.description.is_none() && self.display.is_none()
    }

    /// The entries for Java clients, without the end of the list.
    fn java_metadata(&self) -> Vec<u8> {
        let mut entries = Vec::new();
        if let Some(name) = &self.name {
            write_text(&mut entries, EntityText::Name, Some(name));
        }
        if let Some(description) = &self.description {
            write_text(&mut entries, EntityText::Description, Some(description));
        }
        if let Some(display) = &self.display {
            write_text(&mut entries, EntityText::Display, Some(display));
        }
        entries
    }
}

fn write_text(entries: &mut Vec<u8>, text: EntityText, value: Option<&TextComponent>) {
    use tracked_data::{entity::DATA_CUSTOM_NAME, mannequin::DATA_DESCRIPTION, text_display::TEXT};

    let version = &CURRENT_MC_VERSION;
    let value = value.cloned();
    let written = match text {
        EntityText::Name => Metadata::new(DATA_CUSTOM_NAME, value).write(entries, version),
        EntityText::Description => Metadata::new(DATA_DESCRIPTION, value).write(entries, version),
        EntityText::Display => {
            Metadata::new(TEXT, value.unwrap_or_else(|| TextComponent::text("")))
                .write(entries, version)
        }
    };
    if let Err(error) = written {
        tracing::error!("Failed to write a text of an entity: {error}");
    }
}

/// Writes a name that is always visible, or that there is none.
pub(crate) fn write_name(entries: &mut Vec<u8>, name: Option<&TextComponent>) {
    use tracked_data::entity::DATA_CUSTOM_NAME_VISIBLE;

    write_text(entries, EntityText::Name, name);
    let is_visible = Metadata::new(DATA_CUSTOM_NAME_VISIBLE, name.is_some());
    if let Err(error) = is_visible.write(entries, &CURRENT_MC_VERSION) {
        tracing::error!("Failed to write a text of an entity: {error}");
    }
}

/// The texts that one player sees instead of those that everyone sees, by the UUID of the entity.
#[derive(Default)]
pub(super) struct OwnEntityTexts {
    texts: Mutex<FxHashMap<Uuid, EntityTexts>>,
    /// Whether `texts` has any, for the many packets with entity data.
    any: AtomicBool,
}

impl Player {
    /// Shows this player another text of an entity than everyone else, or the common one again.
    /// It stays until the player leaves the server or the entity is gone. Returns `false` if the
    /// entity has no such text.
    pub fn set_entity_text(
        &self,
        entity: &dyn EntityBase,
        text: EntityText,
        own: Option<TextComponent>,
    ) -> bool {
        let base = entity.get_entity();
        let has_text = match text {
            EntityText::Name => entity.get_player().is_none(),
            EntityText::Description => base.entity_type == &EntityType::MANNEQUIN,
            EntityText::Display => base.entity_type == &EntityType::TEXT_DISPLAY,
        };
        if !has_text {
            return false;
        }
        let is_common = own.is_none();
        {
            let mut texts = self.lock_entity_texts();
            let texts_of_entity = texts.entry(base.entity_uuid).or_default();
            if *texts_of_entity.text_mut(text) == own {
                return true;
            }
            *texts_of_entity.text_mut(text) = own;
            if texts_of_entity.is_empty() {
                texts.remove(&base.entity_uuid);
            }
            self.entity_texts.any.store(!texts.is_empty(), Relaxed);
        };
        let mut entries = Vec::new();
        if is_common {
            let mut common = EntityTexts::of(entity);
            write_text(&mut entries, text, common.text_mut(text).as_ref());
        }
        if let Some(tracked) = (base.world.load().entity_tracker).get_tracked_entity(base.entity_id)
        {
            tracked.send_own_texts(self, entries);
        }
        true
    }

    /// The texts of an entity that only this player sees.
    #[must_use]
    pub fn own_entity_texts(&self, entity: &Uuid) -> Option<EntityTexts> {
        if !self.entity_texts.any.load(Relaxed) {
            return None;
        }
        self.lock_entity_texts().get(entity).cloned()
    }

    /// [`Self::own_entity_texts`] as entity data for Java clients, without the end of the list.
    pub(crate) fn own_entity_metadata(&self, entity: &Uuid) -> Option<Vec<u8>> {
        let texts = self.own_entity_texts(entity)?;
        Some(texts.java_metadata())
    }

    /// Forgets the texts of an entity that is gone and whether this player sees it.
    pub fn forget_entity(&self, entity: &Uuid) {
        if !self.can_see(entity) {
            self.mark_entity_hidden(*entity, false);
        }
        if self.entity_texts.any.load(Relaxed) {
            let mut texts = self.lock_entity_texts();
            texts.remove(entity);
            self.entity_texts.any.store(!texts.is_empty(), Relaxed);
        }
    }

    fn lock_entity_texts(&self) -> std::sync::MutexGuard<'_, FxHashMap<Uuid, EntityTexts>> {
        (self.entity_texts.texts.lock()).unwrap_or_else(PoisonError::into_inner)
    }
}
