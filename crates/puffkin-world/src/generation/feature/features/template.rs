use puffkin_data::Rotation;
use puffkin_util::{
    math::position::BlockPos,
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::{
    proto_chunk::GenerationCache,
    structure::template::{
        RegionPlacer, StructurePlaceSettings, StructureProcessor, StructureTemplate, get_template,
    },
};
use crate::world::WorldPortalExt;

/// Places one of several structure templates centred on the origin.
#[derive(Debug)]
pub struct TemplateFeature {
    pub templates: Vec<TemplateEntry>,
    pub processors: Vec<StructureProcessor>,
}

#[derive(Debug)]
pub struct TemplateEntry {
    pub id: &'static str,
    pub weight: i32,
    /// One of these at random.
    pub rotations: Vec<Rotation>,
}

impl TemplateFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        origin: BlockPos,
    ) -> bool {
        let Some(entry) = self.random_entry(random) else {
            return false;
        };
        let rotations = &entry.rotations;
        let rotation = rotations[random.next_bounded_i32(rotations.len() as i32) as usize];
        let Some(template) = get_template(entry.id) else {
            return false;
        };
        self.place_centred(chunk, block_registry, random, &template, rotation, origin)
    }

    fn place_centred<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        template: &StructureTemplate,
        rotation: Rotation,
        origin: BlockPos,
    ) -> bool {
        let (x, z) = rotation.rotate_offset(-(template.size.x / 2), -(template.size.z / 2));
        let pos = origin.add(x, 0, z).0;
        let mut settings = StructurePlaceSettings::new()
            .set_rotation(rotation)
            .set_shares_random(true);
        settings.processors.clone_from(&self.processors);
        let mut region = RegionPlacer {
            chunk,
            block_registry,
        };
        template.place_in_world(&mut region, pos, pos, &settings, random)
    }

    fn random_entry(&self, random: &mut RandomGenerator) -> Option<&TemplateEntry> {
        let total_weight = self.templates.iter().map(|entry| entry.weight).sum();
        let mut selection = random.next_bounded_i32(total_weight);
        self.templates.iter().find(|entry| {
            selection -= entry.weight;
            selection < 0
        })
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::{
        Block, configured_feature::ConfiguredFeature as Key, dimension::Dimension,
        placed_feature::PlacedFeature,
    };
    use puffkin_util::{random::xoroshiro128::Xoroshiro, world_seed::Seed};

    use super::*;
    use crate::{
        ProtoChunk,
        chunk_system::generation::tests::BlockRegistry,
        generation::{
            feature::configured_features::CONFIGURED_FEATURES, generator::WorldGenerator,
            get_world_gen,
        },
    };

    const ORIGIN: BlockPos = BlockPos::new(8, 0, 8);

    fn filled_chunk(generator: &WorldGenerator, block: &Block) -> ProtoChunk {
        let mut chunk = ProtoChunk::new(0, 0, generator);
        for pos in BlockPos::iterate(BlockPos::new(0, -16, 0), BlockPos::new(15, 16, 15)) {
            chunk.set_block_state(pos.0.x, pos.0.y, pos.0.z, block.default_state);
        }
        chunk
    }

    fn overworld() -> WorldGenerator {
        *get_world_gen(Seed(1), Dimension::OVERWORLD)
    }

    #[test]
    fn templates_turn_around_their_centre() {
        let generator = overworld();
        let template = get_template("minecraft:spring/sulfur_spring_small_1").unwrap();
        for (rotation, x, z) in [
            (Rotation::None, -1, 0),
            (Rotation::Clockwise90, 0, -1),
            (Rotation::Rotate180, 1, 0),
            (Rotation::CounterClockwise90, 0, 1),
        ] {
            let mut chunk = filled_chunk(&generator, &Block::TUFF);
            let feature = TemplateFeature {
                templates: Vec::new(),
                processors: Vec::new(),
            };
            let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(0));
            assert!(feature.place_centred(
                &mut chunk,
                &BlockRegistry,
                &mut random,
                &template,
                rotation,
                ORIGIN,
            ));
            let block = |y| chunk.get_block_state(&ORIGIN.add(x, y, z).0).to_block_id();
            assert_eq!(block(5), Block::MAGMA_BLOCK.id);
            assert_eq!(block(6), Block::POTENT_SULFUR.id);
        }
    }

    #[test]
    fn sulfur_springs_have_potent_sulfur_with_its_block_entity() {
        let generator = overworld();
        let mut chunk = filled_chunk(&generator, &Block::TUFF);
        CONFIGURED_FEATURES[&Key::SulfurSpring].generate(
            &mut chunk,
            &BlockRegistry,
            -64,
            384,
            PlacedFeature::RootedSulfurSpring,
            &mut RandomGenerator::Xoroshiro(Xoroshiro::from_seed(0)),
            ORIGIN,
        );
        let potent_sulfur = BlockPos::iterate(BlockPos::new(0, -16, 0), BlockPos::new(15, 16, 15))
            .filter(|pos| chunk.get_block_state(&pos.0).to_block_id() == Block::POTENT_SULFUR.id)
            .count();
        assert_ne!(potent_sulfur, 0);
        assert_eq!(chunk.pending_block_entities.len(), potent_sulfur);
    }
}
