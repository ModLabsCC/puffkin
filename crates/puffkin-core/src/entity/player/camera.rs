//! Whose eyes a player looks through.
//!
//! Java has a packet for it, and the client does the rest. Bedrock has cameras that the server
//! moves, so the server follows the entity there. `docs/bedrock-camera.md` has the details.

use puffkin_protocol::{
    bedrock::client::{
        CCameraInstruction, CCameraPresets, CameraEase, CameraEaseKind, CameraPreset, CameraSet,
    },
    java::client::play::CSetCamera,
};
use puffkin_util::math::{vector2::Vector2, vector3::Vector3};

use super::Player;
use crate::{
    entity::{
        EntityBase,
        decoration::display::{DisplayEntity, Place},
    },
    net::{ClientPlatform, bedrock::BedrockClient},
};

/// How long the camera takes to the place of the next tick. With twice the time of a tick, a
/// packet that is a little late does not stop it.
const EASE_SECONDS: f32 = 0.1;
/// An entity that is further away after one tick was teleported.
const JUMP: f64 = 8.0;
/// The client loads and keeps what is around its player, who has to come along for that.
const FOLLOW: f64 = 8.0;

/// What a Bedrock client was told about its camera.
#[derive(Clone, Copy, Debug)]
pub struct BedrockCamera {
    shown: Place,
    /// Where the player was brought.
    player: Vector3<f64>,
}

/// The only camera that Puffkin uses. It is wherever the server says.
#[must_use]
pub fn presets() -> CCameraPresets {
    CCameraPresets {
        presets: vec![CameraPreset {
            name: "minecraft:free".to_owned(),
            ..CameraPreset::default()
        }],
    }
}

impl Player {
    /// Tells the client whose eyes to look through. Bedrock hears about others once a tick.
    pub(crate) fn send_camera(&self, target_id: i32) {
        self.try_send_client_packet(&CSetCamera::new(target_id.into()));
        if target_id == self.entity_id()
            && let ClientPlatform::Bedrock(client) = self.client.as_ref()
            && client.camera.take().is_some()
        {
            client.try_enqueue_client_packet(&CCameraInstruction {
                clear: Some(true),
                ..CCameraInstruction::default()
            });
            // The client is still where it was last brought.
            self.start_teleport(self.position());
            self.send_bedrock_teleport(client);
        }
    }

    /// Whether the client does not decide where the player is, because the camera does.
    pub(crate) fn follows_bedrock_camera(&self) -> bool {
        matches!(self.client.as_ref(), ClientPlatform::Bedrock(client) if client.camera.load().is_some())
    }

    /// Moves the camera of a Bedrock client to the eyes of `target`.
    pub(super) fn move_bedrock_camera(&self, client: &BedrockClient, target: &dyn EntityBase) {
        let entity = target.get_entity();
        let display = target.get_display();
        let mut place = display.map_or_else(
            || Place {
                position: entity.pos.load(),
                yaw: entity.yaw.load(),
                pitch: entity.pitch.load(),
            },
            DisplayEntity::bedrock_place,
        );
        place.position.y += entity.get_eye_height();

        let last = client.camera.load();
        if last.is_some_and(|last| last.shown == place) {
            return;
        }
        // A display without a teleport duration jumps on Java too, however short the way is.
        let jumps = display.is_some_and(|display| display.get_teleport_duration() <= 0);
        let ease = last
            .filter(|last| {
                !jumps && last.shown.position.squared_distance_to_vec(&place.position) < JUMP * JUMP
            })
            .map(|_| CameraEase {
                kind: CameraEaseKind::Linear,
                time: EASE_SECONDS,
            });
        client.try_enqueue_client_packet(&CCameraInstruction {
            set: Some(CameraSet {
                preset: 0,
                ease,
                position: Some(place.position.to_f32_lossy()),
                rotation: Some(Vector2::new(place.pitch, place.yaw)),
                ..CameraSet::default()
            }),
            ..CCameraInstruction::default()
        });

        let here = self.position();
        let mut player = last.map(|last| last.player);
        if player.is_none_or(|player| player.squared_distance_to_vec(&here) >= FOLLOW * FOLLOW) {
            self.send_bedrock_teleport(client);
            player = Some(here);
        }
        client.camera.store(Some(BedrockCamera {
            shown: place,
            player: player.unwrap_or(here),
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use puffkin_data::{dimension::Dimension, entity::EntityType};
    use puffkin_util::GameMode;

    use super::*;
    use crate::{
        entity::{Entity, decoration::display::ItemDisplayEntity},
        net::{GameProfile, PlayerConfig},
        test_support::{bedrock_client, bedrock_packets, server},
    };

    const INSTRUCTION: [u8; 2] = [0xAC, 0x02];
    const MOVE_PLAYER: u8 = 19;

    #[tokio::test]
    async fn bedrock_players_look_through_the_eyes_of_others()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let client = bedrock_client(&server).await?;
        let player = Player::new(
            Arc::new(ClientPlatform::Bedrock(client.clone())),
            GameProfile {
                id: uuid::Uuid::new_v4(),
                name: "Viewer".into(),
                properties: arc_swap::ArcSwap::default(),
                profile_actions: None,
            },
            PlayerConfig::default(),
            &world,
            GameMode::Spectator,
        );
        let display = ItemDisplayEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::ITEM_DISPLAY,
        ));
        let entity = display.get_entity();
        // What an instruction is told: whether it has an ease, and whether the player came along.
        let shown = async || {
            player.get_entity().set_pos(entity.pos.load());
            player.move_bedrock_camera(&client, display.as_ref());
            let packets = bedrock_packets(&client).await;
            let eases = packets
                .iter()
                .find(|packet| packet.starts_with(&INSTRUCTION));
            let moves = packets.iter().any(|packet| packet[0] == MOVE_PLAYER);
            (eases.map(|packet| packet[7] == 1), moves)
        };

        assert!(!player.follows_bedrock_camera());
        display
            .get_display()
            .ok_or("no display")?
            .set_teleport_duration(2);
        assert_eq!(
            shown().await,
            (Some(false), true),
            "it starts there at once"
        );
        assert!(player.follows_bedrock_camera());
        assert_eq!(shown().await, (None, false), "nothing has moved");
        entity.set_pos(Vector3::new(1.0, 64.0, 0.0));
        assert_eq!(shown().await, (Some(true), false), "it goes on smoothly");
        entity.set_pos(Vector3::new(8.5, 64.0, 0.0));
        assert_eq!(
            shown().await,
            (Some(true), true),
            "the player is far away by now"
        );
        entity.set_pos(Vector3::new(500.0, 64.0, 0.0));
        assert_eq!(shown().await, (Some(false), true), "it jumps");
        display
            .get_display()
            .ok_or("no display")?
            .set_teleport_duration(0);
        entity.set_pos(Vector3::new(501.0, 64.0, 0.0));
        assert_eq!(
            shown().await,
            (Some(false), false),
            "it has to be there at once"
        );

        player.reset_camera();
        let packets = bedrock_packets(&client).await;
        assert_eq!(
            packets
                .iter()
                .filter(|packet| packet[..] == [0xAC, 0x02, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0])
                .count(),
            1
        );
        assert!(packets.iter().any(|packet| packet[0] == MOVE_PLAYER));
        assert!(player.is_awaiting_teleport() && !player.follows_bedrock_camera());
        player.reset_camera();
        assert!(bedrock_packets(&client).await.is_empty());
        server.shutdown().await;
        Ok(())
    }
}
