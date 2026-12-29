use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use proc_macro2::{Literal, TokenStream};
use quote::quote;
use rayon::prelude::*;
use serde::Deserialize;

use crate::write_generated_file;

const DEFAULT_NAMESPACE: &str = "minecraft";

#[derive(Deserialize)]
struct MinimalBlockAssets {
    blocks: Vec<MinimalBlock>,
}

#[derive(Deserialize)]
struct MinimalBlock {
    name: String,
    default_state_id: u16,
    properties: Vec<i32>,
    states: Vec<MinimalBlockState>,
}

#[derive(Deserialize)]
struct MinimalBlockState {
    id: u16,
    state_flags: u16,
}

/// The state flag of blocks whose collision shape is a full cube.
const IS_FULL_CUBE: u16 = 1 << 7;

#[derive(Deserialize)]
#[serde(tag = "type")]
enum MinimalPropertyType {
    #[serde(rename = "boolean")]
    Boolean,
    #[serde(rename = "int")]
    Int { min: u8, max: u8 },
    #[serde(rename = "enum")]
    Enum { values: Vec<String> },
}

#[derive(Deserialize)]
struct MinimalProperty {
    hash_key: i32,
    serialized_name: String,
    #[serde(flatten)]
    property_type: MinimalPropertyType,
}

fn resolve_state_id(
    block_map: &BTreeMap<String, MinimalBlock>,
    prop_map: &BTreeMap<i32, MinimalProperty>,
    name: &str,
    properties: &[(String, String)],
) -> u16 {
    let clean_name = name.strip_prefix("minecraft:").unwrap_or(name);
    let Some(block) = block_map.get(clean_name) else {
        panic!("Unknown block in structure template: {name}");
    };
    if block.properties.is_empty() || properties.is_empty() {
        return block.default_state_id;
    }

    let min_state_id = block.states[0].id;
    let mut default_idx = block.default_state_id - min_state_id;
    let mut curr = 0u16;
    let mut mul = 1u16;

    for &prop_hash in block.properties.iter().rev() {
        let prop = &prop_map[&prop_hash];
        let count = match &prop.property_type {
            MinimalPropertyType::Boolean => 2,
            MinimalPropertyType::Int { min, max } => u16::from(*max - *min + 1),
            MinimalPropertyType::Enum { values } => values.len() as u16,
        };
        let default_val_idx = default_idx % count;
        default_idx /= count;

        let val_idx = if let Some((_, v)) = properties
            .iter()
            .find(|(k, _)| k.as_str() == prop.serialized_name.as_str())
        {
            match &prop.property_type {
                MinimalPropertyType::Boolean => match v.as_str() {
                    "true" => 0,
                    "false" => 1,
                    _ => default_val_idx,
                },
                MinimalPropertyType::Int { min, max } => v
                    .parse::<u8>()
                    .ok()
                    .filter(|&n| n >= *min && n <= *max)
                    .map_or(default_val_idx, |n| u16::from(n - *min)),
                MinimalPropertyType::Enum { values } => values
                    .iter()
                    .position(|s| s == v)
                    .map_or(default_val_idx, |idx| idx as u16),
            }
        } else {
            default_val_idx
        };

        curr += val_idx * mul;
        mul *= count;
    }

    block.states[curr as usize].id
}

/// Sorts the blocks like vanilla's `StructureTemplate.buildInfoList`, since processors with one
/// random source for the whole template depend on the order.
fn sort_blocks(
    template: &mut ParsedStructureTemplate,
    block_map: &BTreeMap<String, MinimalBlock>,
    prop_map: &BTreeMap<i32, MinimalProperty>,
) {
    let full_cubes: Vec<bool> = template
        .palettes
        .first()
        .into_iter()
        .flatten()
        .map(|entry| {
            let id = resolve_state_id(block_map, prop_map, &entry.name, &entry.properties);
            let name = entry.name.strip_prefix("minecraft:").unwrap_or(&entry.name);
            let states = &block_map[name].states;
            states[usize::from(id - states[0].id)].state_flags & IS_FULL_CUBE != 0
        })
        .collect();
    let with_nbt: HashSet<[i32; 3]> = template.block_entities.iter().map(|b| b.pos).collect();
    let (blocks, _) = template.packed_blocks.as_chunks_mut::<4>();
    blocks.sort_by_key(|&[x, y, z, state]| {
        let group = if with_nbt.contains(&[x, y, z].map(i32::from)) {
            2
        } else {
            u8::from(!full_cubes[usize::from(state)])
        };
        (group, y, x, z)
    });
}

struct EmbeddedPack {
    id: String,
    path: PathBuf,
}

struct ParsedPaletteEntry {
    name: String,
    properties: Vec<(String, String)>,
}

struct ParsedBlockEntity {
    pos: [i32; 3],
    nbt: Vec<u8>,
}

struct ParsedEntity {
    pos: [f64; 3],
    block_pos: [i32; 3],
    nbt: Vec<u8>,
}

struct ParsedStructureTemplate {
    resource_id: String,
    bare_id: String,
    is_default: bool,
    size: [i32; 3],
    author: String,
    palettes: Vec<Vec<ParsedPaletteEntry>>,
    packed_blocks: Vec<u8>,
    block_entities: Vec<ParsedBlockEntity>,
    entities: Vec<ParsedEntity>,
}

fn parse_palette_entry(entry: &puffkin_nbt::compound::NbtCompound) -> ParsedPaletteEntry {
    let name = entry
        .get_string("id")
        .or_else(|| entry.get_string("Name"))
        .unwrap_or_default()
        .to_string();

    let mut properties = Vec::new();
    if let Some(props) = entry
        .get_compound("properties")
        .or_else(|| entry.get_compound("Properties"))
    {
        for (k, v) in &props.child_tags {
            if let puffkin_nbt::tag::NbtTag::String(val) = v {
                properties.push((k.to_string(), val.to_string()));
            }
        }
    }
    properties.sort_by(|a, b| a.0.cmp(&b.0));
    ParsedPaletteEntry { name, properties }
}

fn parse_template_nbt(
    resource_id: String,
    bare_id: String,
    is_default: bool,
    path: &Path,
) -> Option<ParsedStructureTemplate> {
    let bytes = fs::read(path).ok()?;
    let mut cursor = Cursor::new(bytes);
    let compound = puffkin_nbt::nbt_compress::read_gzip_compound_tag(&mut cursor).ok()?;

    // 1. size
    let size_list = compound.get_list("size")?;
    if size_list.len() != 3 {
        return None;
    }
    let sx = size_list[0].extract_int()?;
    let sy = size_list[1].extract_int()?;
    let sz = size_list[2].extract_int()?;
    let size = [sx, sy, sz];

    // 2. author
    let author = compound.get_string("author").unwrap_or("?").to_string();

    // 3. palettes
    let mut palettes = Vec::new();
    if let Some(palettes_list) = compound.get_list("palettes") {
        for tag in palettes_list {
            if let puffkin_nbt::tag::NbtTag::List(list) = tag {
                let mut pal = Vec::new();
                for entry_tag in list {
                    if let puffkin_nbt::tag::NbtTag::Compound(entry) = entry_tag {
                        pal.push(parse_palette_entry(entry));
                    }
                }
                palettes.push(pal);
            }
        }
    } else if let Some(palette_list) = compound.get_list("palette") {
        let mut pal = Vec::new();
        for entry_tag in palette_list {
            if let puffkin_nbt::tag::NbtTag::Compound(entry) = entry_tag {
                pal.push(parse_palette_entry(entry));
            }
        }
        palettes.push(pal);
    }

    // 4. blocks
    let mut packed_blocks = Vec::new();
    let mut block_entities = Vec::new();
    if let Some(blocks_list) = compound.get_list("blocks") {
        for tag in blocks_list {
            let puffkin_nbt::tag::NbtTag::Compound(b) = tag else {
                continue;
            };
            let Some(pos_list) = b.get_list("pos") else {
                continue;
            };
            if pos_list.len() != 3 {
                continue;
            }
            let px = pos_list[0].extract_int().unwrap_or(0);
            let py = pos_list[1].extract_int().unwrap_or(0);
            let pz = pos_list[2].extract_int().unwrap_or(0);

            let state = b
                .get_int("state")
                .or_else(|| b.get("state").and_then(|s| s.extract_int()))
                .unwrap_or(0);

            assert!(
                px >= 0 && px < 256,
                "Block coordinate x out of u8 range: {px}"
            );
            assert!(
                py >= 0 && py < 256,
                "Block coordinate y out of u8 range: {py}"
            );
            assert!(
                pz >= 0 && pz < 256,
                "Block coordinate z out of u8 range: {pz}"
            );
            assert!(
                state >= 0 && state < 256,
                "Palette index out of u8 range: {state}"
            );

            packed_blocks.push(px as u8);
            packed_blocks.push(py as u8);
            packed_blocks.push(pz as u8);
            packed_blocks.push(state as u8);

            if let Some(nbt) = b.get_compound("nbt") {
                let nbt_bytes = puffkin_nbt::Nbt::from(nbt.clone()).write_unnamed();
                block_entities.push(ParsedBlockEntity {
                    pos: [px, py, pz],
                    nbt: nbt_bytes.to_vec(),
                });
            }
        }
    }

    // 5. entities
    let mut entities = Vec::new();
    if let Some(entities_list) = compound.get_list("entities") {
        for tag in entities_list {
            let puffkin_nbt::tag::NbtTag::Compound(e) = tag else {
                continue;
            };
            let Some(pos_list) = e.get_list("pos") else {
                continue;
            };
            if pos_list.len() != 3 {
                continue;
            }
            let px = pos_list[0].extract_double().unwrap_or(0.0);
            let py = pos_list[1].extract_double().unwrap_or(0.0);
            let pz = pos_list[2].extract_double().unwrap_or(0.0);

            let Some(block_pos_list) = e.get_list("blockPos") else {
                continue;
            };
            if block_pos_list.len() != 3 {
                continue;
            }
            let bx = block_pos_list[0].extract_int().unwrap_or(0);
            let by = block_pos_list[1].extract_int().unwrap_or(0);
            let bz = block_pos_list[2].extract_int().unwrap_or(0);

            let nbt = e.get_compound("nbt").cloned().unwrap_or_default();
            let nbt_bytes = puffkin_nbt::Nbt::from(nbt).write_unnamed();

            entities.push(ParsedEntity {
                pos: [px, py, pz],
                block_pos: [bx, by, bz],
                nbt: nbt_bytes.to_vec(),
            });
        }
    }

    Some(ParsedStructureTemplate {
        resource_id,
        bare_id,
        is_default,
        size,
        author,
        palettes,
        packed_blocks,
        block_entities,
        entities,
    })
}

fn scan_structure_dir(
    dir: &Path,
    prefix: &str,
    namespace: &str,
    templates: &mut BTreeMap<String, (bool, String, PathBuf)>,
) {
    let mut entries = fs::read_dir(dir)
        .expect("read structure dir")
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();

        if path.is_dir() {
            let new_prefix = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            scan_structure_dir(&path, &new_prefix, namespace, templates);
            continue;
        }

        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("nbt"))
        {
            continue;
        }

        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("file stem");

        let rel_id = if prefix.is_empty() {
            stem.to_string()
        } else {
            format!("{prefix}/{stem}")
        };

        let resource_id = format!("{namespace}:{rel_id}");
        let is_default = namespace == DEFAULT_NAMESPACE;
        templates.insert(resource_id, (is_default, rel_id, path));
    }
}

pub fn build() -> TokenStream {
    let base_packs = [("vanilla", Path::new("../../assets/datapack"))];
    let container_dir = Path::new("../../assets/tests/datapacks");

    let mut packs = Vec::new();
    for (id, path) in base_packs {
        packs.push(EmbeddedPack {
            id: id.to_string(),
            path: path.to_path_buf(),
        });
    }

    if container_dir.is_dir() {
        let mut entries = fs::read_dir(container_dir)
            .expect("read container dir")
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .collect::<Vec<_>>();
        entries.sort_by_key(|e| e.file_name());

        for entry in entries {
            let id = entry.file_name().to_string_lossy().to_string();
            packs.push(EmbeddedPack {
                id,
                path: entry.path(),
            });
        }
    }

    let mut file_map: BTreeMap<String, (bool, String, PathBuf)> = BTreeMap::new();
    let mut embedded_pack_names = Vec::new();

    for pack in &packs {
        let data_dir = pack.path.join("data");
        if !data_dir.is_dir() {
            continue;
        }

        if !embedded_pack_names.iter().any(|id| id == &pack.id) {
            embedded_pack_names.push(pack.id.clone());
        }

        let mut namespaces = fs::read_dir(&data_dir)
            .expect("read data dir")
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
            .collect::<Vec<_>>();
        namespaces.sort_by(|a, b| a.0.cmp(&b.0));

        for (namespace, ns_dir) in namespaces {
            let struct_dir = ns_dir.join("structure");
            if struct_dir.is_dir() {
                scan_structure_dir(&struct_dir, "", &namespace, &mut file_map);
            }
        }
    }

    let files: Vec<(String, (bool, String, PathBuf))> = file_map.into_iter().collect();

    let mut parsed_templates: Vec<ParsedStructureTemplate> = files
        .par_iter()
        .filter_map(|(res_id, (is_default, bare_id, path))| {
            parse_template_nbt(res_id.clone(), bare_id.clone(), *is_default, path)
        })
        .collect();

    parsed_templates.sort_by(|a, b| a.resource_id.cmp(&b.resource_id));

    let blocks_assets: MinimalBlockAssets =
        serde_json::from_str(&fs::read_to_string("../../assets/blocks.json").unwrap())
            .expect("Failed to parse blocks.json");
    let block_map: BTreeMap<String, MinimalBlock> = blocks_assets
        .blocks
        .into_iter()
        .map(|b| (b.name.clone(), b))
        .collect();

    let generated_properties: Vec<MinimalProperty> =
        serde_json::from_str(&fs::read_to_string("../../assets/properties.json").unwrap())
            .expect("Failed to parse properties.json");
    let prop_map: BTreeMap<i32, MinimalProperty> = generated_properties
        .into_iter()
        .map(|p| (p.hash_key, p))
        .collect();

    for template in &mut parsed_templates {
        sort_blocks(template, &block_map, &prop_map);
    }

    let mut index: Vec<(&str, usize)> = Vec::with_capacity(parsed_templates.len() * 2);
    let mut entry_kinds: IndexMap<(&str, &[(String, String)]), TokenStream> = IndexMap::new();
    let [
        mut templates,
        mut palettes,
        mut entries,
        mut block_entities,
        mut data,
    ] = [const { Vec::new() }; 5];
    let mut entities = Vec::new();
    let small = |number: i32| u8::try_from(number).unwrap();

    for tmpl in &parsed_templates {
        templates.extend(tmpl.size.map(small));
        templates.extend(
            u32::try_from(tmpl.packed_blocks.len())
                .unwrap()
                .to_le_bytes(),
        );
        for count in [
            tmpl.palettes.len(),
            tmpl.block_entities.len(),
            tmpl.entities.len(),
        ] {
            templates.extend(u16::try_from(count).unwrap().to_le_bytes());
        }
        data.extend_from_slice(&tmpl.packed_blocks);
    }

    for (i, tmpl) in parsed_templates.iter().enumerate() {
        for palette in &tmpl.palettes {
            palettes.extend(u16::try_from(palette.len()).unwrap().to_le_bytes());
            for entry in palette {
                let kind = entry_kinds.entry((&entry.name, &entry.properties));
                entries.extend(u16::try_from(kind.index()).unwrap().to_le_bytes());
                kind.or_insert_with(|| {
                    let name = &entry.name;
                    let state_id = resolve_state_id(&block_map, &prop_map, name, &entry.properties);
                    let properties = entry
                        .properties
                        .iter()
                        .map(|(k, v)| crate::processor_list::prop_tokens(k, v));
                    quote! {
                        StaticPaletteEntry {
                            name: #name,
                            properties: &[#(#properties),*],
                            state_id: crate::BlockStateId::new_or_air(#state_id),
                        }
                    }
                });
            }
        }

        for block_entity in &tmpl.block_entities {
            block_entities.extend(block_entity.pos.map(small));
            block_entities.extend(u16::try_from(block_entity.nbt.len()).unwrap().to_le_bytes());
            data.extend_from_slice(&block_entity.nbt);
        }

        for entity in &tmpl.entities {
            let [x, y, z] = entity.pos;
            let [block_x, block_y, block_z] = entity.block_pos;
            let nbt = Literal::byte_string(&entity.nbt);
            entities.push(quote! {
                StaticEntity {
                    pos: [#x, #y, #z],
                    block_pos: [#block_x, #block_y, #block_z],
                    nbt: #nbt,
                }
            });
        }

        index.push((&tmpl.resource_id, i));
        if tmpl.is_default {
            index.push((&tmpl.bare_id, i));
        }
    }

    let blocks_len = parsed_templates
        .iter()
        .map(|t| t.packed_blocks.len())
        .sum::<usize>();
    let data_len = data.len();
    let palette_count = palettes.len() / 2;
    let entry_count = entries.len() / 2;
    let block_entity_count = parsed_templates
        .iter()
        .map(|t| t.block_entities.len())
        .sum::<usize>();
    let entry_kinds = entry_kinds.values();
    let author = &parsed_templates[0].author;
    assert!(parsed_templates.iter().all(|t| t.author == *author));
    for (table, file) in [
        (templates, "structure_templates.bin"),
        (palettes, "structure_palettes.bin"),
        (entries, "structure_palette_entries.bin"),
        (block_entities, "structure_block_entities.bin"),
        (data, "structure_data.bin"),
    ] {
        write_generated_file(&table, file);
    }

    index.sort_by_key(|&(key, _)| key);
    let index_len = index.len();
    let template_count = parsed_templates.len();
    let index_rows = index.iter().map(|(key, i)| quote! { (#key, #i) });

    let names: Vec<&str> = parsed_templates
        .iter()
        .map(|t| t.resource_id.as_str())
        .collect();
    let pack_names: Vec<&str> = embedded_pack_names.iter().map(String::as_str).collect();

    quote! {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct StaticPaletteEntry {
            pub name: &'static str,
            pub properties: &'static [crate::block_properties::Property],
            pub state_id: crate::BlockStateId,
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct StaticBlockEntity {
            pub pos: [i32; 3],
            pub nbt: &'static [u8],
        }

        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct StaticEntity {
            pub pos: [f64; 3],
            pub block_pos: [i32; 3],
            pub nbt: &'static [u8],
        }

        #[derive(Clone, Copy, Debug)]
        pub struct StaticStructureTemplate {
            pub size: [i32; 3],
            pub author: &'static str,
            pub palettes: &'static [&'static [StaticPaletteEntry]],
            pub packed_blocks: &'static [u8],
            pub block_entities: &'static [StaticBlockEntity],
            pub entities: &'static [StaticEntity],
        }

        /// The blocks of all templates and then the NBT of all block entities. It has to be a static:
        /// a constant is generated again for every slice of it.
        static DATA: [u8; #data_len] = *include_bytes!("structure_data.bin");

        /// The different palette entries.
        const ENTRY_KINDS: &[StaticPaletteEntry] = &[#(#entry_kinds),*];

        static ENTRIES: [StaticPaletteEntry; #entry_count] = {
            let (rows, rest) = include_bytes!("structure_palette_entries.bin").as_chunks();
            assert!(rows.len() == #entry_count && rest.is_empty());
            let mut entries = [ENTRY_KINDS[0]; #entry_count];
            let mut index = 0;
            while index < rows.len() {
                let [low, high] = rows[index];
                entries[index] = ENTRY_KINDS[low as usize | (high as usize) << 8];
                index += 1;
            }
            entries
        };

        static PALETTES: [&[StaticPaletteEntry]; #palette_count] = {
            let (rows, rest) = include_bytes!("structure_palettes.bin").as_chunks();
            assert!(rows.len() == #palette_count && rest.is_empty());
            let mut palettes: [&[StaticPaletteEntry]; #palette_count] = [&[]; #palette_count];
            let mut entries: &[StaticPaletteEntry] = &ENTRIES;
            let mut index = 0;
            while index < rows.len() {
                let [low, high] = rows[index];
                (palettes[index], entries) = entries.split_at(low as usize | (high as usize) << 8);
                index += 1;
            }
            assert!(entries.is_empty());
            palettes
        };

        static BLOCK_ENTITIES: [StaticBlockEntity; #block_entity_count] = {
            let (rows, rest) = include_bytes!("structure_block_entities.bin").as_chunks();
            assert!(rows.len() == #block_entity_count && rest.is_empty());
            let mut block_entities = [StaticBlockEntity { pos: [0; 3], nbt: &[] }; #block_entity_count];
            let (_, mut data) = DATA.split_at(#blocks_len);
            let mut index = 0;
            while index < rows.len() {
                let [x, y, z, low, high] = rows[index];
                let nbt;
                (nbt, data) = data.split_at(low as usize | (high as usize) << 8);
                block_entities[index] = StaticBlockEntity { pos: [x as i32, y as i32, z as i32], nbt };
                index += 1;
            }
            assert!(data.is_empty());
            block_entities
        };

        static ENTITIES: &[StaticEntity] = &[#(#entities),*];

        static TEMPLATES: [StaticStructureTemplate; #template_count] = {
            let (rows, rest) = include_bytes!("structure_templates.bin").as_chunks();
            assert!(rows.len() == #template_count && rest.is_empty());
            let mut templates = [StaticStructureTemplate {
                size: [0; 3],
                author: #author,
                palettes: &[],
                packed_blocks: &[],
                block_entities: &[],
                entities: &[],
            }; #template_count];
            let mut palettes: &[&[StaticPaletteEntry]] = &PALETTES;
            let mut block_entities: &[StaticBlockEntity] = &BLOCK_ENTITIES;
            let mut entities = ENTITIES;
            let (mut blocks, _) = DATA.split_at(#blocks_len);
            let mut index = 0;
            while index < rows.len() {
                let [
                    x, y, z,
                    blocks_0, blocks_1, blocks_2, blocks_3,
                    palettes_low, palettes_high,
                    block_entities_low, block_entities_high,
                    entities_low, entities_high,
                ] = rows[index];
                let template = &mut templates[index];
                template.size = [x as i32, y as i32, z as i32];
                (template.packed_blocks, blocks) = blocks.split_at(
                    blocks_0 as usize
                        | (blocks_1 as usize) << 8
                        | (blocks_2 as usize) << 16
                        | (blocks_3 as usize) << 24,
                );
                (template.palettes, palettes) =
                    palettes.split_at(palettes_low as usize | (palettes_high as usize) << 8);
                (template.block_entities, block_entities) = block_entities
                    .split_at(block_entities_low as usize | (block_entities_high as usize) << 8);
                (template.entities, entities) =
                    entities.split_at(entities_low as usize | (entities_high as usize) << 8);
                index += 1;
            }
            assert!(
                blocks.is_empty()
                    && palettes.is_empty()
                    && block_entities.is_empty()
                    && entities.is_empty()
            );
            templates
        };

        static TEMPLATE_INDEX: [(&str, usize); #index_len] = [
            #(#index_rows),*
        ];

        #[must_use]
        pub fn get_structure_template(path: &str) -> Option<&'static StaticStructureTemplate> {
            TEMPLATE_INDEX
                .binary_search_by_key(&path, |&(key, _)| key)
                .ok()
                .map(|i| &TEMPLATES[TEMPLATE_INDEX[i].1])
        }

        #[must_use]
        #[allow(clippy::too_many_lines, clippy::large_stack_arrays)]
        pub const fn all_template_names() -> &'static [&'static str] {
            &[
                #( #names ),*
            ]
        }

        #[must_use]
        #[allow(clippy::too_many_lines, clippy::large_stack_arrays)]
        pub const fn all_embedded_datapack_names() -> &'static [&'static str] {
            &[
                #( #pack_names ),*
            ]
        }
    }
}
