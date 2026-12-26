//! Vanilla `BannerPatternFormatFix` (data version 3818.1).

use puffkin_data::dye_color::DyeColor;
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    BANNER_PATTERNS, DataFixType, FixContext,
    fixes::util::{rename_and_fix, visit_block_entity},
};

const BANNER: &str = "minecraft:banner";

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entity(fix_type, nbt, BANNER, &mut |banner| {
        rename_and_fix(banner, "Patterns", "patterns", |patterns| {
            fix_layers(patterns, |layer| {
                rename_and_fix(layer, "Pattern", "pattern", |pattern| {
                    let name = BANNER_PATTERNS
                        .iter()
                        .find(|(_, code)| pattern.extract_string() == Some(code))
                        .map(|(name, _)| NbtTag::String(format!("minecraft:{name}").into()));
                    name.unwrap_or(pattern)
                });
                let color = layer.get_numeric_int("Color").unwrap_or(0);
                layer.child_tags.remove("Color");
                layer.put_string("color", dye_name(color).to_string());
            })
        });
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_block_entity(fix_type, nbt, BANNER, &mut |banner| {
        rename_and_fix(banner, "patterns", "Patterns", |patterns| {
            fix_layers(patterns, |layer| {
                rename_and_fix(layer, "pattern", "Pattern", |pattern| {
                    let code = pattern.extract_string().and_then(|name| {
                        let name = name.strip_prefix("minecraft:").unwrap_or(name);
                        BANNER_PATTERNS.iter().find(|(pattern, _)| *pattern == name)
                    });
                    code.map(|(_, code)| NbtTag::String((*code).into()))
                        .unwrap_or(pattern)
                });
                rename_and_fix(layer, "color", "Color", |color| {
                    NbtTag::Int(dye_number(color.extract_string().unwrap_or_default()))
                });
            })
        });
    });
}

fn fix_layers(mut patterns: NbtTag, fix: impl Fn(&mut NbtCompound)) -> NbtTag {
    if let NbtTag::List(layers) = &mut patterns {
        for layer in layers {
            if let NbtTag::Compound(layer) = layer {
                fix(layer);
            }
        }
    }
    patterns
}

/// Vanilla `ExtraDataFixUtils.dyeColorIdToName`.
pub fn dye_name(number: i32) -> &'static str {
    DyeColor::ALL
        .iter()
        .find(|color| i32::from(color.id()) == number)
        .unwrap_or(&DyeColor::White)
        .name()
}

/// The number of a dye colour, white for other names.
pub fn dye_number(name: &str) -> i32 {
    let color = DyeColor::ALL.iter().find(|color| color.name() == name);
    color.map_or(0, |color| i32::from(color.id()))
}
