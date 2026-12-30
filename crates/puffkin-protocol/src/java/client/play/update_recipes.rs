use super::recipe_book_add::write_stonecutter_recipes;
use crate::codec::recipe::Recipes;
use crate::{
    ClientPacket, ServerPacket, VarInt,
    ser::{NetworkReadSliceExt, NetworkWriteExt, ReadingError, WritingError},
};
use puffkin_data::packet::{CURRENT_MC_VERSION, clientbound::play::UPDATE_RECIPES};
use puffkin_macros::java_packet;
use puffkin_util::version::JavaMinecraftVersion;

#[java_packet(UPDATE_RECIPES)]
pub struct CUpdateRecipes<'a> {
    pub raw_data: &'a [u8],
}

impl<'a> CUpdateRecipes<'a> {
    #[must_use]
    pub const fn new(raw_data: &'a [u8]) -> Self {
        Self { raw_data }
    }

    /// Encodes the recipe property sets, each with its id and item ids, and the stonecutter list
    /// with the built-in recipes followed by the added ones.
    pub fn encode(
        item_sets: &[(&str, Vec<u16>)],
        recipes: &Recipes,
    ) -> Result<Vec<u8>, WritingError> {
        let mut data = Vec::new();
        data.write_var_int(&VarInt(item_sets.len() as i32))?;
        for (id, items) in item_sets {
            data.write_string(id)?;
            data.write_var_int(&VarInt(items.len() as i32))?;
            for item in items {
                data.write_var_int(&VarInt(i32::from(*item)))?;
            }
        }
        write_stonecutter_recipes(&mut data, recipes, CURRENT_MC_VERSION)?;
        Ok(data)
    }
}

impl ClientPacket for CUpdateRecipes<'_> {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        _version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        write.write_slice(self.raw_data)?;
        Ok(())
    }
}

impl<'a> ServerPacket<'a> for CUpdateRecipes<'a> {
    fn read(bytebuf: &mut &'a [u8], _version: &JavaMinecraftVersion) -> Result<Self, ReadingError> {
        let raw_data = bytebuf.read_remaining_slice_borrowed(usize::MAX)?;
        Ok(Self { raw_data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::recipe::{
        DynamicRecipe, OwnedRecipeIngredient, OwnedRecipeResult, OwnedStonecutterRecipe,
    };
    use puffkin_data::{item::Item, recipes::RECIPES_STONECUTTING};

    fn var_int(value: i32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.write_var_int(&VarInt(value)).unwrap();
        bytes
    }

    fn stonecutting(ingredient: OwnedRecipeIngredient, result: &str, count: u8) -> DynamicRecipe {
        DynamicRecipe::Stonecutting(OwnedStonecutterRecipe {
            recipe_id: format!("test:{result}"),
            group: None,
            ingredient,
            result: OwnedRecipeResult {
                item_id: result.to_string(),
                count,
                stack: None,
            },
        })
    }

    #[test]
    fn property_sets_are_lists_of_raw_item_ids() {
        let data =
            CUpdateRecipes::encode(&[("minecraft:test", vec![35, 300])], &Recipes::default())
                .unwrap();
        let mut expected = b"\x01\x0eminecraft:test\x02\x23\xac\x02".to_vec();
        expected.extend(var_int(RECIPES_STONECUTTING.len() as i32));
        assert!(data.starts_with(&expected));
    }

    #[test]
    fn datapack_stonecutter_recipes_follow_the_built_in_ones() {
        let added = vec![
            stonecutting(
                OwnedRecipeIngredient::Tagged("test:does_not_exist".to_string()),
                "minecraft:stone",
                1,
            ),
            stonecutting(
                OwnedRecipeIngredient::Simple("minecraft:stone".to_string()),
                "minecraft:dirt",
                2,
            ),
            stonecutting(
                OwnedRecipeIngredient::Simple("dirt".to_string()),
                "minecraft:stone",
                3,
            ),
        ];
        // A holder set with one item, then an item stack display without component changes.
        let entry = |ingredient: &Item, result: &Item, count: i32| {
            [
                var_int(2),
                var_int(i32::from(ingredient.id)),
                var_int(5),
                var_int(i32::from(result.id)),
                var_int(count),
                var_int(0),
                var_int(0),
            ]
            .concat()
        };
        let expected = [
            entry(&Item::STONE, &Item::DIRT, 2),
            entry(&Item::DIRT, &Item::STONE, 3),
        ]
        .concat();

        let mut recipes = Recipes::default();
        let builtin = CUpdateRecipes::encode(&[], &recipes).unwrap();
        recipes.added = added;
        let data = CUpdateRecipes::encode(&[], &recipes).unwrap();
        let mut prefix = var_int(0);
        prefix.extend(var_int(RECIPES_STONECUTTING.len() as i32 + 2));
        assert!(data.starts_with(&prefix));
        assert!(data.ends_with(&expected));
        assert_eq!(data.len() - expected.len(), builtin.len());
    }
}
