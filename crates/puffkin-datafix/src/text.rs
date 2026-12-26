//! Text components before 1.21.5: JSON in a string, with other names for hover and click events.

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use serde_json::Value;

const BOOLEAN_KEYS: [&str; 7] = [
    "bold",
    "italic",
    "underlined",
    "strikethrough",
    "obfuscated",
    "interpret",
    "hat",
];

/// Component NBT to JSON: style flags are booleans and `{"": x}` list wrappers unwrap.
#[must_use]
pub fn to_json(tag: &NbtTag) -> Value {
    match tag {
        NbtTag::Compound(compound) => {
            if compound.child_tags.len() == 1
                && let Some(inner) = compound.get("")
            {
                return to_json(inner);
            }
            compound
                .child_tags
                .iter()
                .map(|(key, value)| {
                    let json = match value {
                        NbtTag::Byte(flag) if BOOLEAN_KEYS.contains(&&**key) => {
                            Value::Bool(*flag != 0)
                        }
                        other => to_json(other),
                    };
                    (key.to_string(), json)
                })
                .collect::<serde_json::Map<_, _>>()
                .into()
        }
        NbtTag::List(list) => list.iter().map(to_json).collect(),
        NbtTag::String(text) => Value::String(text.to_string()),
        NbtTag::Byte(v) => (*v).into(),
        NbtTag::Short(v) => (*v).into(),
        NbtTag::Int(v) => (*v).into(),
        NbtTag::Long(v) => (*v).into(),
        NbtTag::Float(v) => (*v).into(),
        NbtTag::Double(v) => (*v).into(),
        NbtTag::ByteArray(v) => v.iter().copied().collect(),
        NbtTag::IntArray(v) => v.iter().copied().collect(),
        NbtTag::LongArray(v) => v.iter().copied().collect(),
        NbtTag::End => Value::Null,
    }
}

/// Like vanilla's conversion from JSON: each number gets the smallest type that holds it.
#[must_use]
pub fn from_json(json: &Value) -> NbtTag {
    match json {
        Value::Null => NbtTag::End,
        Value::Bool(value) => NbtTag::Byte(i8::from(*value)),
        Value::Number(number) => number.as_i64().map_or_else(
            || {
                let value = number.as_f64().unwrap_or_default();
                if f64::from(value as f32) == value {
                    NbtTag::Float(value as f32)
                } else {
                    NbtTag::Double(value)
                }
            },
            smallest_integer,
        ),
        Value::String(text) => NbtTag::String(text.as_str().into()),
        Value::Array(list) => NbtTag::List(list.iter().map(from_json).collect()),
        Value::Object(object) => NbtTag::Compound(
            object
                .iter()
                .map(|(key, value)| (key.clone(), from_json(value)))
                .collect(),
        ),
    }
}

fn smallest_integer(value: i64) -> NbtTag {
    i8::try_from(value)
        .map(NbtTag::Byte)
        .or_else(|_| i16::try_from(value).map(NbtTag::Short))
        .or_else(|_| i32::try_from(value).map(NbtTag::Int))
        .unwrap_or(NbtTag::Long(value))
}

/// Visits a component and the ones nested in it, parents first.
pub fn visit_components(text: &mut NbtTag, f: &mut dyn FnMut(&mut NbtCompound)) {
    match text {
        NbtTag::List(texts) => {
            for text in texts {
                visit_components(text, f);
            }
        }
        NbtTag::Compound(component) => {
            f(component);
            for key in ["extra", "with", "separator"] {
                if let Some(text) = component.child_tags.get_mut(key) {
                    visit_components(text, f);
                }
            }
            for key in ["hover_event", "hoverEvent"] {
                let Some(NbtTag::Compound(hover)) = component.child_tags.get_mut(key) else {
                    continue;
                };
                let texts: &[&str] = match hover.get_string("action") {
                    Some("show_text") => &["value", "contents"],
                    Some("show_entity") => &["name"],
                    _ => &[],
                };
                for key in texts {
                    if let Some(text) = hover.child_tags.get_mut(*key) {
                        visit_components(text, f);
                    }
                }
                if let Some(NbtTag::Compound(entity)) = hover.child_tags.get_mut("contents")
                    && entity.has("type")
                    && let Some(name) = entity.child_tags.get_mut("name")
                {
                    visit_components(name, f);
                }
            }
        }
        _ => {}
    }
}

/// The key of a JSON component that is a translation.
/// Mirrors vanilla `LegacyComponentDataFixUtils.extractTranslationString`.
#[must_use]
pub fn translation_key(json: &str) -> Option<String> {
    match serde_json::from_str(json).ok()? {
        Value::Object(component) => Some(component.get("translate")?.as_str()?.to_string()),
        _ => None,
    }
}

/// The names of a click event before 1.21.5.
pub fn click_event_to_1_21_4(click: &mut NbtCompound) {
    let value = match click.get_string("action") {
        Some("open_url") => click.child_tags.remove("url"),
        Some("open_file") => click.child_tags.remove("path"),
        Some("suggest_command") => click.child_tags.remove("command"),
        // Commands needed their slash until 1.21.5
        Some("run_command") => match click.child_tags.remove("command") {
            Some(NbtTag::String(command)) if !command.starts_with('/') => {
                Some(NbtTag::String(format!("/{command}").into()))
            }
            command => command,
        },
        Some("change_page") => click.child_tags.remove("page").and_then(|page| match page {
            NbtTag::Int(page) => Some(NbtTag::String(page.to_string().into())),
            _ => None,
        }),
        _ => None,
    };
    if let Some(value) = value {
        click.put("value", value);
    }
}

/// The names of a hover event before 1.21.5.
pub fn hover_event_to_1_21_4(hover: &mut NbtCompound) {
    match hover.get_string("action") {
        Some("show_text") => {
            if let Some(value) = hover.child_tags.remove("value") {
                hover.put("contents", value);
            }
        }
        Some("show_item") => {
            let mut contents = NbtCompound::new();
            for key in ["id", "count", "components", "Damage", "tag"] {
                if let Some(value) = hover.child_tags.remove(key) {
                    contents.put(key, value);
                }
            }
            hover.put_compound("contents", contents);
        }
        Some("show_entity") => {
            let mut contents = NbtCompound::new();
            for (from, to) in [("id", "type"), ("uuid", "id"), ("name", "name")] {
                if let Some(value) = hover.child_tags.remove(from) {
                    contents.put(to, value);
                }
            }
            hover.put_compound("contents", contents);
        }
        _ => {}
    }
}
