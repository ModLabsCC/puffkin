use std::sync::Arc;

use puffkin_data::{BlockDirection, entity::EntityType, fluid::Fluid};
use puffkin_util::{
    GameMode, HeightMap,
    math::{position::BlockPos, vector2::Vector2, vector3::Vector3},
};
use puffkin_world::{ProtoChunk, chunk::ChunkHeightmapType};
use tracing::{error, warn};

use crate::{entity::Entity, world::World};

impl World {
    /// Vanilla `MinecraftServer.setInitialSpawn`: puts the spawn of a new world on the ground.
    pub(crate) async fn set_initial_spawn(&self) {
        if self.level_info.load().initialized {
            return;
        }
        let Some(spawn) = self.find_initial_spawn().await else {
            warn!("Failed to load the chunks around the world spawn");
            return;
        };
        self.level_info.rcu(|info| {
            // A plugin or a load function can have set the spawn during the search.
            if info.initialized {
                return Arc::clone(info);
            }
            let mut info = (**info).clone();
            info.spawn_dimension = self.dimension.minecraft_name.to_string();
            info.spawn_x = spawn.0.x;
            info.spawn_y = spawn.0.y;
            info.spawn_z = spawn.0.z;
            info.initialized = true;
            Arc::new(info)
        });
        if let Some(server) = self.server.upgrade()
            && let Err(err) = server.save_world_spawn(self)
        {
            error!("Failed to save the initial world spawn: {err}");
        }
    }

    /// `None` when a chunk cannot be loaded.
    async fn find_initial_spawn(&self) -> Option<BlockPos> {
        const SEARCH_DIAMETER: i32 = 11;
        let generator = self.level.world_gen();
        let origin = generator.find_spawn_position().chunk_position();
        let (mut x, mut z) = (0, 0);
        let (mut step_x, mut step_z) = (0, -1);
        for _ in 0..SEARCH_DIAMETER * SEARCH_DIAMETER {
            let chunk = Vector2::new(origin.x + x, origin.y + z);
            self.level.try_get_or_fetch_chunk(chunk, |_| ()).await?;
            if let Some(spawn) = self.spawn_pos_in_chunk(chunk) {
                return Some(spawn);
            }
            // The chunks form a spiral, which turns at these corners.
            if x == z || (x < 0 && x == -z) || (x > 0 && x == 1 - z) {
                (step_x, step_z) = (-step_z, step_x);
            }
            x += step_x;
            z += step_z;
        }
        Some(BlockPos::new(
            (origin.x << 4) + 8,
            generator.spawn_height(),
            (origin.y << 4) + 8,
        ))
    }

    /// Vanilla `PlayerSpawnFinder.getSpawnPosInChunk`.
    fn spawn_pos_in_chunk(&self, chunk: Vector2<i32>) -> Option<BlockPos> {
        let (min_x, min_z) = (chunk.x << 4, chunk.y << 4);
        (min_x..min_x + 16)
            .find_map(|x| (min_z..min_z + 16).find_map(|z| self.level_respawn_pos(x, z)))
    }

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
            let offset = self.random.next_spawn_search().next_bounded_i32(count);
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
        let top = if self.dimension.has_ceiling {
            self.level.world_gen().spawn_height()
        } else {
            self.get_heightmap_height(ChunkHeightmapType::MotionBlocking, x, z)
        };
        if top < self.min_y {
            return None;
        }
        let surface = self.get_heightmap_height(ChunkHeightmapType::WorldSurface, x, z);
        if surface <= top {
            // Puffkin doesn't store OCEAN_FLOOR. Its predicate on the surface
            // block tells us whether the two heights differ.
            let state = self.get_block_state(&BlockPos::new(x, surface, z));
            if surface >= self.min_y
                && !ProtoChunk::counts_for_heightmap(
                    HeightMap::OceanFloor,
                    state,
                    state.id.to_block_id(),
                )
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
    use crate::test_support;
    use puffkin_data::{
        Block,
        dimension::Dimension,
        game_rules::{GameRule, GameRuleValue},
    };
    use puffkin_util::math::position::BlockPos;
    use puffkin_world::{chunk::ChunkData, world::BlockFlags};

    #[tokio::test]
    async fn a_new_world_gets_its_spawn_on_the_ground() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let origin = world
            .level
            .world_gen()
            .find_spawn_position()
            .chunk_position();
        world
            .level
            .loaded_chunks
            .insert(origin, ChunkData::empty_sync(origin.x, origin.y));
        let floor = BlockPos::new((origin.x << 4) + 3, 70, (origin.y << 4) + 5);
        world.set_block_state(&floor, Block::STONE.default_state.id, BlockFlags::empty());
        world.set_initial_spawn().await;
        assert_eq!(world.get_spawn_location().0, floor.up());

        world.set_block_state(
            &floor.up(),
            Block::STONE.default_state.id,
            BlockFlags::empty(),
        );
        world.set_initial_spawn().await;
        assert_eq!(world.get_spawn_location().0, floor.up());
        Ok(())
    }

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
