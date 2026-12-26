use std::sync::Arc;

use puffkin_data::{Block, BlockDirection, BlockId, BlockState};
use puffkin_util::{
    HeightMap,
    math::{block_box::BlockBox, position::BlockPos, vector3::Vector3},
    random::RandomGenerator,
};

use crate::generation::structure::{
    piece::StructurePieceType,
    structures::{
        StructureGenerator, StructureGeneratorContext, StructurePiece, StructurePieceBase,
        StructurePiecesCollector, StructurePosition,
    },
    template::BlockPlacer,
};

const BASE_BLOCKS: [BlockId; 5] = [
    BlockId::SANDSTONE,
    BlockId::STONE,
    BlockId::ANDESITE,
    BlockId::GRANITE,
    BlockId::DIORITE,
];

pub struct BuriedTreasureGenerator;

impl StructureGenerator for BuriedTreasureGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let x = (context.chunk_x << 4) + 9;
        let z = (context.chunk_z << 4) + 9;

        let bounding_box = BlockBox::new(x, 90, z, x, 90, z);

        let mut collector = StructurePiecesCollector::default();
        collector.add_piece(Box::new(BuriedTreasurePiece {
            piece: StructurePiece::new(StructurePieceType::BuriedTreasure, bounding_box, 0),
        }));

        Some(StructurePosition {
            start_pos: context.on_top_of_chunk_center(HeightMap::OceanFloorWg),
            collector: Arc::new(collector.into()),
        })
    }
}

pub struct BuriedTreasurePiece {
    piece: StructurePiece,
}

impl StructurePieceBase for BuriedTreasurePiece {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn get_structure_piece(&self) -> &StructurePiece {
        &self.piece
    }

    fn get_structure_piece_mut(&mut self) -> &mut StructurePiece {
        &mut self.piece
    }

    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        _reference_pos: Vector3<i32>,
    ) {
        let is_liquid =
            |state: &BlockState| [BlockId::WATER, BlockId::LAVA].contains(&state.id.to_block_id());
        let is_open = |state: &BlockState| state.is_air() || is_liquid(state);

        let mut pos = self.piece.bounding_box.min;
        pos.y = level.get_height(HeightMap::OceanFloorWg, pos.x, pos.z);
        while pos.y > level.min_y() {
            let below = level.get_block_state(&BlockPos(pos).down().0).to_state();
            if !BASE_BLOCKS.contains(&below.id.to_block_id()) {
                pos.y -= 1;
                continue;
            }

            let current = level.get_block_state(&pos).to_state();
            let soft = if is_open(current) {
                Block::SAND.default_state
            } else {
                current
            };
            for direction in BlockDirection::all() {
                let neighbour = pos + direction.to_offset();
                if !is_open(level.get_block_state(&neighbour).to_state()) {
                    continue;
                }
                let floats = is_open(
                    level
                        .get_block_state(&BlockPos(neighbour).down().0)
                        .to_state(),
                );
                let state = if floats && direction != BlockDirection::Up {
                    below
                } else {
                    soft
                };
                level.set_block_state(&neighbour, state);
            }

            self.piece.bounding_box = BlockBox::from_pos(BlockPos(pos));
            StructurePiece::create_chest_at(
                level,
                chunk_box,
                random,
                pos,
                "minecraft:chests/buried_treasure",
            );
            return;
        }
    }
}
