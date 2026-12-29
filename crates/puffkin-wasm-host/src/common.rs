use crate::puffkin;
use crate::state::PluginHostState;
pub use puffkin::plugin::common::{
    NbtEntry as WitNbtEntry, NbtTag as WitNbtTag, NbtTree as WitNbtTree,
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::deserializer::NbtReadHelperJava;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::identifier::Identifier;
use std::io::Cursor;

impl puffkin::plugin::common::Host for PluginHostState {
    fn read_nbt(&mut self, data: Vec<u8>) -> wasmtime::Result<Result<WitNbtTree, String>> {
        let mut reader = NbtReadHelperJava::new(Cursor::new(&data[..]));
        let tag = NbtTag::deserialize(&mut reader);
        Ok(tag.map(to_wit_nbt_tree).map_err(|error| error.to_string()))
    }
}

/// Whether clients can read `id` and it belongs to a plugin. `kind` is what it names.
pub(crate) fn check_plugin_id(kind: &str, id: &str) -> Result<(), String> {
    if id.len() > i16::MAX as usize {
        return Err(format!("{kind} ID is too long to send to clients"));
    }
    let Some((namespace, _)) = id.split_once(':').filter(|(namespace, path)| {
        !namespace.is_empty()
            && !path.is_empty()
            && Identifier::is_valid_namespace(namespace)
            && Identifier::is_valid_path(path)
    }) else {
        return Err(format!(
            "{kind} ID must be a valid namespaced ID (e.g. \"myplugin:my_name\")"
        ));
    };
    if namespace == "minecraft" {
        return Err(format!("{kind} ID cannot use the \"minecraft\" namespace"));
    }
    Ok(())
}

pub fn push_wit_nbt_tag(tag: NbtTag, tags: &mut Vec<WitNbtTag>) -> u32 {
    let index = tags.len() as u32;
    tags.push(WitNbtTag::Byte(0));
    let tag = match tag {
        NbtTag::End => WitNbtTag::Compound(Vec::new()),
        NbtTag::Byte(value) => WitNbtTag::Byte(value),
        NbtTag::Short(value) => WitNbtTag::Short(value),
        NbtTag::Int(value) => WitNbtTag::Int(value),
        NbtTag::Long(value) => WitNbtTag::Long(value),
        NbtTag::Float(value) => WitNbtTag::Float(value),
        NbtTag::Double(value) => WitNbtTag::Double(value),
        NbtTag::ByteArray(value) => WitNbtTag::ByteArray(value.into_vec()),
        NbtTag::String(value) => WitNbtTag::StringTag(value.into()),
        NbtTag::List(value) => WitNbtTag::ListTag(
            value
                .into_iter()
                .map(|value| push_wit_nbt_tag(value, tags))
                .collect(),
        ),
        NbtTag::Compound(value) => WitNbtTag::Compound(
            value
                .child_tags
                .into_iter()
                .map(|(key, value)| WitNbtEntry {
                    key: key.into(),
                    value: push_wit_nbt_tag(value, tags),
                })
                .collect(),
        ),
        NbtTag::IntArray(value) => WitNbtTag::IntArray(value),
        NbtTag::LongArray(value) => WitNbtTag::LongArray(value),
    };
    tags[index as usize] = tag;
    index
}

#[must_use]
pub fn to_wit_nbt_tree(tag: NbtTag) -> WitNbtTree {
    let mut tags = Vec::new();
    let root = push_wit_nbt_tag(tag, &mut tags);
    WitNbtTree { root, tags }
}

const MAX_WIT_NBT_NODES: usize = 65_536;
const MAX_WIT_NBT_DEPTH: usize = 512;

pub fn from_wit_nbt_tree(tree: &WitNbtTree) -> Result<NbtTag, String> {
    fn read_tag(
        index: u32,
        tags: &[WitNbtTag],
        visiting: &mut Vec<u32>,
        remaining_nodes: &mut usize,
    ) -> Result<NbtTag, String> {
        let Some(tag) = tags.get(index as usize) else {
            return Err(format!("NBT tag index {index} is out of bounds"));
        };
        if visiting.len() >= MAX_WIT_NBT_DEPTH {
            return Err(format!(
                "NBT tag tree exceeds maximum depth limit of {MAX_WIT_NBT_DEPTH}"
            ));
        }
        if *remaining_nodes == 0 {
            return Err(format!(
                "NBT tag tree exceeds maximum node limit of {MAX_WIT_NBT_NODES}"
            ));
        }
        *remaining_nodes -= 1;
        if visiting.contains(&index) {
            return Err(format!("NBT tag tree contains a cycle at index {index}"));
        }
        visiting.push(index);
        let tag = match tag {
            WitNbtTag::Byte(value) => NbtTag::Byte(*value),
            WitNbtTag::Short(value) => NbtTag::Short(*value),
            WitNbtTag::Int(value) => NbtTag::Int(*value),
            WitNbtTag::Long(value) => NbtTag::Long(*value),
            WitNbtTag::Float(value) => NbtTag::Float(*value),
            WitNbtTag::Double(value) => NbtTag::Double(*value),
            WitNbtTag::ByteArray(value) => NbtTag::ByteArray(value.clone().into()),
            WitNbtTag::StringTag(value) => NbtTag::String(value.clone().into()),
            WitNbtTag::ListTag(value) => NbtTag::List(
                value
                    .iter()
                    .map(|value| read_tag(*value, tags, visiting, remaining_nodes))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            WitNbtTag::Compound(value) => NbtTag::Compound(NbtCompound {
                child_tags: value
                    .iter()
                    .map(|entry| {
                        read_tag(entry.value, tags, visiting, remaining_nodes)
                            .map(|value| (entry.key.clone().into(), value))
                    })
                    .collect::<Result<_, _>>()?,
            }),
            WitNbtTag::IntArray(value) => NbtTag::IntArray(value.clone()),
            WitNbtTag::LongArray(value) => NbtTag::LongArray(value.clone()),
        };
        visiting.pop();
        Ok(tag)
    }

    let mut remaining_nodes = MAX_WIT_NBT_NODES;
    read_tag(tree.root, &tree.tags, &mut Vec::new(), &mut remaining_nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugins_read_the_answer_of_a_dialog() {
        // The way a client sends the text "Hi" in the input "0"
        let answer = b"\x0a\x08\x00\x010\x00\x02Hi\x00";
        let mut state = PluginHostState::new();
        let mut read = |data: &[u8]| {
            let tree = puffkin::plugin::common::Host::read_nbt(&mut state, data.to_vec());
            from_wit_nbt_tree(&tree.unwrap()?)
        };
        let mut expected = NbtCompound::new();
        expected.put_string("0", "Hi".into());
        assert_eq!(read(answer), Ok(NbtTag::Compound(expected)));
        assert!(read(&answer[..7]).is_err());
        assert!(read(b"").is_err());
    }

    #[test]
    fn from_wit_nbt_tree_rejects_cycles() {
        let tree = WitNbtTree {
            root: 0,
            tags: vec![WitNbtTag::ListTag(vec![0])],
        };
        let err = from_wit_nbt_tree(&tree).unwrap_err();
        assert!(err.contains("cycle"), "unexpected error: {err}");
    }

    #[test]
    fn from_wit_nbt_tree_rejects_dag_blowup() {
        let mut tags = vec![WitNbtTag::Byte(1)];
        for i in 0..20 {
            tags.push(WitNbtTag::ListTag(vec![i, i]));
        }
        let tree = WitNbtTree {
            root: (tags.len() - 1) as u32,
            tags,
        };
        let err = from_wit_nbt_tree(&tree).unwrap_err();
        assert!(err.contains("node limit"), "unexpected error: {err}");
    }

    #[test]
    fn from_wit_nbt_tree_rejects_excessive_depth() {
        let mut tags = vec![WitNbtTag::Byte(1)];
        for i in 0..MAX_WIT_NBT_DEPTH {
            tags.push(WitNbtTag::ListTag(vec![i as u32]));
        }
        let tree = WitNbtTree {
            root: (tags.len() - 1) as u32,
            tags,
        };
        let err = from_wit_nbt_tree(&tree).unwrap_err();
        assert!(err.contains("depth limit"), "unexpected error: {err}");
    }
}
