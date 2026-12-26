use std::sync::Arc;

use puffkin_util::{
    math::{block_box::BlockBox, vector3::Vector3},
    random::RandomGenerator,
};

use super::{
    BlockPlacer, BlockStateResolver, PaletteEntry, StructurePlaceSettings, StructureTemplate,
    get_template,
};
use crate::generation::structure::{
    piece::StructurePieceType,
    structures::{StructurePiece, StructurePieceBase},
};

/// The fields of vanilla's `TemplateStructurePiece`.
pub struct TemplatePiece {
    pub piece: StructurePiece,
    pub template_name: String,
    pub template: Arc<StructureTemplate>,
    pub place_settings: StructurePlaceSettings,
    pub template_position: Vector3<i32>,
}

impl TemplatePiece {
    /// `None` if there is no such template.
    #[must_use]
    pub fn new(
        piece_type: StructurePieceType,
        template_name: &str,
        place_settings: StructurePlaceSettings,
        template_position: Vector3<i32>,
    ) -> Option<Self> {
        let template = get_template(template_name)?;
        let bounding_box = template.get_bounding_box(&place_settings, template_position);
        Some(Self {
            piece: StructurePiece::new(piece_type, bounding_box, 0),
            template_name: template_name.to_string(),
            template,
            place_settings,
            template_position,
        })
    }

    pub fn translate(&mut self, x: i32, y: i32, z: i32) {
        self.piece.translate(x, y, z);
        self.template_position += Vector3::new(x, y, z);
    }
}

/// A piece of a structure that is a template, like the subclasses of vanilla's
/// `TemplateStructurePiece`.
pub trait TemplateStructurePiece: Send + Sync + 'static {
    fn template_piece(&self) -> &TemplatePiece;

    fn template_piece_mut(&mut self) -> &mut TemplatePiece;

    /// Vanilla `handleDataMarker`: what a structure block in data mode stands for.
    fn handle_data_marker(
        &mut self,
        _marker: &str,
        _pos: Vector3<i32>,
        _level: &mut dyn BlockPlacer,
        _random: &mut RandomGenerator,
    ) {
    }

    /// Vanilla `postProcess`.
    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        reference_pos: Vector3<i32>,
    ) {
        self.place_template(level, random, chunk_box, reference_pos);
    }

    /// Vanilla `TemplateStructurePiece.postProcess`, for pieces that do more than that.
    fn place_template(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        reference_pos: Vector3<i32>,
    ) {
        let this = self.template_piece_mut();
        this.place_settings.bounding_box = Some(*chunk_box);
        let position = this.template_position;
        let template = Arc::clone(&this.template);
        this.piece.bounding_box = template.get_bounding_box(&this.place_settings, position);
        if !template.place_in_world(level, position, reference_pos, &this.place_settings, random) {
            return;
        }

        let filter = |name| template.filter_blocks(position, &this.place_settings, name);
        let markers = filter("minecraft:structure_block");
        let jigsaws = filter("minecraft:jigsaw");
        for (pos, nbt) in markers {
            if nbt.get_string("mode") == Some("DATA") {
                let marker = nbt.get_string("metadata").unwrap_or_default();
                self.handle_data_marker(marker, pos, level, random);
            }
        }
        for (pos, nbt) in jigsaws {
            let final_state = nbt.get_string("final_state").unwrap_or("minecraft:air");
            if let Some(state) =
                BlockStateResolver::resolve_simple(&PaletteEntry::from_string(final_state))
            {
                level.set_block_state(&pos, state);
            }
        }
    }
}

impl<P: TemplateStructurePiece> StructurePieceBase for P {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn get_structure_piece(&self) -> &StructurePiece {
        &self.template_piece().piece
    }

    fn get_structure_piece_mut(&mut self) -> &mut StructurePiece {
        &mut self.template_piece_mut().piece
    }

    fn translate(&mut self, x: i32, y: i32, z: i32) {
        self.template_piece_mut().translate(x, y, z);
    }

    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        reference_pos: Vector3<i32>,
    ) {
        TemplateStructurePiece::post_process(self, level, random, chunk_box, reference_pos);
    }
}
