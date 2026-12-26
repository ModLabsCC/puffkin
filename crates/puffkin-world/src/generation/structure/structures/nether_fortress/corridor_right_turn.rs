use puffkin_data::{Block, block_properties::OakFenceLikeProperties};
use puffkin_util::{
    BlockDirection,
    math::{block_box::BlockBox, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::structure::{
    piece::StructurePieceType,
    structures::{
        StructurePiece, StructurePieceBase, StructurePiecesCollector,
        nether_fortress::NetherFortressPiece,
    },
    template::BlockPlacer,
};

/// Interior corridor that turns right (SE), optionally containing a chest (5 × 7 × 5).
pub struct CorridorRightTurnPiece {
    pub piece: NetherFortressPiece,
    pub contains_chest: bool,
}

impl CorridorRightTurnPiece {
    pub fn create(
        collector: &mut StructurePiecesCollector,
        random: &mut impl RandomImpl,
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

        let contains_chest = random.next_bounded_i32(3) == 0;
        let mut piece = NetherFortressPiece::new(
            StructurePieceType::NetherFortressCorridorRightTurn,
            chain_length,
            bbox,
        );
        piece.piece.set_facing(Some(orientation));
        Some(Box::new(Self {
            piece,
            contains_chest,
        }))
    }
}

impl StructurePieceBase for CorridorRightTurnPiece {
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
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        _reference_pos: Vector3<i32>,
    ) {
        let bb = *chunk_box;
        let p = &self.piece.piece;
        let nb = Block::NETHER_BRICKS.default_state;
        let air = Block::AIR.default_state;

        let fence = |west: bool, east: bool, north: bool, south: bool| {
            let mut props = OakFenceLikeProperties::default(&Block::NETHER_BRICK_FENCE);
            props.west = west;
            props.east = east;
            props.north = north;
            props.south = south;
            puffkin_data::BlockState::from_id(props.to_state_id(&Block::NETHER_BRICK_FENCE))
        };
        let f_ew = fence(true, true, false, false);
        let f_ns = fence(false, false, true, true);

        p.fill_with_outline(level, &bb, false, 0, 0, 0, 4, 1, 4, nb, nb);
        p.fill_with_outline(level, &bb, false, 0, 2, 0, 4, 5, 4, air, air);

        // Left wall (closed)
        p.fill_with_outline(level, &bb, false, 0, 2, 0, 0, 5, 4, nb, nb);
        p.fill_with_outline(level, &bb, false, 0, 3, 1, 0, 4, 1, f_ns, f_ns);
        p.fill_with_outline(level, &bb, false, 0, 3, 3, 0, 4, 3, f_ns, f_ns);

        // Front wall (closed)
        p.fill_with_outline(level, &bb, false, 4, 2, 0, 4, 5, 0, nb, nb);

        // Back wall (SE opening side)
        p.fill_with_outline(level, &bb, false, 1, 2, 4, 4, 5, 4, nb, nb);
        p.fill_with_outline(level, &bb, false, 1, 3, 4, 1, 4, 4, f_ew, f_ew);
        p.fill_with_outline(level, &bb, false, 3, 3, 4, 3, 4, 4, f_ew, f_ew);

        // Optional chest
        if self.contains_chest {
            let chest_pos = p.offset_pos(1, 2, 3);
            if bb.contains_pos(&chest_pos) {
                self.contains_chest = false;
                p.add_chest(
                    level,
                    &bb,
                    random,
                    1,
                    2,
                    3,
                    "minecraft:chests/nether_bridge",
                );
            }
        }

        // Ceiling
        p.fill_with_outline(level, &bb, false, 0, 6, 0, 4, 6, 4, nb, nb);

        for i in 0..=4i32 {
            for j in 0..=4i32 {
                p.fill_downwards(level, nb, i, -1, j, &bb);
            }
        }
    }
}
