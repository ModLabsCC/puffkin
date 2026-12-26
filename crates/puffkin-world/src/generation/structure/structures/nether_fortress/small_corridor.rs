use puffkin_data::{Block, block_properties::OakFenceLikeProperties};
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

/// Straight interior corridor segment (5 × 7 × 5).
/// This is also the fallback piece returned by the generation logic.
pub struct SmallCorridorPiece {
    pub piece: NetherFortressPiece,
}

impl SmallCorridorPiece {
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
            StructurePieceType::NetherFortressSmallCorridor,
            chain_length,
            bbox,
        );
        piece.piece.set_facing(Some(orientation));
        Some(Box::new(Self { piece }))
    }
}

impl StructurePieceBase for SmallCorridorPiece {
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

        let fence = |north: bool, south: bool| {
            let mut props = OakFenceLikeProperties::default(&Block::NETHER_BRICK_FENCE);
            props.north = north;
            props.south = south;
            puffkin_data::BlockState::from_id(props.to_state_id(&Block::NETHER_BRICK_FENCE))
        };
        let f_ns = fence(true, true);

        p.fill_with_outline(level, &bb, false, 0, 0, 0, 4, 1, 4, nb, nb);
        p.fill_with_outline(level, &bb, false, 0, 2, 0, 4, 5, 4, air, air);

        // Side walls
        p.fill_with_outline(level, &bb, false, 0, 2, 0, 0, 5, 4, nb, nb);
        p.fill_with_outline(level, &bb, false, 4, 2, 0, 4, 5, 4, nb, nb);

        // Fence railings on side walls
        p.fill_with_outline(level, &bb, false, 0, 3, 1, 0, 4, 1, f_ns, f_ns);
        p.fill_with_outline(level, &bb, false, 0, 3, 3, 0, 4, 3, f_ns, f_ns);
        p.fill_with_outline(level, &bb, false, 4, 3, 1, 4, 4, 1, f_ns, f_ns);
        p.fill_with_outline(level, &bb, false, 4, 3, 3, 4, 4, 3, f_ns, f_ns);

        // Ceiling
        p.fill_with_outline(level, &bb, false, 0, 6, 0, 4, 6, 4, nb, nb);

        for i in 0..=4i32 {
            for j in 0..=4i32 {
                p.fill_downwards(level, nb, i, -1, j, &bb);
            }
        }
    }
}
