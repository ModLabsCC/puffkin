//! NBT Structure Template System
//!
//! This module provides functionality for loading and placing Minecraft structure
//! templates from `.nbt` files. This enables exact vanilla structure matching and
//! dramatically simplifies implementing structures like igloos, shipwrecks, villages, etc.
//!
//! # Architecture
//!
//! - [`StructureTemplate`]: Represents a loaded NBT template with size, palette, and blocks
//! - [`StructureTemplate::place_in_world`]: Places one through a [`BlockPlacer`]
//! - [`TemplateStructurePiece`]: A structure piece that is a template
//! - [`StructureProcessor`]: Changes the blocks of a template while it is placed
//! - [`TemplateCache`]: Lazy-loading cache for embedded template files

mod block_state_resolver;
mod cache;
mod placement;
pub mod processor;
mod structure_template;
mod template_piece;

pub use block_state_resolver::BlockStateResolver;
pub use cache::{
    TemplateCache, all_embedded_datapack_names, all_pool_names, all_structure_names,
    all_template_names, get_template, global_cache,
};
pub use placement::{
    BlockPlacer, RegionPlacer, block_entity_type, new_block_entity, set_block_entity_loot_table,
};
pub use processor::{
    StructureProcessor, clear_dynamic_processors, load_processor_list,
    register_dynamic_processor_list,
};
pub use puffkin_data::{BlockState, Mirror as BlockMirror, Rotation as BlockRotation};
pub use structure_template::{
    JigsawBlockInfo, MAX_STRUCTURE_ARRAY_LENGTH, Palette, PaletteEntry, SimplePalette,
    StructureBlockInfo, StructureEntityInfo, StructurePlaceSettings, StructureTemplate,
    TemplateBlock, TemplateEntity,
};
pub use template_piece::{TemplatePiece, TemplateStructurePiece};
