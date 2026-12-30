#[allow(clippy::wildcard_imports)]
use super::*;
use crate::net::java::MIN_FLOATING_DELTA_Y;
use puffkin_protocol::java::client::play::CMoveVehicle;

/// Vanilla `handleMoveVehicle` rejects a move beyond this much squared distance over the expected one.
const MOVED_TOO_QUICKLY_VEHICLE_THRESHOLD_SQ: f64 = 100.0;

impl JavaClient {
    #[expect(clippy::too_many_lines)]
    pub fn handle_move_vehicle(
        &self,
        player: &Arc<Player>,
        packet: &SMoveVehicle,
        server: &Server,
    ) {
        // A movement packet was received this tick — tracked for SClientTickEnd zeroing.
        self.received_movement_this_tick
            .store(true, Ordering::Relaxed);

        if !(packet.x.is_finite()
            && packet.y.is_finite()
            && packet.z.is_finite()
            && packet.yaw.is_finite()
            && packet.pitch.is_finite())
        {
            self.try_kick(&TextComponent::translate_cross(
                translation::java::MULTIPLAYER_DISCONNECT_INVALID_VEHICLE_MOVEMENT,
                translation::java::MULTIPLAYER_DISCONNECT_INVALID_VEHICLE_MOVEMENT,
                [],
            ));
            return;
        }

        if player
            .awaiting_teleport
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
        {
            return;
        }

        let entity = player.get_entity();
        let Some(vehicle) = entity.get_root_vehicle() else {
            player.entered_lava_pos.store(None);
            return;
        };

        if vehicle
            .get_controlling_passenger()
            .map(|p| p.get_entity().entity_id)
            != Some(entity.entity_id)
            || self.last_vehicle_id.load() != Some(vehicle.get_entity().entity_id)
        {
            return;
        }

        let last_pos = entity.pos.load();
        let pos = Vector3::new(
            Player::clamp_horizontal(packet.x),
            Player::clamp_vertical(packet.y),
            Player::clamp_horizontal(packet.z),
        );
        let vehicle_entity = vehicle.get_entity();
        let old_pos = vehicle_entity.pos.load();
        let moved_dist = self
            .vehicle_first_good_pos
            .load()
            .squared_distance_to_vec(&pos);
        let expected_dist = vehicle_entity.velocity.load().length_squared();
        if moved_dist - expected_dist > MOVED_TOO_QUICKLY_VEHICLE_THRESHOLD_SQ {
            warn!(
                "{} (vehicle of {}) moved too quickly!",
                vehicle_entity.entity_type.resource_name, player.gameprofile.name
            );
            self.send_vehicle_position(vehicle_entity);
            return;
        }
        vehicle_entity.record_movement(pos - old_pos, pos - old_pos);
        vehicle_entity.set_pos(pos);
        // Vanilla `handlePlayerKnownMovement`: the driver moves as its vehicle did.
        entity.movement.store(pos - old_pos);
        vehicle_entity.set_rotation(packet.yaw, packet.pitch);
        vehicle_entity
            .on_ground
            .store(packet.on_ground, Ordering::Relaxed);
        vehicle_entity.emit_client_movement(vehicle.as_ref(), pos - old_pos);
        let on_pos = vehicle_entity.get_on_pos_legacy();
        vehicle_entity.update_fall_distance_and_check_fall_damage(
            vehicle.as_ref(),
            pos.y - old_pos.y,
            packet.on_ground,
            vehicle_entity.world.load().get_block_state(&on_pos),
            &on_pos,
        );

        let world = player.world();
        self.update_vehicle_floating(server, &world, vehicle.as_ref(), pos.y - old_pos.y);

        let vehicle_pos = pos.to_block_pos();
        let check_below = BlockPos::new(vehicle_pos.0.x, vehicle_pos.0.y - 1, vehicle_pos.0.z);
        let in_lava = world.get_block(&vehicle_pos) == &puffkin_data::Block::LAVA
            || world.get_block(&check_below) == &puffkin_data::Block::LAVA;

        if in_lava {
            let start_pos = player.entered_lava_pos.load().unwrap_or(pos);
            if player.entered_lava_pos.load().is_none() {
                player.entered_lava_pos.store(Some(pos));
            }
            let dx = pos.x - start_pos.x;
            let dz = pos.z - start_pos.z;
            let distance_horizontal = dx.hypot(dz);
            player.trigger_advancement(
                crate::entity::player::advancement::trigger::AdvancementTrigger::RideEntityInLava {
                    distance_horizontal,
                    dimension: world.dimension.minecraft_name.to_string(),
                    vehicle_type: Some(format!(
                        "minecraft:{}",
                        vehicle_entity.entity_type.resource_name
                    )),
                },
            );
        } else {
            player.entered_lava_pos.store(None);
        }

        crate::entity::position_riders(vehicle.as_ref());
        let new_pos = entity.pos.load();
        let distance = last_pos.squared_distance_to_vec(&new_pos).sqrt();
        let cm = (distance * 100.0).round() as i32;
        if cm > 0 {
            let stat = player.get_movement_statistic();
            player.increment_stat(
                puffkin_data::statistic::StatisticCategory::Custom,
                stat as i32,
                cm,
            );
        }
        chunker::update_position(player);
    }

    /// Vanilla `ClientboundMoveVehiclePacket.fromEntity`.
    fn send_vehicle_position(&self, vehicle: &crate::entity::Entity) {
        let pos = vehicle.pos.load();
        let packet = CMoveVehicle::new(
            pos.x,
            pos.y,
            pos.z,
            vehicle.yaw.load(),
            vehicle.pitch.load(),
        );
        if let Ok(data) = self.serialize_packet(&packet) {
            self.try_enqueue_packet_data(data);
        }
    }

    fn update_vehicle_floating(
        &self,
        server: &Server,
        world: &World,
        vehicle: &dyn crate::entity::EntityBase,
        delta_y: f64,
    ) {
        let allow_flight = server
            .management_hub
            .settings
            .allow_flight
            .load(Ordering::Relaxed);
        let vehicle_entity = vehicle.get_entity();
        let floating = delta_y >= MIN_FLOATING_DELTA_Y
            && !allow_flight
            && !vehicle.is_flying_vehicle()
            && !vehicle_entity.has_no_gravity()
            && world.no_blocks_around(vehicle, vehicle_entity.bounding_box.load());
        self.client_vehicle_is_floating
            .store(floating, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use puffkin_data::{dimension::Dimension, entity::EntityType};
    use puffkin_protocol::java::server::play::SMoveVehicle;
    use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
    use puffkin_world::chunk::ChunkData;
    use uuid::Uuid;

    use crate::entity::{EntityBase, r#type::from_type};
    use crate::test_support;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_drivers_of_hovering_boats_are_kicked_for_flying()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        world
            .level
            .loaded_chunks
            .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Driver")?;
        player.set_client_loaded(true);
        let java = player.client.java().ok_or("missing Java client")?;
        let mut position = Vector3::new(8.5, 300.0, 8.5);
        player.get_entity().set_pos(position);
        let boat = from_type(&EntityType::OAK_BOAT, position, &world, Uuid::new_v4());
        assert!(world.add_entity_silent(boat.clone()));
        let driver: Arc<dyn EntityBase> = player.clone();
        assert!(boat.get_entity().add_passenger(boat.clone(), driver));
        // Stands in for the client's answer to the teleport into the seat.
        *player.awaiting_teleport.lock().unwrap() = None;
        player.do_tick(&server);
        let tick = |position: Vector3<f64>| {
            let packet = SMoveVehicle {
                x: position.x,
                y: position.y,
                z: position.z,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: false,
            };
            java.handle_move_vehicle(&player, &packet, &server);
            player.do_tick(&server);
        };

        let mut velocity = 0.0;
        for _ in 0..200 {
            velocity -= 0.04;
            position.y += f64::max(velocity, -3.0);
            tick(position);
        }
        assert_eq!(boat.get_entity().pos.load(), position);
        assert!(!java.is_closed(), "kicked while falling");

        // A boat has half the gravity of a player, so vanilla allows it twice the ticks.
        for _ in 0..160 {
            tick(position);
        }
        assert!(!java.is_closed(), "kicked too early");
        tick(position);
        assert!(java.is_closed(), "not kicked while hovering");
        server.shutdown().await;
        Ok(())
    }
}
