use std::sync::Arc;

use puffkin_data::{Block, Rotation, structures::Structure};
use puffkin_util::{
    math::{block_box::BlockBox, position::BlockPos, vector3::Vector3},
    random::{RandomDeriverImpl, RandomGenerator, RandomImpl, legacy_rand::LegacyRand},
};

use crate::generation::{
    positions::chunk_pos::{start_block_x, start_block_z},
    structure::{
        piece::StructurePieceType,
        structures::{
            StructureGenerator, StructureGeneratorContext, StructurePiecesCollector,
            StructurePosition,
        },
        template::{
            BlockPlacer, StructurePlaceSettings, StructureProcessor, TemplatePiece,
            TemplateStructurePiece,
        },
    },
};

pub const FOSSILS: [&str; 14] = [
    "nether_fossils/fossil_1",
    "nether_fossils/fossil_2",
    "nether_fossils/fossil_3",
    "nether_fossils/fossil_4",
    "nether_fossils/fossil_5",
    "nether_fossils/fossil_6",
    "nether_fossils/fossil_7",
    "nether_fossils/fossil_8",
    "nether_fossils/fossil_9",
    "nether_fossils/fossil_10",
    "nether_fossils/fossil_11",
    "nether_fossils/fossil_12",
    "nether_fossils/fossil_13",
    "nether_fossils/fossil_14",
];

pub struct NetherFossilGenerator;

impl StructureGenerator for NetherFossilGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let x = start_block_x(context.chunk_x) + context.random.next_bounded_i32(16);
        let z = start_block_z(context.chunk_z) + context.random.next_bounded_i32(16);

        let height = context
            .structure_key
            .and_then(|key| Structure::get(&key).start_height)?;
        let mut y = height.get(
            &mut context.random,
            context.heights.min_y as i16,
            context.heights.height,
        );

        let sampler = context.height_sampler.as_deref_mut()?;
        let mut column_block = |y| {
            sampler
                .sample_column_block(x, z, y)
                .unwrap_or(Block::AIR.default_state)
        };
        while y > context.heights.sea_level {
            y -= 1;
            let ground = column_block(y);
            if !ground.is_air() && !ground.is_liquid() && column_block(y + 1).is_air() {
                break;
            }
        }
        // Also for a start height at the sea level, which never enters the loop.
        if y <= context.heights.sea_level {
            return None;
        }

        let rotation_index = context.random.next_bounded_i32(4) as u8;
        let rotation = Rotation::from_index(rotation_index);

        let template_index = context.random.next_bounded_i32(FOSSILS.len() as i32) as usize;
        let template_name = FOSSILS[template_index];

        let mut collector = StructurePiecesCollector::default();
        collector.add_piece(Box::new(NetherFossilPiece::new(
            template_name,
            Vector3::new(x, y, z),
            rotation,
        )?));

        Some(StructurePosition {
            start_pos: BlockPos::new(x, y, z),
            collector: Arc::new(collector.into()),
        })
    }
}

pub struct NetherFossilPiece {
    template: TemplatePiece,
}

impl NetherFossilPiece {
    #[must_use]
    pub fn new(template_name: &str, position: Vector3<i32>, rotation: Rotation) -> Option<Self> {
        let settings = StructurePlaceSettings::new()
            .set_rotation(rotation)
            .add_processor(StructureProcessor::ignore_structure_blocks_and_air());
        let template = TemplatePiece::new(
            StructurePieceType::NetherFossil,
            template_name,
            settings,
            position,
        )?;
        Some(Self { template })
    }

    fn place_dried_ghast(level: &mut dyn BlockPlacer, fossil_box: &BlockBox, chunk_box: &BlockBox) {
        let center = fossil_box.get_center();
        let mut random = LegacyRand::from_seed(level.world_seed() as u64)
            .next_splitter()
            .split_pos(center.x, center.y, center.z);
        if random.next_f32() < 0.5 {
            let size = fossil_box.max - fossil_box.min + Vector3::new(1, 1, 1);
            let x = fossil_box.min.x + random.next_bounded_i32(size.x);
            let z = fossil_box.min.z + random.next_bounded_i32(size.z);
            let pos = Vector3::new(x, fossil_box.min.y, z);
            if level.get_block_state(&pos).to_state().is_air() && chunk_box.contains_pos(&pos) {
                let rotation = Rotation::from_index(random.next_bounded_i32(4) as u8);
                level.set_block_state(&pos, Block::DRIED_GHAST.default_state.rotate(rotation));
            }
        }
    }
}

impl TemplateStructurePiece for NetherFossilPiece {
    fn template_piece(&self) -> &TemplatePiece {
        &self.template
    }

    fn template_piece_mut(&mut self) -> &mut TemplatePiece {
        &mut self.template
    }

    fn post_process(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
        reference_pos: Vector3<i32>,
    ) {
        let fossil_box = self.template.piece.bounding_box;
        let mut chunk_box = *chunk_box;
        chunk_box.encompass(&fossil_box);
        self.place_template(level, random, &chunk_box, reference_pos);
        Self::place_dried_ghast(level, &fossil_box, &chunk_box);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generation::structure::{state::GenerationHeights, structures::HeightSampler};
    use puffkin_data::{BlockState, dimension::Dimension};

    struct MockColumnSampler {
        ground_y: i32,
    }

    impl HeightSampler for MockColumnSampler {
        fn estimate_height(&mut self, _block_x: i32, _block_z: i32) -> i32 {
            self.ground_y
        }

        fn sample_column_block(
            &mut self,
            _block_x: i32,
            _block_z: i32,
            y: i32,
        ) -> Option<&'static BlockState> {
            if y > self.ground_y {
                Some(Block::AIR.default_state)
            } else {
                Some(Block::NETHERRACK.default_state)
            }
        }
    }

    #[test]
    fn nether_fossil_never_places_on_roof() {
        for seed in 0..100 {
            let mut sampler = MockColumnSampler { ground_y: 60 };
            let context = StructureGeneratorContext {
                seed,
                chunk_x: 0,
                chunk_z: 0,
                random: crate::generation::structure::structures::create_chunk_random(seed, 0, 0),
                heights: GenerationHeights::of_dimension(&Dimension::THE_NETHER),
                height_sampler: Some(&mut sampler),
                structure_key: Some(puffkin_data::structures::StructureKeys::NetherFossil),
            };
            if let Some(pos) = NetherFossilGenerator.get_structure_position(context) {
                assert!(
                    pos.start_pos.0.y <= 125,
                    "Fossil placed at {}, above logical nether height!",
                    pos.start_pos.0.y
                );
                assert!(
                    pos.start_pos.0.y > 32,
                    "Fossil placed at {}, at or below the sea level!",
                    pos.start_pos.0.y
                );
            }
        }
    }

    #[test]
    fn nether_fossil_rejects_when_no_ground_above_sea_level() {
        let mut sampler = MockColumnSampler { ground_y: 20 }; // below sea_level (32)
        let context = StructureGeneratorContext {
            seed: 42,
            chunk_x: 0,
            chunk_z: 0,
            random: crate::generation::structure::structures::create_chunk_random(42, 0, 0),
            heights: GenerationHeights::of_dimension(&Dimension::THE_NETHER),
            height_sampler: Some(&mut sampler),
            structure_key: Some(puffkin_data::structures::StructureKeys::NetherFossil),
        };
        assert!(
            NetherFossilGenerator
                .get_structure_position(context)
                .is_none()
        );
    }
}
