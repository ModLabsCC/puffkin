//! Vanilla `SwingAnimationComponentSplitFix` (data version 5007).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{compound_mut, rename_component, visit_data_components},
};

const OLD_COMPONENT: &str = "minecraft:swing_animation";
const NEW_COMPONENTS: [&str; 2] = ["minecraft:attack_animation", "minecraft:interact_animation"];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_data_components(fix_type, nbt, &mut fix_components);
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    let [attack, interact] = NEW_COMPONENTS;
    visit_data_components(fix_type, nbt, &mut |components| {
        rename_component(components, attack, OLD_COMPONENT);
        components.child_tags.remove(interact);
        components.child_tags.remove(&*format!("!{interact}"));
        if let Some(tooltip) = compound_mut(components, "minecraft:tooltip_display")
            && let Some(NbtTag::List(hidden)) = tooltip.child_tags.get_mut("hidden_components")
        {
            hidden.retain(|id| id.extract_string() != Some(interact));
            for id in hidden {
                if id.extract_string() == Some(attack) {
                    *id = NbtTag::String(OLD_COMPONENT.into());
                }
            }
        }
    });
}

fn fix_components(components: &mut NbtCompound) {
    if let Some(NbtTag::Compound(tooltip)) =
        components.child_tags.get_mut("minecraft:tooltip_display")
        && let Some(NbtTag::List(hidden)) = tooltip.child_tags.get_mut("hidden_components")
    {
        let mut updated = Vec::with_capacity(hidden.len());
        for entry in hidden.drain(..) {
            match entry {
                NbtTag::String(s) if ensure_namespaced(&s) == OLD_COMPONENT => {
                    for new_id in NEW_COMPONENTS {
                        updated.push(NbtTag::String(new_id.into()));
                    }
                }
                other => updated.push(other),
            }
        }
        *hidden = updated;
    }

    if let Some(val) = components.child_tags.remove(OLD_COMPONENT) {
        for new_id in NEW_COMPONENTS {
            components.put(new_id, val.clone());
        }
    }

    let removed_key = format!("!{OLD_COMPONENT}");
    if let Some(val) = components.child_tags.remove(removed_key.as_str()) {
        for new_id in NEW_COMPONENTS {
            components.put(&format!("!{new_id}"), val.clone());
        }
    }
}
