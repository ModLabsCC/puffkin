mod layout;

use std::sync::{Arc, Mutex};

use puffkin_data::{BlockDirection, Rotation, item::Item, item_stack::ItemStack};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::{
    math::vector3::Vector3,
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::positions::chunk_pos::{start_block_x, start_block_z};
use crate::generation::structure::{
    piece::StructurePieceType,
    structures::{
        StructureGenerator, StructureGeneratorContext, StructurePiecesCollector, StructurePosition,
    },
    template::{BlockPlacer, TemplatePiece, TemplateStructurePiece, set_block_entity_loot_table},
};

use self::layout::{EndCityLayout, PieceDescriptor};

const LOOT_TABLE: &str = "minecraft:chests/end_city_treasure";

pub struct EndCityGenerator;

impl StructureGenerator for EndCityGenerator {
    fn get_structure_position(
        &self,
        mut context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition> {
        let rotation = Rotation::from_index(context.random.next_bounded_i32(4) as u8);
        let x = start_block_x(context.chunk_x) + 7;
        let z = start_block_z(context.chunk_z) + 7;
        let start_pos = context.lowest_y_in_5_by_5_box(x, z, rotation);
        if start_pos.0.y < 60 {
            return None;
        }

        let descriptors = EndCityLayout::create(start_pos.0, rotation, &mut context.random)?;
        let mut collector = StructurePiecesCollector::default();
        for descriptor in descriptors {
            collector.add_piece(Box::new(EndCityPiece::new(&descriptor)?));
        }
        Some(StructurePosition {
            start_pos,
            collector: Arc::new(Mutex::new(collector)),
        })
    }
}

struct EndCityPiece {
    template: TemplatePiece,
}

impl EndCityPiece {
    fn new(descriptor: &PieceDescriptor) -> Option<Self> {
        TemplatePiece::new(
            StructurePieceType::EndCity,
            &format!("end_city/{}", descriptor.template_name),
            descriptor.place_settings(),
            descriptor.template_position,
        )
        .map(|template| Self { template })
    }

    fn item_frame_nbt(&self, position: Vector3<i32>) -> NbtCompound {
        let facing = match self.template.place_settings.rotation {
            Rotation::None => BlockDirection::South,
            Rotation::Clockwise90 => BlockDirection::West,
            Rotation::Rotate180 => BlockDirection::North,
            Rotation::CounterClockwise90 => BlockDirection::East,
        };
        let offset = facing.to_offset();
        let mut nbt = entity_nbt(
            "minecraft:item_frame",
            Vector3::new(
                f64::from(position.x) + 0.5 - f64::from(offset.x) * 0.46875,
                f64::from(position.y) + 0.5,
                f64::from(position.z) + 0.5 - f64::from(offset.z) * 0.46875,
            ),
        );
        nbt.put_byte("Facing", facing.to_index() as i8);
        nbt.put(
            "block_pos",
            NbtTag::IntArray(vec![position.x, position.y, position.z]),
        );
        nbt.put_byte("ItemRotation", 0);
        nbt.child_tags.insert(
            "Rotation".into(),
            NbtTag::List(vec![
                match facing {
                    BlockDirection::South => 0.0f32,
                    BlockDirection::West => 90.0,
                    BlockDirection::North => 180.0,
                    BlockDirection::East => 270.0,
                    BlockDirection::Down | BlockDirection::Up => unreachable!(),
                }
                .into(),
                0.0f32.into(),
            ]),
        );
        if let Some(item) = ItemStack::new(1, &Item::ELYTRA).to_nbt() {
            nbt.put_compound("Item", item);
        }
        nbt
    }
}

impl TemplateStructurePiece for EndCityPiece {
    fn template_piece(&self) -> &TemplatePiece {
        &self.template
    }

    fn template_piece_mut(&mut self) -> &mut TemplatePiece {
        &mut self.template
    }

    fn handle_data_marker(
        &mut self,
        marker: &str,
        pos: Vector3<i32>,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
    ) {
        if marker.starts_with("Chest") {
            let chest = pos - Vector3::new(0, 1, 0);
            let bounds = self.template.place_settings.bounding_box;
            if bounds.is_none_or(|bounds| bounds.contains_pos(&chest)) {
                set_block_entity_loot_table(level, random, chest, LOOT_TABLE);
            }
        } else if marker.starts_with("Sentry") {
            let center = pos.to_f64() + Vector3::new(0.5, 0.0, 0.5);
            level.add_entity(entity_nbt("minecraft:shulker", center), false);
        } else if marker.starts_with("Elytra") {
            level.add_entity(self.item_frame_nbt(pos), false);
        }
    }
}

fn entity_nbt(id: &str, position: Vector3<f64>) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    nbt.put_string("id", id.to_string());
    nbt.put(
        "Pos",
        NbtTag::List(vec![
            position.x.into(),
            position.y.into(),
            position.z.into(),
        ]),
    );
    nbt.put(
        "Motion",
        NbtTag::List(vec![0.0.into(), 0.0.into(), 0.0.into()]),
    );
    nbt.put("Rotation", NbtTag::List(vec![0.0f32.into(), 0.0f32.into()]));
    nbt
}

#[cfg(test)]
mod tests {
    use puffkin_data::dimension::Dimension;
    use puffkin_util::random::legacy_rand::LegacyRand;

    use crate::generation::structure::{state::GenerationHeights, structures::HeightSampler};

    use super::*;

    struct RecordingHeightSampler {
        calls: Vec<(i32, i32)>,
        heights: std::vec::IntoIter<i32>,
    }

    impl HeightSampler for RecordingHeightSampler {
        fn estimate_height(&mut self, block_x: i32, block_z: i32) -> i32 {
            self.calls.push((block_x, block_z));
            self.heights.next().unwrap()
        }
    }

    #[test]
    fn start_position_uses_java_five_by_five_corner_sampling() {
        let seed = 42;
        let mut expected_random = RandomGenerator::Legacy(LegacyRand::from_seed(seed));
        let rotation = Rotation::from_index(expected_random.next_bounded_i32(4) as u8);
        let (offset_x, offset_z) = match rotation {
            Rotation::None => (5, 5),
            Rotation::Clockwise90 => (-5, 5),
            Rotation::Rotate180 => (-5, -5),
            Rotation::CounterClockwise90 => (5, -5),
        };
        let mut sampler = RecordingHeightSampler {
            calls: Vec::new(),
            heights: vec![74, 70, 72, 73].into_iter(),
        };
        let position = EndCityGenerator
            .get_structure_position(StructureGeneratorContext {
                seed: seed as i64,
                chunk_x: 3,
                chunk_z: -2,
                random: RandomGenerator::Legacy(LegacyRand::from_seed(seed)),
                heights: GenerationHeights::of_dimension(&Dimension::THE_END),
                height_sampler: Some(&mut sampler),
                structure_key: None,
            })
            .unwrap();
        let x = 3 * 16 + 7;
        let z = -2 * 16 + 7;
        assert_eq!(
            sampler.calls,
            vec![
                (x, z),
                (x, z + offset_z),
                (x + offset_x, z),
                (x + offset_x, z + offset_z),
            ]
        );
        assert_eq!(position.start_pos.0, Vector3::new(x, 69, z));
    }

    #[test]
    fn terrain_below_sixty_rejects_the_city() {
        let mut sampler = RecordingHeightSampler {
            calls: Vec::new(),
            heights: vec![70, 59, 70, 70].into_iter(),
        };
        assert!(
            EndCityGenerator
                .get_structure_position(StructureGeneratorContext {
                    seed: 0,
                    chunk_x: 0,
                    chunk_z: 0,
                    random: RandomGenerator::Legacy(LegacyRand::from_seed(0)),
                    heights: GenerationHeights::of_dimension(&Dimension::THE_END),
                    height_sampler: Some(&mut sampler),
                    structure_key: None,
                })
                .is_none()
        );
    }

    #[test]
    fn elytra_frame_matches_vanilla_ship_marker() {
        let descriptor = PieceDescriptor::new(
            "ship",
            Vector3::new(-4888, 123, -4393),
            Rotation::CounterClockwise90,
            true,
        )
        .unwrap();
        let nbt = EndCityPiece::new(&descriptor)
            .unwrap()
            .item_frame_nbt(Vector3::new(-4881, 128, -4399));
        assert_eq!(
            nbt.get_byte("Facing"),
            Some(BlockDirection::East.to_index() as i8)
        );
        assert_eq!(
            nbt.get_compound("Item")
                .and_then(|item| item.get_string("id")),
            Some("minecraft:elytra")
        );
        assert_eq!(
            nbt.get_int_array("block_pos"),
            Some(&[-4881, 128, -4399][..])
        );
        assert_eq!(
            nbt.get_list("Pos"),
            Some(&[(-4880.96875).into(), 128.5.into(), (-4398.5).into(),][..])
        );
        assert_eq!(
            nbt.get_list("Rotation")
                .and_then(|rotation| rotation[0].extract_float()),
            Some(270.0)
        );
    }
}
