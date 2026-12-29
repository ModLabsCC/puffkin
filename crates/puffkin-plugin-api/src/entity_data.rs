use crate::{ItemStack, TextComponent, common::NbtTree, host::world::EntityData};

/// Everything about an entity at once, with the names that the commands `/summon` and `/data` use
///
/// ```rust,ignore
/// let data = EntityData::new([("Invulnerable", true.into()), ("Rotation", rotation)])
///     .text("CustomName", "<gold>Shop")
///     .item("equipment.mainhand", Item::of("emerald"));
/// world.spawn_entity_with_data(EntityType::Mannequin, position, data).await;
/// ```
///
/// [`Entity::set_data`](crate::Entity::set_data) replaces what the entity has under each name
impl EntityData {
    #[must_use]
    pub fn new<'a>(entries: impl IntoIterator<Item = (&'a str, NbtTree)>) -> Self {
        Self {
            nbt: NbtTree::compound(entries),
            texts: Vec::new(),
            items: Vec::new(),
        }
    }

    /// Adds a text at a name or a path such as `CustomName`
    #[must_use]
    pub fn text(mut self, path: &str, text: impl Into<TextComponent>) -> Self {
        self.texts.push((path.to_owned(), Some(text.into())));
        self
    }

    /// Removes the text that an entity has
    #[must_use]
    pub fn without_text(mut self, path: &str) -> Self {
        self.texts.push((path.to_owned(), None));
        self
    }

    /// Adds an item at a name or a path such as `equipment.mainhand`. An empty one removes the item
    /// that an entity has
    #[must_use]
    pub fn item(mut self, path: &str, item: impl Into<ItemStack>) -> Self {
        self.items.push((path.to_owned(), item.into()));
        self
    }
}
