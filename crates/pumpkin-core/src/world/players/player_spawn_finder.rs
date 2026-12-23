use pumpkin_data::{BlockDirection, entity::EntityType, fluid::Fluid};
use pumpkin_util::{
    GameMode,
    math::{position::BlockPos, vector3::Vector3},
};
use pumpkin_world::chunk::ChunkHeightmapType;
use rand::RngExt;

use crate::{entity::Entity, world::World};

impl World {
    /// The position, yaw and pitch for a player with neither a saved place nor a respawn point.
    pub(in crate::world) async fn find_world_spawn(&self) -> (Vector3<f64>, f32, f32) {
        let (spawn, yaw, pitch) = self.get_spawn_location();
        let position = self.find_player_spawn(spawn).await.unwrap_or(spawn);
        (position.to_f64(), yaw, pitch)
    }

    /// Vanilla `PlayerSpawnFinder.findSpawn`. `None` when a chunk cannot be loaded.
    pub(in crate::world) async fn find_player_spawn(&self, spawn: BlockPos) -> Option<BlockPos> {
        const ABSOLUTE_MAX_ATTEMPTS: i32 = 1024;
        let mode = self
            .server
            .upgrade()?
            .defaultgamemode
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .gamemode;
        if mode == GameMode::Spectator {
            return Some(spawn);
        }
        if mode != GameMode::Adventure {
            let border = self
                .worldborder
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_distance_to_border(f64::from(spawn.0.x), f64::from(spawn.0.z))
                .floor() as i32;
            let radius = if border <= 1 {
                1
            } else {
                self.level_info
                    .load()
                    .game_rules
                    .respawn_radius
                    .clamp(0, i64::from(border)) as i32
            };
            let side = radius * 2 + 1;
            let count = side.saturating_mul(side).min(ABSOLUTE_MAX_ATTEMPTS);
            let step = if count <= 16 { count - 1 } else { 17 };
            let offset = rand::rng().random_range(0..count);
            for index in 0..count {
                let value = (offset + step * index) % count;
                let x = spawn.0.x + value % side - radius;
                let z = spawn.0.z + value / side - radius;
                let chunk = BlockPos::new(x, 0, z).chunk_position();
                self.level.try_get_or_fetch_chunk(chunk, |_| ()).await?;
                if let Some(pos) = self.level_respawn_pos(x, z)
                    && self.clear_for_player(pos)
                {
                    return Some(pos);
                }
            }
        }

        self.level
            .try_get_or_fetch_chunk(spawn.chunk_position(), |_| ())
            .await?;
        let mut pos = spawn;
        while pos.0.y < self.get_top_y() && !self.clear_for_player(pos) {
            pos = pos.up();
        }
        while pos.0.y > self.min_y + 1 && self.clear_for_player(pos.down()) {
            pos = pos.down();
        }
        Some(pos)
    }

    fn clear_for_player(&self, pos: BlockPos) -> bool {
        let player = &EntityType::PLAYER;
        let bounds =
            Entity::make_bounding_box(player, pos.to_f64(), &Entity::type_dimensions(player));
        self.no_block_collision(bounds)
            && !self.contains_any_liquid(bounds)
            && self.no_entity_collision(None, bounds)
    }

    fn level_respawn_pos(&self, x: i32, z: i32) -> Option<BlockPos> {
        // ChunkGenerator.getSpawnHeight for ceiling dimensions.
        const DEFAULT_SPAWN_HEIGHT: i32 = 64;
        let top = if self.dimension.has_ceiling {
            DEFAULT_SPAWN_HEIGHT
        } else {
            self.get_heightmap_height(ChunkHeightmapType::MotionBlocking, x, z)
        };
        if top < self.min_y {
            return None;
        }
        let surface = self.get_heightmap_height(ChunkHeightmapType::WorldSurface, x, z);
        if surface <= top {
            // Pumpkin doesn't store OCEAN_FLOOR. Its predicate on the surface
            // block tells us whether the two heights differ.
            let state = self.get_block_state(&BlockPos::new(x, surface, z));
            if surface >= self.min_y
                && !pumpkin_data::block_properties::blocks_movement(state, state.id.to_block_id())
            {
                return None;
            }
        }
        for y in (self.min_y..=top + 1).rev() {
            let pos = BlockPos::new(x, y, z);
            let state = self.get_block_state(&pos);
            if Fluid::of_block_state(state.id) != &Fluid::EMPTY {
                break;
            }
            if state.is_collision_face_full(BlockDirection::Up) {
                return Some(pos.up());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::ai::test_support;
    use pumpkin_data::{
        Block,
        dimension::Dimension,
        game_rules::{GameRule, GameRuleValue},
    };
    use pumpkin_util::math::position::BlockPos;
    use pumpkin_world::{chunk::ChunkData, world::BlockFlags};

    #[tokio::test]
    async fn spawn_search_finds_a_dry_floor_inside_the_respawn_radius()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let spawn = BlockPos::new(8, 70, 8);
        world
            .level
            .loaded_chunks
            .insert(spawn.chunk_position(), ChunkData::empty_sync(0, 0));
        world.set_game_rule(&GameRule::RespawnRadius, GameRuleValue::Int(1));
        world.set_block_state(
            &spawn.down(),
            Block::STONE.default_state.id,
            BlockFlags::empty(),
        );
        world.set_block_state(&spawn, Block::WATER.default_state.id, BlockFlags::empty());
        let floor = spawn.add(-1, -3, 1);
        world.set_block_state(&floor, Block::STONE.default_state.id, BlockFlags::empty());
        assert_eq!(world.find_player_spawn(spawn).await, Some(floor.up()));
        world.set_game_rule(&GameRule::RespawnRadius, GameRuleValue::Int(0));
        assert_eq!(world.find_player_spawn(spawn).await, Some(spawn.up()));
        Ok(())
    }
}
