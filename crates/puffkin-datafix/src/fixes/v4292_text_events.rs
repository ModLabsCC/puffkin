//! Vanilla `TextComponentHoverAndClickEventFix` (data version 4292).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{compound_mut, rename_field, visit_texts},
    text::{click_event_to_1_21_4, hover_event_to_1_21_4, visit_components},
};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_texts(fix_type, nbt, &mut |text| {
        visit_components(text, &mut |component| {
            rename_field(component, "hoverEvent", "hover_event");
            if let Some(hover) = compound_mut(component, "hover_event") {
                fix_hover_event(hover);
            }
            if let Some(NbtTag::Compound(mut click)) = component.child_tags.remove("clickEvent")
                && fix_click_event(&mut click).is_some()
            {
                component.put_compound("click_event", click);
            }
        });
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_texts(fix_type, nbt, &mut |text| {
        visit_components(text, &mut |component| {
            rename_field(component, "hover_event", "hoverEvent");
            if let Some(hover) = compound_mut(component, "hoverEvent") {
                hover_event_to_1_21_4(hover);
            }
            rename_field(component, "click_event", "clickEvent");
            if let Some(click) = compound_mut(component, "clickEvent") {
                click_event_to_1_21_4(click);
            }
        });
    });
}

fn fix_hover_event(hover: &mut NbtCompound) {
    let fields: &[(&str, &str)] = match hover.get_string("action") {
        Some("show_text") => {
            rename_field(hover, "contents", "value");
            return;
        }
        Some("show_item") => &[
            ("id", "id"),
            ("count", "count"),
            ("components", "components"),
        ],
        Some("show_entity") => &[("id", "uuid"), ("type", "id"), ("name", "name")],
        _ => return,
    };
    if let Some(NbtTag::Compound(mut contents)) = hover.child_tags.remove("contents") {
        for (old, new) in fields {
            if let Some(value) = contents.child_tags.remove(*old) {
                hover.put(new, value);
            }
        }
    }
}

/// `None` if the event is not allowed any more.
fn fix_click_event(click: &mut NbtCompound) -> Option<()> {
    let value = click.get_string("value").unwrap_or_default();
    match click.get_string("action").unwrap_or_default() {
        "open_url" => {
            let (scheme, _) = value.split_once(':')?;
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return None;
            }
            rename_field(click, "value", "url");
        }
        "open_file" => rename_field(click, "value", "path"),
        "run_command" | "suggest_command" => {
            if value.contains(|c| c == '§' || c < ' ' || c == '\x7f') {
                return None;
            }
            rename_field(click, "value", "command");
        }
        "change_page" => {
            let page = click
                .get_numeric_int("value")
                .or_else(|| value.parse().ok())?;
            click.child_tags.remove("value");
            click.put_int("page", page.max(1));
        }
        _ => {}
    }
    Some(())
}
