use indexmap::IndexSet;
use proc_macro2::TokenStream;
use puffkin_util::BlockDirection;
use quote::quote;
use rayon::prelude::*;
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

use crate::{push_bytes, write_generated_file};

struct ParsedJigsaw {
    pos: [i32; 3],
    name: String,
    target: String,
    pool: String,
    final_state: String,
    joint: String,
    facing: String,
    up: String,
    selection_priority: i32,
    placement_priority: i32,
}

struct ParsedTemplate {
    id: String,
    size: [i32; 3],
    jigsaws: Vec<ParsedJigsaw>,
}

fn collect_nbt_files(dir: &Path, prefix: &str, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            let next_prefix = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            collect_nbt_files(&path, &next_prefix, files);
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("nbt"))
        {
            let stem = path.file_stem().unwrap().to_string_lossy();
            let template_id = if prefix.is_empty() {
                stem.to_string()
            } else {
                format!("{prefix}/{stem}")
            };
            files.push((template_id, path));
        }
    }
}

fn parse_template_nbt(id: String, path: &Path) -> Option<ParsedTemplate> {
    let bytes = fs::read(path).ok()?;
    let mut cursor = Cursor::new(bytes);
    let compound = puffkin_nbt::nbt_compress::read_gzip_compound_tag(&mut cursor).ok()?;

    // 1. size
    let size_list = compound.get_list("size")?;
    if size_list.len() != 3 {
        return None;
    }
    let size_x = size_list[0].extract_int()?;
    let size_y = size_list[1].extract_int()?;
    let size_z = size_list[2].extract_int()?;
    let size = [size_x, size_y, size_z];

    // 2. palette
    let palette_list = if let Some(p) = compound.get_list("palette") {
        p
    } else if let Some(p_list) = compound.get_list("palettes") {
        let first = p_list.first()?;
        if let puffkin_nbt::tag::NbtTag::List(list) = first {
            list
        } else {
            return None;
        }
    } else {
        return None;
    };

    struct PaletteEntryInfo {
        is_jigsaw: bool,
        facing: String,
        up: String,
    }

    let mut palette_entries = Vec::new();
    for tag in palette_list {
        let puffkin_nbt::tag::NbtTag::Compound(entry) = tag else {
            palette_entries.push(PaletteEntryInfo {
                is_jigsaw: false,
                facing: "north".to_string(),
                up: "up".to_string(),
            });
            continue;
        };

        let block_name = entry
            .get_string("id")
            .or_else(|| entry.get_string("Name"))
            .unwrap_or_default();
        let is_jigsaw = block_name == "minecraft:jigsaw";

        let (facing, up) = if is_jigsaw {
            let orientation = entry
                .get_compound("properties")
                .or_else(|| entry.get_compound("Properties"))
                .and_then(|p| p.get_string("orientation"));
            if let Some(orientation) = orientation {
                let mut parts = orientation.split('_');
                let f = parts.next().unwrap_or("north").to_string();
                let u = parts.next().unwrap_or("up").to_string();
                (f, u)
            } else {
                ("north".to_string(), "up".to_string())
            }
        } else {
            ("north".to_string(), "up".to_string())
        };

        palette_entries.push(PaletteEntryInfo {
            is_jigsaw,
            facing,
            up,
        });
    }

    // 3. blocks
    let mut jigsaws = Vec::new();
    if let Some(blocks_list) = compound.get_list("blocks") {
        for tag in blocks_list {
            let puffkin_nbt::tag::NbtTag::Compound(b) = tag else {
                continue;
            };
            let state_idx = b
                .get_int("state")
                .or_else(|| b.get("state").and_then(|s| s.extract_int()))
                .unwrap_or(-1) as usize;
            if state_idx >= palette_entries.len() || !palette_entries[state_idx].is_jigsaw {
                continue;
            }

            let Some(pos_list) = b.get_list("pos") else {
                continue;
            };
            if pos_list.len() != 3 {
                continue;
            }
            let px = pos_list[0].extract_int().unwrap_or(0);
            let py = pos_list[1].extract_int().unwrap_or(0);
            let pz = pos_list[2].extract_int().unwrap_or(0);

            let nbt = b.get_compound("nbt");
            let name = nbt
                .and_then(|n| n.get_string("name"))
                .unwrap_or_default()
                .to_string();
            let target = nbt
                .and_then(|n| n.get_string("target"))
                .unwrap_or_default()
                .to_string();
            let pool = nbt
                .and_then(|n| n.get_string("pool"))
                .unwrap_or_default()
                .to_string();
            let final_state = nbt
                .and_then(|n| n.get_string("final_state"))
                .unwrap_or_default()
                .to_string();
            let joint = nbt
                .and_then(|n| n.get_string("joint"))
                .unwrap_or_default()
                .to_string();
            let selection_priority = nbt
                .and_then(|n| n.get_int("selection_priority"))
                .unwrap_or(0);
            let placement_priority = nbt
                .and_then(|n| n.get_int("placement_priority"))
                .unwrap_or(0);

            let pal = &palette_entries[state_idx];

            jigsaws.push(ParsedJigsaw {
                pos: [px, py, pz],
                name,
                target,
                pool,
                final_state,
                joint,
                facing: pal.facing.clone(),
                up: pal.up.clone(),
                selection_priority,
                placement_priority,
            });
        }
    }

    Some(ParsedTemplate { id, size, jigsaws })
}

fn parse_direction(dir: &str) -> BlockDirection {
    match dir {
        "down" => BlockDirection::Down,
        "up" => BlockDirection::Up,
        "south" => BlockDirection::South,
        "west" => BlockDirection::West,
        "east" => BlockDirection::East,
        _ => BlockDirection::North,
    }
}

pub fn build() -> TokenStream {
    println!("cargo:rerun-if-changed=../../assets/datapack/data/minecraft/structure");

    let root_dir = Path::new("../../assets/datapack/data/minecraft/structure");
    let mut files = Vec::new();
    collect_nbt_files(root_dir, "", &mut files);

    let mut parsed_templates: Vec<ParsedTemplate> = files
        .par_iter()
        .filter_map(|(id, path)| parse_template_nbt(id.clone(), path))
        .collect();

    parsed_templates.sort_by(|a, b| a.id.cmp(&b.id));

    let mut by_id_entries = Vec::new();
    let mut all_names = Vec::new();
    let mut texts = IndexSet::new();
    let mut templates = Vec::new();
    let mut jigsaws = Vec::new();

    for (index, tmpl) in parsed_templates.iter().enumerate() {
        let id_str = &tmpl.id;
        by_id_entries.push(quote! { #id_str => &TEMPLATES[#index], });
        all_names.push(format!("minecraft:{id_str}"));

        templates.extend(tmpl.size.iter().flat_map(|size| size.to_le_bytes()));
        let jigsaw_count = u16::try_from(tmpl.jigsaws.len()).unwrap();
        templates.extend(jigsaw_count.to_le_bytes());

        for jigsaw in &tmpl.jigsaws {
            jigsaws.extend(jigsaw.pos.iter().flat_map(|pos| pos.to_le_bytes()));
            for text in [
                &jigsaw.name,
                &jigsaw.target,
                &jigsaw.pool,
                &jigsaw.final_state,
            ] {
                let (index, _) = texts.insert_full(text);
                jigsaws.extend(u16::try_from(index).unwrap().to_le_bytes());
            }
            jigsaws.extend([
                u8::from(jigsaw.joint == "aligned"),
                parse_direction(&jigsaw.facing) as u8,
                parse_direction(&jigsaw.up) as u8,
            ]);
            jigsaws.extend(jigsaw.selection_priority.to_le_bytes());
            jigsaws.extend(jigsaw.placement_priority.to_le_bytes());
        }
    }

    let template_count = parsed_templates.len();
    let jigsaw_count: usize = parsed_templates.iter().map(|t| t.jigsaws.len()).sum();
    let mut packed = Vec::new();
    push_bytes(&mut packed, &templates);
    push_bytes(&mut packed, &jigsaws);
    write_generated_file(&packed, "structure_metadata.bin");
    let texts = texts.iter();

    quote! {
        use crate::packed::Packed;
        use puffkin_util::BlockDirection;

        #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
        pub enum StaticJigsawJointType {
            #[default]
            Rollable,
            Aligned,
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct StaticJigsawBlock {
            pub pos: [i32; 3],
            pub name: &'static str,
            pub target: &'static str,
            pub pool: &'static str,
            pub final_state: &'static str,
            pub joint: StaticJigsawJointType,
            pub facing: BlockDirection,
            pub up: BlockDirection,
            pub selection_priority: i32,
            pub placement_priority: i32,
        }

        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct StaticStructureMetadata {
            pub size: [i32; 3],
            pub jigsaws: &'static [StaticJigsawBlock],
        }

        pub struct StaticStructureMetadataList;

        static STRUCTURE_METADATA_BY_ID: phf::Map<&'static str, &'static StaticStructureMetadata> = phf::phf_map! {
            #(#by_id_entries)*
        };

        /// The templates and then the jigsaw blocks of all of them.
        const PACKED: &[u8] = include_bytes!("structure_metadata.bin");

        const TEXTS: &[&str] = &[#(#texts),*];

        const DIRECTIONS: [BlockDirection; 6] = [
            BlockDirection::Down,
            BlockDirection::Up,
            BlockDirection::North,
            BlockDirection::South,
            BlockDirection::West,
            BlockDirection::East,
        ];

        static JIGSAWS: [StaticJigsawBlock; #jigsaw_count] = {
            let mut packed = Packed::new(PACKED);
            packed.bytes();
            let mut packed = Packed::new(packed.bytes());
            let mut jigsaws = [const {
                StaticJigsawBlock {
                    pos: [0; 3],
                    name: "",
                    target: "",
                    pool: "",
                    final_state: "",
                    joint: StaticJigsawJointType::Rollable,
                    facing: BlockDirection::North,
                    up: BlockDirection::Up,
                    selection_priority: 0,
                    placement_priority: 0,
                }
            }; #jigsaw_count];
            let mut index = 0;
            while index < jigsaws.len() {
                jigsaws[index] = StaticJigsawBlock {
                    pos: [packed.i32(), packed.i32(), packed.i32()],
                    name: TEXTS[packed.u16() as usize],
                    target: TEXTS[packed.u16() as usize],
                    pool: TEXTS[packed.u16() as usize],
                    final_state: TEXTS[packed.u16() as usize],
                    joint: match packed.u8() {
                        0 => StaticJigsawJointType::Rollable,
                        _ => StaticJigsawJointType::Aligned,
                    },
                    facing: DIRECTIONS[packed.u8() as usize],
                    up: DIRECTIONS[packed.u8() as usize],
                    selection_priority: packed.i32(),
                    placement_priority: packed.i32(),
                };
                index += 1;
            }
            packed.finish();
            jigsaws
        };

        static TEMPLATES: [StaticStructureMetadata; #template_count] = {
            let mut packed = Packed::new(PACKED);
            let mut packed = Packed::new(packed.bytes());
            let mut rest: &[StaticJigsawBlock] = &JIGSAWS;
            let mut templates =
                [const { StaticStructureMetadata { size: [0; 3], jigsaws: &[] } }; #template_count];
            let mut index = 0;
            while index < templates.len() {
                let size = [packed.i32(), packed.i32(), packed.i32()];
                let jigsaws;
                (jigsaws, rest) = rest.split_at(packed.u16() as usize);
                templates[index] = StaticStructureMetadata { size, jigsaws };
                index += 1;
            }
            assert!(rest.is_empty());
            packed.finish();
            templates
        };

        impl StaticStructureMetadataList {
            #[must_use]
            pub fn get(id: &str) -> Option<&'static StaticStructureMetadata> {
                let key = id.strip_prefix("minecraft:").unwrap_or(id);
                STRUCTURE_METADATA_BY_ID.get(key).copied()
            }

            #[must_use]
            pub const fn all_names() -> &'static [&'static str] {
                &[
                    #(#all_names),*
                ]
            }
        }
    }
}
