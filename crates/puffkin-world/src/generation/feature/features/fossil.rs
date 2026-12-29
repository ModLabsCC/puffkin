use puffkin_data::{Block, Mirror, Rotation};
use puffkin_util::{
    HeightMap,
    math::{block_box::BlockBox, position::BlockPos, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::{
    proto_chunk::GenerationCache,
    structure::template::{
        RegionPlacer, StructurePlaceSettings, get_template, load_processor_list,
    },
};
use crate::world::WorldPortalExt;

#[derive(Debug)]
pub struct FossilFeature {
    pub fossil_structures: Vec<&'static str>,
    pub overlay_structures: Vec<&'static str>,
    pub fossil_processors: &'static str,
    pub overlay_processors: &'static str,
    pub max_empty_corners_allowed: u8,
}

impl FossilFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        origin: BlockPos,
    ) -> bool {
        let rotation = Rotation::from_index(random.next_bounded_i32(4) as u8);
        let index = random.next_bounded_i32(self.fossil_structures.len() as i32) as usize;
        let (Some(fossil), Some(overlay)) = (
            get_template(self.fossil_structures[index]),
            get_template(self.overlay_structures[index]),
        ) else {
            return false;
        };

        let min_y = i32::from(chunk.bottom_y());
        let chunk_corner = Vector3::new(origin.0.x & !15, min_y, origin.0.z & !15);
        let mut settings = StructurePlaceSettings::new()
            .set_rotation(rotation)
            .set_bounding_box(Some(BlockBox::new(
                chunk_corner.x - 16,
                min_y,
                chunk_corner.z - 16,
                chunk_corner.x + 31,
                min_y + i32::from(chunk.height()) - 1,
                chunk_corner.z + 31,
            )))
            .set_shares_random(true);

        let size = fossil.get_size_with_rotation(rotation);
        let low_corner = origin.add(-size.x / 2, 0, -size.z / 2).0;
        let mut lowest_surface_y = origin.0.y;
        for x in low_corner.x..low_corner.x + size.x {
            for z in low_corner.z..low_corner.z + size.z {
                lowest_surface_y =
                    lowest_surface_y.min(chunk.get_top_y(&HeightMap::OceanFloorWg, x, z));
            }
        }
        let target_y = (lowest_surface_y - 15 - random.next_bounded_i32(10)).max(min_y + 10);
        let target = fossil.get_zero_position_with_transform(
            Vector3::new(low_corner.x, target_y, low_corner.z),
            Mirror::None,
            rotation,
        );
        let empty_corners = count_empty_corners(chunk, &fossil.get_bounding_box(&settings, target));
        if empty_corners > usize::from(self.max_empty_corners_allowed) {
            return false;
        }

        let mut region = RegionPlacer {
            chunk,
            block_registry,
        };
        for (template, processors) in [
            (fossil, self.fossil_processors),
            (overlay, self.overlay_processors),
        ] {
            settings.processors = load_processor_list(processors).to_vec();
            template.place_in_world(&mut region, target, target, &settings, random);
        }
        true
    }
}

fn count_empty_corners<T: GenerationCache>(chunk: &T, bounds: &BlockBox) -> usize {
    let mut empty_corners = 0;
    for x in [bounds.min.x, bounds.max.x] {
        for y in [bounds.min.y, bounds.max.y] {
            for z in [bounds.min.z, bounds.max.z] {
                let state = GenerationCache::get_block_state(chunk, &Vector3::new(x, y, z));
                let block = state.to_block_id();
                if state.to_state().is_air() || block == Block::LAVA.id || block == Block::WATER.id
                {
                    empty_corners += 1;
                }
            }
        }
    }
    empty_corners
}
