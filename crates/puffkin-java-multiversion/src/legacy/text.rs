//! Text components before 26.3. Core writes the current NBT, like `ViaBackwards` component
//! rewriters

use std::fmt::Write as _;

use puffkin_datafix::text::{self as datafix_text, click_event_to_1_21_4, hover_event_to_1_21_4};
use puffkin_nbt::{compound::NbtCompound, serializer::NbtWriteHelperJava, tag::NbtTag};
use puffkin_util::{
    identifier::Identifier,
    text::{
        DEFAULT_ATLAS, TextComponent, TextComponentBase, color::Color, default_sprite_fallback,
    },
    translation::{Locale, get_translation_or},
    version::JavaMinecraftVersion,
};

mod generated {
    include!("../generated/texts.rs");
}
pub mod hover;

/// NBT on the wire since 1.20.3
#[must_use]
pub fn encode(component: &TextComponent, version: &JavaMinecraftVersion) -> Box<[u8]> {
    let mut bytes = Vec::new();
    let _ = to_nbt(component, version).serialize(&mut NbtWriteHelperJava::new(&mut bytes));
    bytes.into_boxed_slice()
}

/// JSON before 1.20.3: also the sign text layout up to 1.21.4
#[must_use]
pub fn to_json(component: &TextComponent, version: &JavaMinecraftVersion) -> String {
    datafix_text::to_json(&to_nbt(component, version)).to_string()
}

#[must_use]
pub fn to_nbt(component: &TextComponent, version: &JavaMinecraftVersion) -> NbtTag {
    let mut tag = component.to_nbt_tag_for_version(&puffkin_data::packet::CURRENT_MC_VERSION);
    downgrade(&mut tag, *version);
    tag
}

/// `§` codes, RGB colours before 1.16 become the nearest named colour.
#[must_use]
pub fn to_legacy_string(
    component: &TextComponent,
    version: &JavaMinecraftVersion,
    locale: Locale,
) -> String {
    if *version >= JavaMinecraftVersion::V_1_16 {
        return component.to_legacy_string(locale);
    }
    let mut base = component.0.clone();
    name_rgb_colors(&mut base);
    TextComponent(base).to_legacy_string(locale)
}

fn name_rgb_colors(base: &mut TextComponentBase) {
    base.style.color = base.style.color.map(|color| color.downsample());
    base.extra.iter_mut().for_each(name_rgb_colors);
}

/// Rewrites the NBT of a current component.
pub fn downgrade(tag: &mut NbtTag, version: JavaMinecraftVersion) {
    match tag {
        NbtTag::Compound(compound) => downgrade_compound(compound, version),
        NbtTag::List(list) => list.iter_mut().for_each(|tag| downgrade(tag, version)),
        _ => {}
    }
}

fn downgrade_compound(tag: &mut NbtCompound, version: JavaMinecraftVersion) {
    for key in ["extra", "with", "fallback"] {
        if let Some(child) = tag.child_tags.get_mut(key) {
            downgrade(child, version);
        }
    }
    for key in ["hover_event", "hoverEvent"] {
        if let Some(NbtTag::Compound(hover)) = tag.child_tags.get_mut(key) {
            for inner in ["value", "name", "contents"] {
                if let Some(child) = hover.child_tags.get_mut(inner) {
                    downgrade(child, version);
                }
            }
            hover::downgrade_contents(hover, version);
        }
    }

    replace_unknown_translation(tag, version);
    // 1.21.9 object contents (ViaBackwards 1.21.9 -> 1.21.7)
    if version < JavaMinecraftVersion::V_1_21_9 {
        object_to_text(tag);
    }
    // Snake case events, flat hover fields (ViaBackwards 1.21.5 -> 1.21.4)
    if version < JavaMinecraftVersion::V_1_21_5 {
        if let Some(NbtTag::Compound(mut click)) = tag.child_tags.remove("click_event") {
            click_event_to_1_21_4(&mut click);
            tag.put_compound("clickEvent", click);
        }
        if let Some(NbtTag::Compound(mut hover)) = tag.child_tags.remove("hover_event") {
            hover_event_to_1_21_4(&mut hover);
            tag.put_compound("hoverEvent", hover);
        }
    }
    if version < JavaMinecraftVersion::V_1_21_4 {
        tag.child_tags.remove("shadow_color");
    }
    // Hex colours, hover contents and fonts (ViaBackwards 1.16 -> 1.15.2)
    if version < JavaMinecraftVersion::V_1_16 {
        if let Some(NbtTag::String(color)) = tag.child_tags.get_mut("color")
            && let Some(Color::Rgb(rgb)) = color.strip_prefix('#').and_then(Color::from_hex_str)
        {
            *color = rgb.to_nearest_named().name().into();
        }
        tag.child_tags.remove("font");
        if let Some(NbtTag::Compound(hover)) = tag.child_tags.get_mut("hoverEvent") {
            hover_to_1_15(hover, version);
        }
    }
    // copy_to_clipboard was added in 1.15
    if version < JavaMinecraftVersion::V_1_15
        && let Some(NbtTag::Compound(click)) = tag.child_tags.get_mut("clickEvent")
        && click.get_string("action") == Some("copy_to_clipboard")
    {
        click.put_string("action", "suggest_command".to_string());
    }
}

/// Whether the client has a text for a key of the current version.
fn client_has_translation(key: &str, version: JavaMinecraftVersion) -> bool {
    let added = &generated::ADDED_TRANSLATIONS;
    added
        .binary_search_by_key(&key, |(key, _)| key)
        .map_or(true, |index| version >= added[index].1)
}

/// Sends the English text along with a key the client has no text for. Clients before the
/// `fallback` field use a key without a text as the text itself, and fill in the arguments.
fn replace_unknown_translation(tag: &mut NbtCompound, version: JavaMinecraftVersion) {
    let Some(key) = tag.get_string("translate") else {
        return;
    };
    let has_field = version >= JavaMinecraftVersion::V_1_19_4;
    let fallback = tag.get_string("fallback").filter(|_| !has_field);
    if client_has_translation(key, version) && fallback.is_none() {
        return;
    }
    let text = get_translation_or(&format!("minecraft:{key}"), fallback, Locale::EnUs);
    let field = if has_field { "fallback" } else { "translate" };
    tag.put_string(field, text);
}

/// Keeps the text vanilla shows when the object can't be drawn.
fn object_to_text(tag: &mut NbtCompound) {
    let is_object = tag.get_string("type") == Some("object")
        || ["player", "sprite", "atlas", "object"]
            .iter()
            .any(|key| tag.has(key));
    if !is_object {
        return;
    }
    let identifier = |key| {
        tag.get_string(key)
            .and_then(|id| Identifier::parse(id).ok())
    };
    let default = match (tag.get_compound("player"), identifier("sprite")) {
        (Some(player), _) => player.get_string("name").map_or_else(
            || "[unknown player head]".to_string(),
            |name| format!("[{name} head]"),
        ),
        (None, Some(sprite)) => {
            let atlas = identifier("atlas").unwrap_or(DEFAULT_ATLAS);
            default_sprite_fallback(&atlas, &sprite)
        }
        (None, None) => String::new(),
    };
    let fallback = tag.child_tags.remove("fallback");
    for key in ["type", "object", "player", "hat", "sprite", "atlas"] {
        tag.child_tags.remove(key);
    }
    match fallback {
        Some(fallback) => {
            tag.put_string("text", String::new());
            let mut extra = vec![fallback];
            if let Some(NbtTag::List(rest)) = tag.child_tags.remove("extra") {
                extra.extend(rest);
            }
            tag.put_list("extra", extra);
        }
        None => tag.put_string("text", default),
    }
}

/// Before 1.16 items and entities were SNBT in a text `value`.
fn hover_to_1_15(hover: &mut NbtCompound, version: JavaMinecraftVersion) {
    let Some(contents) = hover.child_tags.remove("contents") else {
        return;
    };
    let value = match (hover.get_string("action"), contents) {
        (Some("show_item"), NbtTag::Compound(item)) => {
            let count = item.get_numeric_int("count").unwrap_or(1);
            let mut snbt = format!("{{Count:{count}b");
            match item.get("id") {
                Some(NbtTag::Short(id)) => _ = write!(snbt, ",id:{id}s"),
                Some(NbtTag::String(id)) => _ = write!(snbt, ",id:{}", snbt_string(id)),
                _ => {}
            }
            if let Some(damage) = item.get_short("Damage") {
                let _ = write!(snbt, ",Damage:{damage}s");
            }
            if let Some(tag) = item.get_string("tag") {
                let _ = write!(snbt, ",tag:{tag}");
            }
            snbt.push('}');
            NbtTag::String(snbt.into())
        }
        (Some("show_entity"), NbtTag::Compound(entity)) => {
            let mut snbt = String::from("{");
            if let Some(name) = entity.get("name") {
                // A JSON component since 1.13, plain text before
                let name = if version >= JavaMinecraftVersion::V_1_13 {
                    datafix_text::to_json(name).to_string()
                } else {
                    TextComponent::from_nbt(name).get_text()
                };
                let _ = write!(snbt, "name:{},", snbt_string(&name));
            }
            let kind = entity.get_string("type").unwrap_or_default();
            let id = entity.get_string("id").unwrap_or_default();
            let _ = write!(snbt, "type:{},id:{}}}", snbt_string(kind), snbt_string(id));
            NbtTag::String(snbt.into())
        }
        (_, text) => text,
    };
    hover.put("value", value);
}

fn snbt_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use puffkin_util::text::{click::ClickEvent, color::RGBColor, hover::HoverEvent};

    use super::*;

    fn json(component: &TextComponent, version: JavaMinecraftVersion) -> serde_json::Value {
        serde_json::from_str(&to_json(component, &version)).unwrap()
    }

    #[test]
    fn click_event_uses_value_before_1_21_5() {
        let link = TextComponent::text("link").click_event(ClickEvent::OpenUrl {
            url: Cow::Borrowed("https://example.com"),
        });
        let tag = to_nbt(&link, &JavaMinecraftVersion::V_1_21_4);
        let NbtTag::Compound(tag) = tag else { panic!() };
        let click = tag.get_compound("clickEvent").unwrap();
        assert_eq!(click.get_string("value"), Some("https://example.com"));
        assert!(click.get_string("url").is_none());

        let run = TextComponent::text("go").click_event(ClickEvent::RunCommand {
            command: Cow::Borrowed("spawn"),
        });
        assert_eq!(
            json(&run, JavaMinecraftVersion::V_1_20_2)["clickEvent"]["value"],
            "/spawn"
        );

        let page = TextComponent::text("next").click_event(ClickEvent::ChangePage { page: 3 });
        assert_eq!(
            json(&page, JavaMinecraftVersion::V_1_20_2)["clickEvent"]["value"],
            "3"
        );
    }

    #[test]
    fn hover_uses_contents_from_1_16_and_snbt_before() {
        let entity = TextComponent::text("pig").hover_event(HoverEvent::ShowEntity {
            id: Cow::Borrowed("minecraft:pig"),
            uuid: Cow::Borrowed("00000000-0000-0000-0000-000000000001"),
            name: Some(vec![TextComponent::text("Bob \"B\"").0]),
        });
        let hover = &json(&entity, JavaMinecraftVersion::V_1_16)["hoverEvent"];
        assert_eq!(hover["contents"]["type"], "minecraft:pig");
        assert_eq!(hover["contents"]["name"], "Bob \"B\"");

        let hover = &json(&entity, JavaMinecraftVersion::V_1_12_2)["hoverEvent"];
        assert_eq!(
            hover["value"],
            r#"{name:"Bob \"B\"",type:"minecraft:pig",id:"00000000-0000-0000-0000-000000000001"}"#
        );
    }

    #[test]
    fn rgb_becomes_nearest_named_before_1_16() {
        let text = TextComponent::text("hi").color_rgb(RGBColor::new(0xff, 0x50, 0x50));
        assert_eq!(json(&text, JavaMinecraftVersion::V_1_15_2)["color"], "red");
        assert_eq!(
            json(&text, JavaMinecraftVersion::V_1_16)["color"],
            "#FF5050"
        );
        assert_eq!(
            to_legacy_string(&text, &JavaMinecraftVersion::V_1_12_2, Locale::EnUs),
            "§chi"
        );
    }

    #[expect(deprecated, reason = "the macro is not a dependency")]
    fn translate(key: &'static str, with: impl Into<Vec<TextComponent>>) -> TextComponent {
        TextComponent::translate(key, with)
    }

    #[test]
    fn unknown_translations_are_sent_in_english() {
        let gave = translate(
            "commands.give.success.single",
            [
                TextComponent::text("1"),
                translate("item.minecraft.mace", []),
                TextComponent::text("Bob"),
            ],
        );
        let old = json(&gave, JavaMinecraftVersion::V_1_12_2);
        assert_eq!(old["translate"], "Gave %s %s to %s");
        assert_eq!(old["with"][1]["translate"], "Mace");

        let newer = json(&gave, JavaMinecraftVersion::V_1_20);
        assert_eq!(newer["translate"], "commands.give.success.single");
        assert!(newer.get("fallback").is_none());
        assert_eq!(newer["with"][1]["translate"], "item.minecraft.mace");
        assert_eq!(newer["with"][1]["fallback"], "Mace");

        let NbtTag::Compound(known) = to_nbt(&gave, &JavaMinecraftVersion::V_1_21) else {
            panic!()
        };
        let NbtTag::Compound(item) = &known.get_list("with").unwrap()[1] else {
            panic!()
        };
        assert!(item.get("fallback").is_none());

        let ruby: TextComponent =
            serde_json::from_str(r#"{"translate":"block.gems.ruby","fallback":"Ruby"}"#).unwrap();
        let old = json(&ruby, JavaMinecraftVersion::V_1_12_2);
        assert_eq!(old["translate"], "Ruby");
        let newer = json(&ruby, JavaMinecraftVersion::V_1_19_4);
        assert_eq!(newer["translate"], "block.gems.ruby");
        assert_eq!(newer["fallback"], "Ruby");
    }

    /// Clients before 1.13 stop at a text with more placeholders than arguments.
    #[test]
    fn texts_with_other_arguments_count_as_unknown() {
        let banned = translate(
            "commands.ban.success",
            [TextComponent::text("Bob"), TextComponent::text("Spam")],
        );
        assert_eq!(
            json(&banned, JavaMinecraftVersion::V_1_12_2)["translate"],
            "Banned %s: %s"
        );
    }

    #[test]
    fn sprites_are_text_before_1_21_9() {
        let sprite = |json| serde_json::from_str::<TextComponent>(json).unwrap();
        let gui = sprite(r#"{"atlas":"gui","sprite":"hud/heart","color":"red"}"#);
        let new = json(&gui, JavaMinecraftVersion::V_1_21_9);
        assert_eq!(new["sprite"], "minecraft:hud/heart");
        let old = json(&gui, JavaMinecraftVersion::V_1_21_7);
        assert_eq!(
            old,
            serde_json::json!({"text": "[hud/heart@gui]", "color": "red"})
        );
        let block = sprite(r#"{"sprite":"block/stone"}"#);
        assert_eq!(
            json(&block, JavaMinecraftVersion::V_1_21_7)["text"],
            "[block/stone]"
        );
    }

    #[test]
    fn plain_text_stays_a_string_and_flags_are_booleans() {
        let plain = TextComponent::text("hello");
        assert_eq!(json(&plain, JavaMinecraftVersion::V_1_8), "hello");
        let bold = TextComponent::text("hey").bold();
        assert_eq!(json(&bold, JavaMinecraftVersion::V_1_8)["bold"], true);
    }
}
