//! Dimension types that data packs add or change. A client gets its own version's type of the
//! closest vanilla dimension with their height, light and other values.

use std::borrow::Cow;

use puffkin_data::dimension::{Dimension, Skybox};
use puffkin_nbt::{Nbt, compound::NbtCompound, deserializer::NbtReadHelperJava, tag::NbtTag};
use puffkin_util::version::JavaMinecraftVersion;

/// What a client that only knows the vanilla dimensions shows.
#[must_use]
pub fn closest_vanilla(dimension: &Dimension) -> &'static Dimension {
    let same = |vanilla: &&&Dimension| vanilla.type_name == dimension.type_name;
    Dimension::BUILT_IN
        .iter()
        .find(same)
        .copied()
        .unwrap_or(match dimension.skybox {
            Skybox::Overworld => &Dimension::OVERWORLD,
            Skybox::None => &Dimension::THE_NETHER,
            Skybox::End => &Dimension::THE_END,
        })
}

/// The number of the dimension before 1.16.
#[must_use]
pub fn legacy_id(dimension: &Dimension) -> i32 {
    match closest_vanilla(dimension).skybox {
        Skybox::Overworld => 0,
        Skybox::None => -1,
        Skybox::End => 1,
    }
}

/// The name of the type. Clients before 1.19 only get the vanilla ones, see
/// [`patch`] for the types that 1.16.2 - 1.18.2 get instead of a name.
#[must_use]
pub fn name(dimension: &Dimension, version: JavaMinecraftVersion) -> &'static str {
    if version < JavaMinecraftVersion::V_1_19 {
        closest_vanilla(dimension).type_name
    } else {
        dimension.type_name
    }
}

/// Whether clients get this vanilla type as it is.
fn is_unchanged(dimension: &Dimension) -> bool {
    let mut empty = NbtCompound::new();
    !patch(&mut empty, dimension, JavaMinecraftVersion::V_26_3)
}

/// Gives the client's type of [`closest_vanilla`] the values that `dimension` has instead.
/// Returns whether there are any.
fn patch(client: &mut NbtCompound, dimension: &Dimension, version: JavaMinecraftVersion) -> bool {
    let vanilla = closest_vanilla(dimension);
    let mut changed = false;
    // Values that the version doesn't have stay out.
    let mut set = |name: &str, differs: bool, value: NbtTag| {
        changed |= differs;
        if differs && client.has(name) {
            client.put(name, value);
        }
    };
    let mut set_flag = |name, value: bool, vanilla| {
        set(name, value != vanilla, NbtTag::Byte(value.into()));
    };
    set_flag("has_skylight", dimension.has_skylight, vanilla.has_skylight);
    set_flag("has_ceiling", dimension.has_ceiling, vanilla.has_ceiling);
    // Chunks are cut to the height of the vanilla world before.
    if version >= JavaMinecraftVersion::V_1_18 {
        let mut set_height = |name, value, vanilla| {
            set(name, value != vanilla, NbtTag::Int(value));
        };
        set_height("min_y", dimension.min_y, vanilla.min_y);
        set_height("height", dimension.height, vanilla.height);
        set_height(
            "logical_height",
            dimension.logical_height,
            vanilla.logical_height,
        );
    }
    let scale = dimension.coordinate_scale;
    let differs = scale.to_bits() != vanilla.coordinate_scale.to_bits();
    set("coordinate_scale", differs, NbtTag::Double(scale));
    let light = dimension.ambient_light;
    let differs = light.to_bits() != vanilla.ambient_light.to_bits();
    set("ambient_light", differs, NbtTag::Float(light));
    changed
}

/// How the NBT of a registry starts: with an empty name before 1.20.2.
#[derive(Clone, Copy)]
pub enum Root {
    Named,
    Unnamed,
}

impl Root {
    fn read(self, bytes: &[u8]) -> Option<NbtCompound> {
        let mut cursor = std::io::Cursor::new(bytes);
        let mut reader = NbtReadHelperJava::new(&mut cursor);
        let nbt = match self {
            Self::Named => Nbt::read(&mut reader),
            Self::Unnamed => Nbt::read_unnamed(&mut reader),
        };
        nbt.ok().map(|nbt| nbt.root_tag)
    }

    fn write(self, compound: NbtCompound) -> Vec<u8> {
        let nbt = Nbt::from(compound);
        match self {
            Self::Named => nbt.write(),
            Self::Unnamed => nbt.write_unnamed(),
        }
        .to_vec()
    }
}

fn compound_mut<'a>(parent: &'a mut NbtCompound, name: &str) -> Option<&'a mut NbtCompound> {
    match parent.child_tags.get_mut(name)? {
        NbtTag::Compound(compound) => Some(compound),
        _ => None,
    }
}

/// `client`, the client's type of [`closest_vanilla`], as `dimension`.
#[must_use]
pub fn patched<'a>(
    client: &'a [u8],
    root: Root,
    dimension: &Dimension,
    version: JavaMinecraftVersion,
) -> Cow<'a, [u8]> {
    if is_unchanged(dimension) {
        return client.into();
    }
    let Some(mut compound) = root.read(client) else {
        return client.into();
    };
    patch(&mut compound, dimension, version);
    root.write(compound).into()
}

/// The client's registry of types with those in `types`, which are all types of the server in
/// the order of their ids. `client` has the vanilla ones of the client.
#[must_use]
pub fn entries<'a>(
    client: &[(&'static str, &'a [u8])],
    types: &[&'static Dimension],
    version: JavaMinecraftVersion,
) -> Vec<(&'static str, Cow<'a, [u8]>)> {
    let find = |name: &str| {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        client.iter().find(|(entry, _)| *entry == name)
    };
    let mut entries: Vec<_> = client
        .iter()
        .map(|&(name, nbt)| (name, Cow::from(nbt)))
        .collect();
    for dimension in types {
        let Some((_, nbt)) = find(closest_vanilla(dimension).type_name) else {
            continue;
        };
        let nbt = patched(nbt, Root::Unnamed, dimension, version);
        let vanilla = find(dimension.type_name).map(|(name, _)| *name);
        match entries.iter_mut().find(|(name, _)| Some(*name) == vanilla) {
            Some(entry) => entry.1 = nbt,
            None => entries.push((dimension.type_name, nbt)),
        }
    }
    entries
}

/// The registry codec of 1.19 - 1.20.4 with the types that are not vanilla's.
#[must_use]
pub fn codec<'a>(
    client: &'a [u8],
    root: Root,
    types: &[&'static Dimension],
    version: JavaMinecraftVersion,
) -> Cow<'a, [u8]> {
    if types.iter().all(|dimension| {
        closest_vanilla(dimension).type_name == dimension.type_name && is_unchanged(dimension)
    }) {
        return client.into();
    }
    let add_types = || {
        let mut codec = root.read(client)?;
        let registry = compound_mut(&mut codec, "minecraft:dimension_type")?;
        let NbtTag::List(entries) = registry.child_tags.get_mut("value")? else {
            return None;
        };
        let vanilla = entries.clone();
        for dimension in types {
            let entry_of = |name: &str| {
                let mut entries = vanilla.iter();
                entries.position(|entry| {
                    let entry = entry.extract_compound();
                    entry.and_then(|entry| entry.get_string("name")) == Some(name)
                })
            };
            let base = entry_of(closest_vanilla(dimension).type_name)?;
            let mut entry = vanilla[base].extract_compound()?.clone();
            patch(compound_mut(&mut entry, "element")?, dimension, version);
            if let Some(index) = entry_of(dimension.type_name) {
                entries[index] = NbtTag::Compound(entry);
            } else {
                entry.put_string("name", dimension.type_name.to_owned());
                entry.put_int("id", entries.len() as i32);
                entries.push(NbtTag::Compound(entry));
            }
        }
        Some(root.write(codec))
    };
    add_types().map_or(client.into(), Cow::from)
}

#[cfg(test)]
mod tests {
    use super::super::registry;
    use super::*;

    type V = JavaMinecraftVersion;

    const TALL: Dimension = Dimension {
        type_id: 4,
        type_name: "test:tall",
        minecraft_name: "test:tall",
        min_y: -512,
        height: 1536,
        logical_height: 1000,
        has_ceiling: true,
        ..Dimension::OVERWORLD
    };
    const LOW_NETHER: Dimension = Dimension {
        height: 128,
        ..Dimension::THE_NETHER
    };

    fn heights(nbt: &NbtCompound) -> [Option<i32>; 3] {
        ["min_y", "height", "logical_height"].map(|name| nbt.get_int(name))
    }

    #[test]
    fn unknown_dimensions_look_like_the_closest_vanilla_one() {
        let with = |skybox| Dimension { skybox, ..TALL };
        for (skybox, name, id) in [
            (Skybox::Overworld, "minecraft:overworld", 0),
            (Skybox::None, "minecraft:the_nether", -1),
            (Skybox::End, "minecraft:the_end", 1),
        ] {
            let dimension = with(skybox);
            assert_eq!(closest_vanilla(&dimension).type_name, name);
            assert_eq!(super::name(&dimension, V::V_1_16_1), name);
            assert_eq!(super::name(&dimension, V::V_1_19), "test:tall");
            assert_eq!(legacy_id(&dimension), id);
        }
        // A type that a data pack changed is still the same one.
        let caves = Dimension::from_name("minecraft:overworld_caves").unwrap();
        assert_eq!(closest_vanilla(caves).type_name, caves.type_name);
    }

    #[test]
    fn clients_from_1_16_2_get_the_type_itself() {
        let read = |version, dimension: &Dimension| {
            let nbt = registry::dimension_type_nbt(version, dimension).unwrap();
            Root::Named.read(&nbt).unwrap()
        };
        let nbt = read(V::V_1_18_2, &TALL);
        assert_eq!(heights(&nbt), [Some(-512), Some(1536), Some(1000)]);
        assert_eq!(nbt.get_bool("has_ceiling"), Some(true));
        // Their chunks are cut to the vanilla height.
        assert_eq!(
            heights(&read(V::V_1_17, &TALL)),
            heights(&read(V::V_1_17, &Dimension::OVERWORLD))
        );
    }

    #[test]
    fn codecs_have_the_types_of_data_packs() {
        let mut types = Dimension::BUILT_IN.to_vec();
        for (client, root, version) in [
            (registry::login_codec(V::V_1_19), Root::Named, V::V_1_19),
            (registry::login_codec(V::V_1_20), Root::Named, V::V_1_20),
        ] {
            let client = client.unwrap();
            assert!(matches!(
                codec(client, root, Dimension::BUILT_IN, version),
                Cow::Borrowed(_)
            ));
            types.truncate(4);
            types[3] = &LOW_NETHER;
            types.push(&TALL);
            let nbt = root.read(&codec(client, root, &types, version)).unwrap();
            let registry = nbt.get_compound("minecraft:dimension_type").unwrap();
            let entries = registry.get_list("value").unwrap();
            let entry = |name| {
                let mut entries = entries.iter().filter_map(NbtTag::extract_compound);
                entries
                    .find(|entry| entry.get_string("name") == Some(name))
                    .unwrap()
            };
            let element = |name| heights(entry(name).get_compound("element").unwrap());
            assert_eq!(entries.len(), 5);
            assert_eq!(entry("test:tall").get_int("id"), Some(4));
            assert_eq!(element("test:tall"), [Some(-512), Some(1536), Some(1000)]);
            let nether = element("minecraft:the_nether");
            assert_eq!(nether, [Some(0), Some(128), Some(128)]);
            assert_eq!(element("minecraft:the_end")[1], Some(256));
        }
    }

    #[test]
    fn registries_keep_the_ids_of_the_server() {
        for version in [V::V_1_21, V::V_1_21_11, V::V_26_3] {
            let client = registry::synced_entries("dimension_type", version).unwrap();
            let mut types = Dimension::BUILT_IN.to_vec();
            types[3] = &LOW_NETHER;
            types.push(&TALL);
            let entries = entries(client, &types, version);
            let names: Vec<_> = entries.iter().map(|(name, _)| *name).collect();
            assert_eq!(
                names,
                [
                    "overworld",
                    "overworld_caves",
                    "the_end",
                    "the_nether",
                    "test:tall"
                ]
            );
            let height = |id: usize| heights(&Root::Unnamed.read(&entries[id].1).unwrap());
            assert_eq!(height(3), [Some(0), Some(128), Some(128)], "{version}");
            assert_eq!(height(4), [Some(-512), Some(1536), Some(1000)], "{version}");
            assert_eq!(entries[0].1, client[0].1);
        }
    }
}
