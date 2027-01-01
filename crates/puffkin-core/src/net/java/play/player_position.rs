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
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_data::packet::clientbound::play::{LEVEL_CHUNK_WITH_LIGHT, PLAYER_POSITION};
    use puffkin_protocol::java::client::play::CKeepAlive;
    use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
    use puffkin_protocol::java::server::play::{SConfirmTeleport, SPlayerPosition};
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

    /// Clients sink slowly where they have no chunk yet, through any ground.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nobody_sinks_into_ground_that_has_not_arrived()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let chunk = Vector2::new(0, 0);
        world
            .level
            .loaded_chunks
            .insert(chunk, ChunkData::empty_sync(0, 0));
        let (player, peer) = test_support::java_sound_recipient(&server, &world, "Lander")?;
        player.set_client_loaded(true);
        let java = player.client.java().ok_or("missing Java client")?;
        let confirm = || {
            let pending = *player.awaiting_teleport.lock().unwrap();
            if let Some((teleport_id, position)) = pending {
                let (yaw, pitch) = (0.0, 0.0);
                let confirm = SConfirmTeleport {
                    teleport_id,
                    position,
                    yaw,
                    pitch,
                };
                java.handle_confirm_teleport(&player, &confirm);
            }
            pending.map(|(_, position)| position)
        };
        let step = |position| {
            let packet = SPlayerPosition {
                position,
                collision: 0,
            };
            java.handle_position(&player, &server, &packet);
            player.get_entity().pos.load()
        };
        let landed = Vector3::new(8.5, 100.0, 8.5);
        let below = |blocks: f64| landed.add_raw(0.0, -blocks, 0.0);

        player.teleport(landed, None, None, world.clone());
        assert_eq!(confirm(), Some(landed));
        for tick in 1..=20 {
            assert_eq!(step(below(f64::from(tick) * 0.098)), landed);
        }
        assert_eq!(confirm(), None, "moved back before the chunk is there");

        player.chunk_sender.lock().unwrap().enqueue_chunk(chunk);
        player.do_tick(&server);
        assert_eq!(step(below(2.0)), landed);
        assert_eq!(confirm(), Some(landed), "stays below the ground");
        assert!(java.try_send_packet(&CKeepAlive::new(1)));
        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let packets =
            test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1)
                .await?;
        let order: Vec<_> = packets
            .iter()
            .map(|packet| packet.id)
            .filter(|id| [LEVEL_CHUNK_WITH_LIGHT.0, PLAYER_POSITION.0].contains(id))
            .collect();
        assert_eq!(
            order,
            [
                PLAYER_POSITION.0,
                LEVEL_CHUNK_WITH_LIGHT.0,
                PLAYER_POSITION.0
            ]
        );
        assert_eq!(step(below(0.5)), below(0.5), "stuck after the chunk came");

        // Where no chunk ever comes, moves count again after a while.
        let nowhere = Vector3::new(1000.5, 100.0, 1000.5);
        player.teleport(nowhere, None, None, world.clone());
        confirm();
        let sunk = nowhere.add_raw(0.0, -1.0, 0.0);
        assert_eq!(step(sunk), nowhere);
        player
            .tick_counter
            .fetch_add(1000, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(step(sunk), nowhere);
        assert_eq!(confirm(), Some(nowhere));
        assert_eq!(step(sunk), sunk);
        server.shutdown().await;
        Ok(())
    }
}
