use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection, BlockState};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{
    math::{position::BlockPos, vector3::Vector3},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::proto_chunk::{GenerationCache, spawner_nbt};

const DUNGEON_MOBS: [&str; 4] = [
    "minecraft:skeleton",
    "minecraft:zombie",
    "minecraft:zombie",
    "minecraft:spider",
];

#[derive(Debug)]
pub struct DungeonFeature;

impl DungeonFeature {
    fn safe_set_block<T: GenerationCache>(chunk: &mut T, pos: &Vector3<i32>, state: &BlockState) {
        if !GenerationCache::get_block_state(chunk, pos)
            .to_block()
            .has_tag(&tag::Block::MINECRAFT_FEATURES_CANNOT_REPLACE)
        {
            chunk.set_block_state(pos, state);
        }
    }

    #[expect(clippy::too_many_lines)]
    pub fn generate<T: GenerationCache>(
        chunk: &mut T,
        _min_y: i16,
        _height: u16,
        _feature: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let xr = random.next_bounded_i32(2) + 2;
        let zr = random.next_bounded_i32(2) + 2;

        let min_x = -xr - 1;
        let max_x = xr + 1;
        let min_z = -zr - 1;
        let max_z = zr + 1;

        let mut hole_count = 0i32;
        for dx in min_x..=max_x {
            for dy in -1..=4i32 {
                for dz in min_z..=max_z {
                    let check_pos = pos.0.add(&Vector3::new(dx, dy, dz));
                    let solid = GenerationCache::get_block_state(chunk, &check_pos)
                        .to_state()
                        .is_solid();

                    if dy == -1 && !solid {
                        return false;
                    }
                    if dy == 4 && !solid {
                        return false;
                    }

                    let on_wall = dx == min_x || dx == max_x || dz == min_z || dz == max_z;
                    if on_wall
                        && dy == 0
                        && chunk.is_air(&check_pos)
                        && chunk.is_air(&check_pos.add(&Vector3::new(0, 1, 0)))
                    {
                        hole_count += 1;
                    }
                }
            }
        }

        if !(1..=5).contains(&hole_count) {
            return false;
        }

        for dx in min_x..=max_x {
            for dy in (-1..=3i32).rev() {
                for dz in min_z..=max_z {
                    let wall_pos = pos.0.add(&Vector3::new(dx, dy, dz));

                    let on_boundary = dx == min_x
                        || dy == -1
                        || dz == min_z
                        || dx == max_x
                        || dy == 4
                        || dz == max_z;

                    if on_boundary {
                        let below_pos = wall_pos.add(&Vector3::new(0, -1, 0));
                        let below_solid = GenerationCache::get_block_state(chunk, &below_pos)
                            .to_state()
                            .is_solid();
                        let cur_state =
                            GenerationCache::get_block_state(chunk, &wall_pos).to_state();
                        let cur_solid = cur_state.is_solid();
                        let is_chest = cur_state.id.to_block() == &Block::CHEST;

                        let world_min_y = chunk.bottom_y() as i32;
                        if wall_pos.y >= world_min_y && !below_solid {
                            chunk.set_block_state(&wall_pos, Block::CAVE_AIR.default_state);
                        } else if cur_solid && !is_chest {
                            if dy == -1 && random.next_bounded_i32(4) != 0 {
                                Self::safe_set_block(
                                    chunk,
                                    &wall_pos,
                                    Block::MOSSY_COBBLESTONE.default_state,
                                );
                            } else {
                                Self::safe_set_block(
                                    chunk,
                                    &wall_pos,
                                    Block::COBBLESTONE.default_state,
                                );
                            }
                        }
                    } else {
                        let state = GenerationCache::get_block_state(chunk, &wall_pos).to_state();
                        let is_chest = state.id.to_block() == &Block::CHEST;
                        let is_spawner = state.id.to_block() == &Block::SPAWNER;
                        if !is_chest && !is_spawner {
                            Self::safe_set_block(chunk, &wall_pos, Block::CAVE_AIR.default_state);
                        }
                    }
                }
            }
        }

        for _ in 0..2 {
            for _ in 0..3 {
                let cx = pos.0.x + random.next_bounded_i32(xr * 2 + 1) - xr;
                let cy = pos.0.y;
                let cz = pos.0.z + random.next_bounded_i32(zr * 2 + 1) - zr;
                let chest_pos = Vector3::new(cx, cy, cz);

                if !chunk.is_air(&chest_pos) {
                    continue;
                }

                let wall_count = BlockDirection::horizontal()
                    .iter()
                    .filter(|d| {
                        GenerationCache::get_block_state(chunk, &chest_pos.add(&d.to_offset()))
                            .to_state()
                            .is_solid()
                    })
                    .count();

                if wall_count == 1 {
                    let chest_state =
                        crate::generation::structure::structures::StructurePiece::reorient(
                            &chest_pos,
                            Block::CHEST.default_state,
                            |p| GenerationCache::get_block_state(chunk, p),
                        );

                    chunk.set_block_state(&chest_pos, chest_state);

                    let loot_seed = random.next_i64();
                    let mut chest_nbt = NbtCompound::new();
                    chest_nbt.put_string("id", "minecraft:chest".to_string());
                    chest_nbt.put_int("x", chest_pos.x);
                    chest_nbt.put_int("y", chest_pos.y);
                    chest_nbt.put_int("z", chest_pos.z);
                    chest_nbt
                        .put_string("LootTable", "minecraft:chests/simple_dungeon".to_string());
                    chest_nbt.put_long("LootTableSeed", loot_seed);
                    chunk.add_block_entity(&chest_pos, chest_nbt);

                    break;
                }
            }
        }

        Self::safe_set_block(chunk, &pos.0, Block::SPAWNER.default_state);
        if GenerationCache::get_block_state(chunk, &pos.0).to_block() != &Block::SPAWNER {
            return true;
        }
        let mob = DUNGEON_MOBS[random.next_bounded_i32(DUNGEON_MOBS.len() as i32) as usize];

        chunk.add_block_entity(&pos.0, spawner_nbt(&pos.0, mob));

        true
    }
}
