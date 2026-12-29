//! Reads and writes the NBT that `/data` and data components in texts refer to.

use std::sync::Arc;

use puffkin_data::translation;
use puffkin_nbt::compound::{NbtCompound, quote_and_escape};
use puffkin_nbt::tag::NbtTag;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use puffkin_util::text::color::NamedColor;

use crate::command::argument_types::entity_selector::comparable_nbt;
use crate::command::argument_types::nbt_path::NbtPath;
use crate::command::errors::command_syntax_error::CommandSyntaxError;
use crate::command::errors::error_types::CommandErrorType;
use crate::entity::EntityBase;
use crate::server::Server;
use crate::world::World;

pub const ERROR_BLOCK_INVALID: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_BLOCK_INVALID,
    translation::java::COMMANDS_DATA_BLOCK_INVALID,
);

pub const ERROR_ENTITY_INVALID: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_DATA_ENTITY_INVALID,
    translation::java::COMMANDS_DATA_ENTITY_INVALID,
);

/// Vanilla `TextComponentTagVisitor.MAX_DEPTH`.
const MAX_DISPLAY_DEPTH: usize = 64;

#[expect(clippy::too_many_lines)]
#[must_use]
pub fn snbt_colorful_display(tag: &NbtTag, depth: usize) -> TextComponent {
    let folded = TextComponent::text("<...>").color_named(NamedColor::Gray);
    match tag {
        NbtTag::List(value) if depth >= MAX_DISPLAY_DEPTH && !value.is_empty() => {
            TextComponent::text("[")
                .add_child(folded)
                .add_child(TextComponent::text("]"))
        }
        NbtTag::Compound(value) if depth >= MAX_DISPLAY_DEPTH && !value.is_empty() => {
            TextComponent::text("{")
                .add_child(folded)
                .add_child(TextComponent::text("}"))
        }
        NbtTag::End => TextComponent::text(""),
        NbtTag::Byte(value) => TextComponent::text(format!("{value}"))
            .color_named(NamedColor::Gold)
            .add_child(TextComponent::text("b").color_named(NamedColor::Red)),
        NbtTag::Short(value) => TextComponent::text(format!("{value}"))
            .color_named(NamedColor::Gold)
            .add_child(TextComponent::text("s").color_named(NamedColor::Red)),
        NbtTag::Int(value) => TextComponent::text(format!("{value}")).color_named(NamedColor::Gold),
        NbtTag::Long(value) => TextComponent::text(format!("{value}"))
            .color_named(NamedColor::Gold)
            .add_child(TextComponent::text("L").color_named(NamedColor::Red)),
        NbtTag::Float(value) => TextComponent::text(format!("{value}"))
            .color_named(NamedColor::Gold)
            .add_child(TextComponent::text("f").color_named(NamedColor::Red)),
        NbtTag::Double(value) => TextComponent::text(format!("{value}"))
            .color_named(NamedColor::Gold)
            .add_child(TextComponent::text("d").color_named(NamedColor::Red)),
        NbtTag::ByteArray(value) => {
            let mut content = TextComponent::text("[")
                .add_child(TextComponent::text("B").color_named(NamedColor::Red))
                .add_child(TextComponent::text("; "));

            for (index, byte) in value.iter().take(128).enumerate() {
                content = content
                    .add_child(TextComponent::text(format!("{byte}")))
                    .add_child(TextComponent::text("b").color_named(NamedColor::Red));
                if index < value.len() - 1 {
                    content = content.add_child(TextComponent::text(", "));
                }
            }

            if value.len() > 128 {
                content = content.add_child(folded);
            }

            content.add_child(TextComponent::text("]"))
        }
        NbtTag::String(value) => {
            TextComponent::text(quote_and_escape(value)).color_named(NamedColor::Green)
        }
        NbtTag::List(value) => {
            let mut content = TextComponent::text("[");
            for (index, tag) in value.iter().take(128).enumerate() {
                content = content.add_child(snbt_colorful_display(tag, depth + 1));
                if index < value.len() - 1 {
                    content = content.add_child(TextComponent::text(", "));
                }
            }
            if value.len() > 128 {
                content = content.add_child(folded);
            }
            content.add_child(TextComponent::text("]"))
        }
        NbtTag::Compound(value) => {
            let mut content = TextComponent::text("{");
            let mut keys: Vec<&Box<str>> = value.child_tags.keys().collect();
            keys.sort();
            for (index, key) in keys.into_iter().take(128).enumerate() {
                let tag = &value.child_tags[key];
                content = content
                    .add_child(
                        TextComponent::text(format!("{key}: ")).color_named(NamedColor::Aqua),
                    )
                    .add_child(snbt_colorful_display(tag, depth + 1));
                if index < value.child_tags.len() - 1 {
                    content = content.add_child(TextComponent::text(", "));
                }
            }
            if value.child_tags.len() > 128 {
                content = content.add_child(folded);
            }
            content.add_child(TextComponent::text("}"))
        }
        NbtTag::IntArray(value) => {
            let mut content = TextComponent::text("[")
                .add_child(TextComponent::text("I").color_named(NamedColor::Red))
                .add_child(TextComponent::text("; "));
            for (index, int) in value.iter().take(128).enumerate() {
                content = content
                    .add_child(TextComponent::text(format!("{int}")).color_named(NamedColor::Gold));
                if index < value.len() - 1 {
                    content = content.add_child(TextComponent::text(", "));
                }
            }
            if value.len() > 128 {
                content = content.add_child(folded);
            }
            content.add_child(TextComponent::text("]"))
        }
        NbtTag::LongArray(value) => {
            let mut content = TextComponent::text("[")
                .add_child(TextComponent::text("L").color_named(NamedColor::Red))
                .add_child(TextComponent::text("; "));
            for (index, long) in value.iter().take(128).enumerate() {
                content = content
                    .add_child(TextComponent::text(format!("{long}")).color_named(NamedColor::Gold))
                    .add_child(TextComponent::text("L").color_named(NamedColor::Red));
                if index < value.len() - 1 {
                    content = content.add_child(TextComponent::text(", "));
                }
            }
            if value.len() > 128 {
                content = content.add_child(folded);
            }
            content.add_child(TextComponent::text("]"))
        }
    }
}

pub trait DataAccessor: Send + Sync {
    fn set_data(&self, data: &NbtCompound) -> Result<(), CommandSyntaxError>;
    /// `data` is the full snapshot without the `removed` top-level keys.
    fn remove_data(
        &self,
        data: &NbtCompound,
        _removed: &[Box<str>],
    ) -> Result<(), CommandSyntaxError> {
        self.set_data(data)
    }
    fn get_data(&self) -> Result<NbtCompound, CommandSyntaxError>;
    fn get_modified_success(&self) -> TextComponent;
    fn get_print_success(&self, data: &NbtTag) -> TextComponent;
    fn get_print_scaled_success(&self, path: &NbtPath, scale: f64, value: i32) -> TextComponent;
}

pub struct EntityDataAccessor {
    entity: Arc<dyn EntityBase>,
}

impl EntityDataAccessor {
    #[must_use]
    pub fn new(entity: Arc<dyn EntityBase>) -> Self {
        Self { entity }
    }
}

impl DataAccessor for EntityDataAccessor {
    fn set_data(&self, tag: &NbtCompound) -> Result<(), CommandSyntaxError> {
        if self.entity.get_player().is_some() {
            return Err(ERROR_ENTITY_INVALID.create_without_context());
        }
        self.entity.read_nbt_non_mut(tag);
        Ok(())
    }

    fn remove_data(
        &self,
        data: &NbtCompound,
        removed: &[Box<str>],
    ) -> Result<(), CommandSyntaxError> {
        self.set_data(data)?;
        self.entity.remove_nbt(removed);
        Ok(())
    }

    fn get_data(&self) -> Result<NbtCompound, CommandSyntaxError> {
        Ok(comparable_nbt(self.entity.as_ref()))
    }

    fn get_modified_success(&self) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_ENTITY_MODIFIED,
            translation::java::COMMANDS_DATA_ENTITY_MODIFIED,
            [self.entity.get_display_name()],
        )
    }

    fn get_print_success(&self, data: &NbtTag) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_ENTITY_QUERY,
            translation::java::COMMANDS_DATA_ENTITY_QUERY,
            [
                self.entity.get_display_name(),
                snbt_colorful_display(data, 0),
            ],
        )
    }

    fn get_print_scaled_success(&self, path: &NbtPath, scale: f64, value: i32) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_ENTITY_GET,
            translation::java::COMMANDS_DATA_ENTITY_GET,
            [
                TextComponent::text(path.as_str().to_string()),
                self.entity.get_display_name(),
                TextComponent::text(format!("{scale:.2}")),
                TextComponent::text(value.to_string()),
            ],
        )
    }
}

pub struct BlockDataAccessor {
    pos: BlockPos,
    world: Arc<World>,
}

impl BlockDataAccessor {
    pub fn new(pos: BlockPos, world: Arc<World>) -> Result<Self, CommandSyntaxError> {
        if world.get_block_entity(&pos).is_none() {
            return Err(ERROR_BLOCK_INVALID.create_without_context());
        }
        Ok(Self { pos, world })
    }
}

impl DataAccessor for BlockDataAccessor {
    fn set_data(&self, tag: &NbtCompound) -> Result<(), CommandSyntaxError> {
        if self.world.load_block_entity_nbt(self.pos, tag).is_some() {
            self.world.flush_block_updates();
            Ok(())
        } else {
            Err(ERROR_BLOCK_INVALID.create_without_context())
        }
    }

    fn get_data(&self) -> Result<NbtCompound, CommandSyntaxError> {
        let Some(block_entity) = self.world.get_block_entity(&self.pos) else {
            return Err(ERROR_BLOCK_INVALID.create_without_context());
        };
        let mut nbt = NbtCompound::new();
        block_entity.write_internal(&mut nbt);
        Ok(nbt)
    }

    fn get_modified_success(&self) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_BLOCK_MODIFIED,
            translation::java::COMMANDS_DATA_BLOCK_MODIFIED,
            [
                TextComponent::text(self.pos.0.x.to_string()),
                TextComponent::text(self.pos.0.y.to_string()),
                TextComponent::text(self.pos.0.z.to_string()),
            ],
        )
    }

    fn get_print_success(&self, data: &NbtTag) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_BLOCK_QUERY,
            translation::java::COMMANDS_DATA_BLOCK_QUERY,
            [
                TextComponent::text(self.pos.0.x.to_string()),
                TextComponent::text(self.pos.0.y.to_string()),
                TextComponent::text(self.pos.0.z.to_string()),
                snbt_colorful_display(data, 0),
            ],
        )
    }

    fn get_print_scaled_success(&self, path: &NbtPath, scale: f64, value: i32) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_BLOCK_GET,
            translation::java::COMMANDS_DATA_BLOCK_GET,
            [
                TextComponent::text(path.as_str().to_string()),
                TextComponent::text(format!("{}", self.pos.0.x)),
                TextComponent::text(format!("{}", self.pos.0.y)),
                TextComponent::text(format!("{}", self.pos.0.z)),
                TextComponent::text(format!("{scale:.2}")),
                TextComponent::text(value.to_string()),
            ],
        )
    }
}

pub struct StorageDataAccessor {
    id: String,
    server: Arc<Server>,
}

impl StorageDataAccessor {
    #[must_use]
    pub const fn new(id: String, server: Arc<Server>) -> Self {
        Self { id, server }
    }
}

impl DataAccessor for StorageDataAccessor {
    fn set_data(&self, tag: &NbtCompound) -> Result<(), CommandSyntaxError> {
        let mut storage = self
            .server
            .command_storage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        storage.insert(self.id.clone(), tag.clone());
        Ok(())
    }

    fn get_data(&self) -> Result<NbtCompound, CommandSyntaxError> {
        let storage = self
            .server
            .command_storage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(storage.get(&self.id).cloned().unwrap_or_default())
    }

    fn get_modified_success(&self) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_STORAGE_MODIFIED,
            translation::java::COMMANDS_DATA_STORAGE_MODIFIED,
            [TextComponent::text(self.id.clone())],
        )
    }

    fn get_print_success(&self, data: &NbtTag) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_STORAGE_QUERY,
            translation::java::COMMANDS_DATA_STORAGE_QUERY,
            [
                TextComponent::text(self.id.clone()),
                snbt_colorful_display(data, 0),
            ],
        )
    }

    fn get_print_scaled_success(&self, path: &NbtPath, scale: f64, value: i32) -> TextComponent {
        TextComponent::translate_cross(
            translation::java::COMMANDS_DATA_STORAGE_GET,
            translation::java::COMMANDS_DATA_STORAGE_GET,
            [
                TextComponent::text(path.as_str().to_string()),
                TextComponent::text(self.id.clone()),
                TextComponent::text(format!("{scale:.2}")),
                TextComponent::text(value.to_string()),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_lists_are_folded() {
        let mut tag = NbtTag::Int(1);
        for _ in 0..500 {
            tag = NbtTag::List(vec![tag]);
        }
        let expected = format!("{}<...>{}", "[".repeat(65), "]".repeat(65));
        assert_eq!(snbt_colorful_display(&tag, 0).get_text(), expected);
    }
}
