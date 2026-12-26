use puffkin_data::Block;
use puffkin_util::{
    BlockDirection,
    math::{block_box::BlockBox, vector3::Vector3},
    random::RandomGenerator,
};

use crate::generation::structure::{
    piece::StructurePieceType,
    structures::{
        StructurePiece, StructurePieceBase, StructurePiecesCollector,
        nether_fortress::NetherFortressPiece,
    },
    template::BlockPlacer,
};

/// 4-way interior corridor crossing (5 × 7 × 5).
pub struct CorridorCrossingPiece {
    pub piece: NetherFortressPiece,
}

impl CorridorCrossingPiece {
    pub fn create(
        collector: &mut StructurePiecesCollector,
        x: i32,
        y: i32,
        z: i32,
        orientation: BlockDirection,
        chain_length: u32,
    ) -> Option<Box<dyn StructurePieceBase>> {
        let bbox = BlockBox::rotated(x, y, z, -1, 0, 0, 5, 7, 5, &orientation);
        if !NetherFortressPiece::is_in_bounds(&bbox) || collector.get_intersecting(&bbox).is_some()
        {
            return None;
        }

        let mut piece = NetherFortressPiece::new(
            StructurePieceType::NetherFortressCorridorCrossing,
            chain_length,
            bbox,
        );
        piece.piece.set_facing(Some(orientation));
        Some(Box::new(Self { piece }))
    }
}

impl StructurePieceBase for CorridorCrossingPiece {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn get_structure_piece(&self) -> &StructurePiece {
        &self.piece.piece
    }

    fn get_structure_piece_mut(&mut self) -> &mut StructurePiece {
        &mut self.piece.piece
    }

    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        _random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        _reference_pos: Vector3<i32>,
    ) {
        let bb = *chunk_box;
        let p = &self.piece.piece;
        let nb = Block::NETHER_BRICKS.default_state;
        let air = Block::AIR.default_state;

        p.fill_with_outline(level, &bb, false, 0, 0, 0, 4, 1, 4, nb, nb);
        p.fill_with_outline(level, &bb, false, 0, 2, 0, 4, 5, 4, air, air);

        // Four corner pillars
        p.fill_with_outline(level, &bb, false, 0, 2, 0, 0, 5, 0, nb, nb);
        p.fill_with_outline(level, &bb, false, 4, 2, 0, 4, 5, 0, nb, nb);
        p.fill_with_outline(level, &bb, false, 0, 2, 4, 0, 5, 4, nb, nb);
        p.fill_with_outline(level, &bb, false, 4, 2, 4, 4, 5, 4, nb, nb);

        // Ceiling
        p.fill_with_outline(level, &bb, false, 0, 6, 0, 4, 6, 4, nb, nb);

        for i in 0..=4i32 {
            for j in 0..=4i32 {
                p.fill_downwards(level, nb, i, -1, j, &bb);
            }
        }
    }
}
