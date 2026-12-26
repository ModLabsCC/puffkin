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
        stronghold::{EntranceType, StoneBrickRandomizer, StrongholdPiece},
    },
    template::BlockPlacer,
};

pub struct RightTurnPiece {
    pub piece: StrongholdPiece,
}

impl RightTurnPiece {
    pub fn create(
        collector: &mut StructurePiecesCollector,
        random: &mut impl RandomImpl,
        x: i32,
        y: i32,
        z: i32,
        orientation: BlockDirection,
        chain_length: u32,
    ) -> Option<Box<dyn StructurePieceBase>> {
        // 5x5x5 box
        let bounding_box = BlockBox::rotated(x, y, z, -1, -1, 0, 5, 5, 5, &orientation);

        if !StrongholdPiece::is_in_bounds(&bounding_box)
            || collector.get_intersecting(&bounding_box).is_some()
        {
            return None;
        }

        let mut piece = StrongholdPiece::new(
            StructurePieceType::StrongholdRightTurn,
            chain_length,
            bounding_box,
        );
        piece.piece.set_facing(Some(orientation));
        piece.entry_door = EntranceType::get_random(random);

        Some(Box::new(Self { piece }))
    }
}

impl StructurePieceBase for RightTurnPiece {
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
        let randomizer = StoneBrickRandomizer;
        let box_limit = *chunk_box;
        let p = &self.piece;
        let inner = &p.piece;

        // 1. 5x5x5 Outline (Using randomizer)
        inner.fill_outline_random(
            0,
            0,
            0,
            4,
            4,
            4,
            &randomizer,
            level,
            true,
            random,
            &box_limit,
        );

        // 2. Entrance (Z=0)
        p.generate_entrance(level, &box_limit, self.piece.entry_door, 1, 1, 0);

        // 3. Exit logic based on Facing
        let air = Block::CAVE_AIR.default_state;
        let facing = inner.facing.unwrap_or(BlockDirection::North);

        if facing == BlockDirection::North || facing == BlockDirection::East {
            // Exit on X=4 wall
            inner.fill_with_outline(level, &box_limit, false, 4, 1, 1, 4, 3, 3, air, air);
        } else {
            inner.fill_with_outline(level, &box_limit, false, 0, 1, 1, 0, 3, 3, air, air);
        }
    }
}
