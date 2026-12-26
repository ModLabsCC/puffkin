//! Vanilla `LegacyHoverEventFix` and `TextComponentStringifiedFlagsFix` (data version 4291).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, rename_field, string_tag, visit_texts},
    text::{to_json, visit_components},
};

const FLAGS: [&str; 5] = [
    "bold",
    "italic",
    "underlined",
    "strikethrough",
    "obfuscated",
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_texts(fix_type, nbt, &mut |text| {
        visit_components(text, &mut |component| {
            if let Some(hover) = compound_mut(component, "hoverEvent")
                && hover.has("value")
            {
                if hover.get_string("action") == Some("show_text") {
                    rename_field(hover, "value", "contents");
                } else {
                    let old = to_json(&NbtTag::Compound(std::mem::take(hover)));
                    let mut contents = NbtCompound::new();
                    contents.put_string("text", format!("Legacy hoverEvent: {old}"));
                    hover.put("action", string_tag("show_text"));
                    hover.put_compound("contents", contents);
                }
            }
            for key in FLAGS {
                if let Some(flag) = component.child_tags.get_mut(key)
                    && let NbtTag::String(value) = flag
                {
                    *flag = NbtTag::Byte(i8::from(value.eq_ignore_ascii_case("true")));
                }
            }
        });
    });
}
