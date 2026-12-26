use puffkin_data::Block;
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

/// Dead-end / terminator piece for the exterior bridge (5 × 10 × 8).
/// Generated randomly on each side and used as a fallback when no valid piece
/// can be placed.
pub struct BridgeEndPiece {
    pub piece: NetherFortressPiece,
    /// Decides how the end crumbles, so that every chunk of it gets the same shape.
    pub seed: i32,
}

impl BridgeEndPiece {
    pub fn create(
        collector: &mut StructurePiecesCollector,
        random: &mut impl RandomImpl,
        x: i32,
        y: i32,
        z: i32,
        orientation: BlockDirection,
        chain_length: u32,
    ) -> Option<Box<dyn StructurePieceBase>> {
        let bbox = BlockBox::rotated(x, y, z, -1, -3, 0, 5, 10, 8, &orientation);
        if !NetherFortressPiece::is_in_bounds(&bbox) || collector.get_intersecting(&bbox).is_some()
        {
            return None;
        }

        let seed = random.next_i32();
        let mut piece = NetherFortressPiece::new(
            StructurePieceType::NetherFortressBridgeEnd,
            chain_length,
            bbox,
        );
        piece.piece.set_facing(Some(orientation));
        Some(Box::new(Self { piece, seed }))
    }
}

impl StructurePieceBase for BridgeEndPiece {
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

        let mut rng =
            puffkin_util::random::legacy_rand::LegacyRand::from_seed(i64::from(self.seed) as u64);

        for i in 0..=4i32 {
            for j in 3..=4i32 {
                let k = rng.next_bounded_i32(8);
                p.fill_with_outline(level, &bb, false, i, j, 0, i, j, k, nb, nb);
            }
        }

        let k0 = rng.next_bounded_i32(8);
        p.fill_with_outline(level, &bb, false, 0, 5, 0, 0, 5, k0, nb, nb);

        let k1 = rng.next_bounded_i32(8);
        p.fill_with_outline(level, &bb, false, 4, 5, 0, 4, 5, k1, nb, nb);

        for i in 0..=4i32 {
            let j = rng.next_bounded_i32(5);
            p.fill_with_outline(level, &bb, false, i, 2, 0, i, 2, j, nb, nb);
        }

        for i in 0..=4i32 {
            for j in 0..=1i32 {
                let k = rng.next_bounded_i32(3);
                p.fill_with_outline(level, &bb, false, i, j, 0, i, j, k, nb, nb);
            }
        }
    }
}
