use std::{
    num::NonZero,
    sync::{Arc, PoisonError, atomic::Ordering},
    time::Duration,
};

use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_world::chunk_system::ChunkLoading;
use tokio::time::timeout;
use uuid::Uuid;

use crate::{server::Server, world::World};

/// How long the player waits for the chunk they will stand in.
const LIMIT: Duration = Duration::from_millis(1500);

/// Loads the chunks around a player who is about to arrive, and keeps them until this is dropped.
pub struct PreparedChunks {
    world: Arc<World>,
    center: Vector2<i32>,
    level: i8,
}

impl PreparedChunks {
    pub(super) const fn world(&self) -> &Arc<World> {
        &self.world
    }

    /// Loads them where the player was last, or at the spawn.
    pub(super) async fn load(
        server: &Server,
        id: Uuid,
        view_distance: NonZero<u8>,
    ) -> Option<Self> {
        let (world, data) = server.load_player_world(&id)?;
        let saved_position = data.as_ref().and_then(|data| {
            let [x, y, z] = data.get_list("Pos")? else {
                return None;
            };
            Some(Vector3::new(
                x.extract_double()?,
                y.extract_double()?,
                z.extract_double()?,
            ))
        });
        let position = match saved_position {
            Some(position) => position,
            None => timeout(LIMIT, world.find_world_spawn()).await.ok()?.0,
        };
        let view_distance = view_distance.min(server.advanced_config.networking.java.view_distance);
        let prepared = Self {
            center: BlockPos::floored_v(position).chunk_position(),
            level: ChunkLoading::get_level_from_view_distance(view_distance.get() + 1),
            world,
        };
        let level = &prepared.world.level;
        {
            let mut loading = level
                .chunk_loading
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            loading.add_ticket(prepared.center, prepared.level);
            loading.send_change();
        };
        let _ = timeout(LIMIT, level.try_get_or_fetch_chunk(prepared.center, |_| ())).await;
        Some(prepared)
    }
}

impl Drop for PreparedChunks {
    fn drop(&mut self) {
        let level = &self.world.level;
        let mut loading = level
            .chunk_loading
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loading.remove_ticket(self.center, self.level);
        loading.send_change();
        level.should_unload.store(true, Ordering::Relaxed);
        level.level_channel.notify();
    }
}
