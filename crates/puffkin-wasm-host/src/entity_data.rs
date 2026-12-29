//! Data with which plugins create and change entities.

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::version::JavaMinecraftVersion;
use wasmtime::component::{Accessor, HasSelf};

use crate::{
    AccessorExt, common::from_wit_nbt_tree, puffkin::plugin::world::EntityData,
    state::PluginHostState,
};

/// Each path with what is there from now on.
pub struct EntityChange(Vec<(String, Option<NbtTag>)>);

impl EntityChange {
    pub async fn read(
        accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
        data: EntityData,
    ) -> wasmtime::Result<Self> {
        let nbt = from_wit_nbt_tree(&data.nbt).map_err(wasmtime::Error::msg)?;
        let NbtTag::Compound(nbt) = nbt else {
            return Err(wasmtime::Error::msg("Entity data must be an NBT compound"));
        };
        let mut change: Vec<_> = (nbt.child_tags.into_iter())
            .map(|(name, tag)| (name.into(), Some(tag)))
            .collect();
        for (path, text) in data.texts {
            let text = text.map(|text| accessor.take_res(text)).transpose()?;
            let text = text.map(|text| text.to_nbt_tag_for_version(&JavaMinecraftVersion::V_26_4));
            change.push((path, text));
        }
        for (path, stack) in data.items {
            let stack = accessor.take_res(stack)?;
            let stack = stack.lock().await.to_nbt();
            change.push((path, stack.map(NbtTag::Compound)));
        }
        Ok(Self(change))
    }

    pub fn apply(self, data: &mut NbtCompound) {
        for (path, tag) in self.0 {
            replace(data, &path, tag);
        }
    }

    #[must_use]
    pub fn into_nbt(self) -> NbtCompound {
        let mut data = NbtCompound::new();
        self.apply(&mut data);
        data
    }
}

/// Sets or removes the tag at a path of names with dots between them.
fn replace(data: &mut NbtCompound, path: &str, tag: Option<NbtTag>) {
    if let Some((name, rest)) = path.split_once('.') {
        let mut inner = (data.get_compound(name).cloned()).unwrap_or_default();
        replace(&mut inner, rest, tag);
        data.put_compound(name, inner);
    } else if let Some(tag) = tag {
        data.put(path, tag);
    } else {
        data.child_tags.remove(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compound(entries: impl IntoIterator<Item = (&'static str, NbtTag)>) -> NbtCompound {
        let mut compound = NbtCompound::new();
        for (name, tag) in entries {
            compound.put(name, tag);
        }
        compound
    }

    #[test]
    fn texts_and_items_replace_the_old_ones_as_a_whole() {
        let text = |entries: &[(&'static str, &str)]| {
            let entries = entries.iter().map(|(key, value)| (*key, (*value).into()));
            NbtTag::Compound(compound(
                entries.map(|(key, value)| (key, NbtTag::String(value))),
            ))
        };
        let equipment = compound([
            ("mainhand", text(&[("id", "minecraft:stone")])),
            ("head", text(&[("id", "minecraft:dirt")])),
        ]);
        let mut data = compound([
            ("CustomName", text(&[("text", "Old"), ("color", "red")])),
            ("description", text(&[("text", "Old")])),
            ("equipment", NbtTag::Compound(equipment)),
            ("Silent", NbtTag::Byte(1)),
        ]);
        let change = EntityChange(vec![
            ("Glowing".into(), Some(NbtTag::Byte(1))),
            ("CustomName".into(), Some(text(&[("text", "New")]))),
            ("description".into(), None),
            ("equipment.mainhand".into(), None),
            (
                "equipment.offhand".into(),
                Some(text(&[("id", "minecraft:clock")])),
            ),
        ]);
        change.apply(&mut data);
        let equipment = compound([
            ("head", text(&[("id", "minecraft:dirt")])),
            ("offhand", text(&[("id", "minecraft:clock")])),
        ]);
        let expected = compound([
            ("CustomName", text(&[("text", "New")])),
            ("equipment", NbtTag::Compound(equipment)),
            ("Silent", NbtTag::Byte(1)),
            ("Glowing", NbtTag::Byte(1)),
        ]);
        assert_eq!(data, expected);
    }
}
