//! Vanilla `UnflattenTextComponentFix` (data version 4290).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use serde_json::Value;

use crate::{DataFixType, FixContext, fixes::util::visit_texts, text};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_texts(fix_type, nbt, &mut |text| {
        if let NbtTag::String(json) = text
            && let Ok(json) = serde_json::from_str::<Value>(json)
            && !json.is_null()
        {
            *text = text::from_json(&json);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_texts(fix_type, nbt, &mut |text| {
        *text = NbtTag::String(text::to_json(text).to_string().into());
    });
}
