//! Vanilla `EquippableAssetRenameFix` and `CustomModelDataExpandFix` (data version 4175).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, rename_field, visit_data_components},
};

const CUSTOM_MODEL_DATA: &str = "minecraft:custom_model_data";
const EQUIPPABLE: &str = "minecraft:equippable";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        if let Some(equippable) = compound_mut(components, EQUIPPABLE) {
            rename_field(equippable, "model", "asset_id");
        }
        if let Some(data) = components.get(CUSTOM_MODEL_DATA) {
            let number = data.as_numeric_float().unwrap_or(0.0);
            let mut data = NbtCompound::new();
            data.put_list("floats", vec![NbtTag::Float(number)]);
            components.put_compound(CUSTOM_MODEL_DATA, data);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut |components| {
        if let Some(equippable) = compound_mut(components, EQUIPPABLE) {
            rename_field(equippable, "asset_id", "model");
        }
        if let Some(NbtTag::Compound(data)) = components.child_tags.remove(CUSTOM_MODEL_DATA)
            && let Some(number) = data.get_list("floats").and_then(<[NbtTag]>::first)
        {
            components.put_int(
                CUSTOM_MODEL_DATA,
                number.as_numeric_float().unwrap_or(0.0) as i32,
            );
        }
    });
}
