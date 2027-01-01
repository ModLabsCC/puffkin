use puffkin_data::packet::clientbound::play::PLACE_GHOST_RECIPE;
use puffkin_macros::java_packet;

use super::recipe_book_add::{DisplayedRecipe, write_recipe_display};
use crate::packet::MultiVersionJavaPacket;
use crate::{ClientPacket, VarInt, WritingError, ser::NetworkWriteExt};
use puffkin_util::version::JavaMinecraftVersion;

#[java_packet(PLACE_GHOST_RECIPE)]
pub struct CPlaceGhostRecipe<'a> {
    pub window_id: u8,
    pub recipe_id: &'a str,
}

impl<'a> CPlaceGhostRecipe<'a> {
    #[must_use]
    pub const fn new(window_id: u8, recipe_id: &'a str) -> Self {
        Self {
            window_id,
            recipe_id,
        }
    }
}

impl ClientPacket for CPlaceGhostRecipe<'_> {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        write.write_container_id(&crate::VarInt(i32::from(self.window_id)), version)?;
        write.write_string(self.recipe_id)?;
        Ok(())
    }
}

/// Like [`CPlaceGhostRecipe`] with the whole recipe, which clients need since 1.21.2.
pub struct CPlaceGhostRecipeDisplay<'a> {
    window_id: u8,
    recipe: &'a DisplayedRecipe<'a>,
}

impl<'a> CPlaceGhostRecipeDisplay<'a> {
    #[must_use]
    pub const fn new(window_id: u8, recipe: &'a DisplayedRecipe<'a>) -> Self {
        Self { window_id, recipe }
    }
}

impl MultiVersionJavaPacket for CPlaceGhostRecipeDisplay<'_> {
    fn to_id(version: JavaMinecraftVersion) -> i32 {
        PLACE_GHOST_RECIPE.to_id(version)
    }
}

impl ClientPacket for CPlaceGhostRecipeDisplay<'_> {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        write.write_container_id(&VarInt(i32::from(self.window_id)), version)?;
        write_recipe_display(&mut write, self.recipe, *version)
    }
}
