#[allow(clippy::wildcard_imports)]
use super::*;
use crate::entity::player::ClientMove;

impl JavaClient {
    pub fn handle_position(
        &self,
        player: &Arc<Player>,
        server: &Arc<Server>,
        packet: &SPlayerPosition,
    ) {
        if !player.has_client_loaded() {
            return;
        }
        // A movement packet was received this tick — tracked for SClientTickEnd zeroing.
        self.received_movement_this_tick
            .store(true, Ordering::Relaxed);
        player.apply_client_move(
            server,
            ClientMove {
                position: Some(packet.position),
                yaw: None,
                pitch: None,
                head_yaw: None,
                on_ground: packet.collision & FLAG_ON_GROUND != 0,
                horizontal_collision: packet.collision & FLAG_HORIZONTAL_COLLISION != 0,
            },
        );
    }

    pub fn handle_position_rotation(
        &self,
        player: &Arc<Player>,
        server: &Arc<Server>,
        packet: &SPlayerPositionRotation,
    ) {
        self.confirm_teleport_by_move(player, packet);
        if !player.has_client_loaded() {
            return;
        }
        self.received_movement_this_tick
            .store(true, Ordering::Relaxed);
        player.apply_client_move(
            server,
            ClientMove {
                position: Some(packet.position),
                yaw: Some(packet.yaw),
                pitch: Some(packet.pitch),
                head_yaw: Some(packet.yaw),
                on_ground: packet.collision & FLAG_ON_GROUND != 0,
                horizontal_collision: packet.collision & FLAG_HORIZONTAL_COLLISION != 0,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::dimension::Dimension;
    use puffkin_protocol::java::server::play::SPlayerPosition;
    use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
    use puffkin_world::chunk::ChunkData;

    use crate::entity::EntityBase;
    use crate::test_support;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_hovering_players_are_kicked_for_flying() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Faller")?;
        player.set_client_loaded(true);
        let java = player.client.java().ok_or("missing Java client")?;
        let mut position = Vector3::new(8.5, 100.0, 8.5);
        player.get_entity().set_pos(position);
        let tick = |position| {
            let packet = SPlayerPosition {
                position,
                collision: 0,
            };
            java.handle_position(&player, &server, &packet);
            player.do_tick(&server);
        };

        let mut velocity = 0.0;
        for _ in 0..200 {
            velocity = (velocity - 0.08) * 0.98;
            position.y += velocity;
            tick(position);
        }
        assert!(position.y < f64::from(world.dimension.min_y));
        assert_eq!(player.get_entity().pos.load(), position);
        assert!(!java.is_closed(), "kicked while falling");

        for _ in 0..80 {
            tick(position);
        }
        assert!(!java.is_closed(), "kicked too early");
        tick(position);
        assert!(java.is_closed(), "not kicked while hovering");
        server.shutdown().await;
        Ok(())
    }
}
