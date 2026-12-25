use puffkin_data::{BlockDirection, BlockState, Mirror, Rotation, fluid::Fluid};
use puffkin_util::{
    math::{position::BlockPos, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use super::set_block_with_entity;
use crate::generation::{
    proto_chunk::GenerationCache,
    structure::template::{BlockStateResolver, StructureTemplate, get_template},
};

/// Places one of several structure templates centred on the origin.
pub struct TemplateFeature {
    pub templates: Vec<TemplateEntry>,
}

pub struct TemplateEntry {
    pub id: &'static str,
    pub weight: i32,
}

impl TemplateFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        random: &mut RandomGenerator,
        origin: BlockPos,
    ) -> bool {
        let Some(entry) = self.random_entry(random) else {
            return false;
        };
        let rotation = Rotation::from_index(random.next_bounded_i32(4) as u8);
        let Some(template) = get_template(entry.id) else {
            return false;
        };
        // `StructurePlaceSettings.getRandomPalette` draws even for a single palette.
        random.next_bounded_i32(template.palettes().len() as i32);
        place_in_world(chunk, &template, rotation, origin);
        true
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

/// `StructureTemplate.placeInWorld` for templates without entities and block entity data.
fn place_in_world<T: GenerationCache>(
    chunk: &mut T,
    template: &StructureTemplate,
    rotation: Rotation,
    origin: BlockPos,
) {
    let size = template.size;
    let world_pos = |pos: Vector3<i32>| {
        let (x, z) = rotation.rotate_offset(pos.x - size.x / 2, pos.z - size.z / 2);
        origin.add(x, pos.y, z)
    };

    let mut dry = Vec::new();
    let mut locked_fluids = Vec::new();
    for block in &template.blocks {
        let Some(state) = BlockStateResolver::resolve(
            &template.palette[block.state as usize],
            rotation,
            Mirror::None,
        ) else {
            continue;
        };
        let pos = world_pos(block.pos);
        let had_water_source = is_water_source(chunk, pos);
        if state.is_liquid() {
            locked_fluids.push(pos);
        } else if let Some(waterlogged) = state.set_waterlogged(true) {
            if had_water_source {
                set_block_with_entity(chunk, pos, waterlogged);
                continue;
            }
            dry.push((pos, waterlogged));
        }
        set_block_with_entity(chunk, pos, state);
    }
    fill_from_neighbors(chunk, dry, &locked_fluids);

    // The shape updates at the end make every fluid in and around the template flow.
    for block in &template.blocks {
        let pos = world_pos(block.pos);
        schedule_fluid_tick(chunk, pos);
        for direction in BlockDirection::all() {
            let neighbor = block.pos + direction.to_offset();
            let inside = (0..size.x).contains(&neighbor.x)
                && (0..size.y).contains(&neighbor.y)
                && (0..size.z).contains(&neighbor.z);
            if !inside {
                schedule_fluid_tick(chunk, world_pos(neighbor));
            }
        }
    }
}

/// Water around the template flows into its blocks that can hold some.
fn fill_from_neighbors<T: GenerationCache>(
    chunk: &mut T,
    mut dry: Vec<(BlockPos, &'static BlockState)>,
    locked_fluids: &[BlockPos],
) {
    let mut filled = true;
    while filled {
        filled = false;
        dry.retain(|(pos, waterlogged)| {
            let has_source = BlockDirection::all().into_iter().any(|direction| {
                let neighbor = pos.offset(direction.to_offset());
                direction != BlockDirection::Down
                    && is_water_source(chunk, neighbor)
                    && !locked_fluids.contains(&neighbor)
            });
            if has_source {
                chunk.set_block_state(&pos.0, waterlogged);
                filled = true;
            }
            !has_source
        });
    }
}

fn is_water_source<T: GenerationCache>(chunk: &T, pos: BlockPos) -> bool {
    let (fluid, state) = chunk.get_fluid_and_fluid_state(&pos.0);
    fluid.id == Fluid::WATER.id && state.is_source
}

fn schedule_fluid_tick<T: GenerationCache>(chunk: &mut T, pos: BlockPos) {
    let (fluid, _) = chunk.get_fluid_and_fluid_state(&pos.0);
    if fluid.id != Fluid::EMPTY.id
        && let Some(target) = chunk.get_chunk_mut(pos.0.x >> 4, pos.0.z >> 4)
    {
        target.schedule_fluid_tick(pos.0.x, pos.0.y, pos.0.z, fluid);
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
        *get_world_gen(
            Seed(1),
            Dimension::OVERWORLD,
            false,
            Vec::new(),
            String::new(),
        )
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
            place_in_world(&mut chunk, &template, rotation, ORIGIN);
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
