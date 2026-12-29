//! How Bedrock players see mannequins. Their game has none, so it gets a player instead.

use std::sync::{Arc, PoisonError, atomic::Ordering::Relaxed};

use bytes::Bytes;
use puffkin_protocol::{
    Property,
    bedrock::client::{
        CPlayerList, Skin,
        set_actor_data::{MetadataValue, SyncedActorDataList, entity_data_key},
    },
};
use puffkin_util::{GameMode, translation::Locale};

use super::MannequinEntity;
use crate::{
    entity::player::{
        bedrock_skin::{default_skin, fetch_skin},
        bedrock_spawn::{add_player, list_entry},
        entity_texts::EntityTexts,
    },
    net::bedrock::BedrockClient,
};

/// The skin that Bedrock players see, which has to be downloaded first.
#[derive(Default)]
pub(super) struct BedrockSkin {
    /// The `textures` or the player that `skin` is made of.
    source: Option<SkinSource>,
    /// `None` until it is there.
    skin: Option<Skin>,
}

#[derive(Clone, Debug, PartialEq)]
enum SkinSource {
    /// The value of a `textures` property.
    Textures(Box<str>),
    Player(String),
}

impl MannequinEntity {
    /// A client can only show one text above a player, so the second line is a part of it.
    pub(super) fn bedrock_text(&self, own: &EntityTexts) -> Option<String> {
        let line =
            |text: &puffkin_util::text::TextComponent| text.0.to_bedrock_legacy(Locale::EnUs);
        let name = (own.name.as_ref().map(line))
            .or_else(|| self.living_entity.entity.bedrock_custom_name())?;
        let below = own.description.clone().or_else(|| self.get_description());
        Some(match below {
            Some(below) => format!("{name}\n§r{}", line(&below)),
            None => name,
        })
    }

    pub(super) fn sync_bedrock_text(&self) {
        let mut data = SyncedActorDataList::new();
        // The tracker puts in what each player sees.
        data.set(entity_data_key::NAME, MetadataValue::String(String::new()));
        self.living_entity.entity.send_bedrock_actor_data(&data);
    }

    pub(super) fn send_bedrock_player(&self, client: &BedrockClient, send: &mut dyn FnMut(Bytes)) {
        let entity = &self.living_entity.entity;
        let name = self.bedrock_text(&EntityTexts::default());
        let mut player = add_player(
            entity,
            name.clone().unwrap_or_default(),
            (client.known_items()).stack(&self.living_entity.held_item_from_equipment()),
            GameMode::Survival,
            entity.custom_name_visible.load(Relaxed),
        );
        let name = name.unwrap_or_default();
        (player.entity_data).set(entity_data_key::NAME, MetadataValue::String(name.clone()));
        let mut list = CPlayerList {
            action: CPlayerList::ACTION_ADD,
            entries: vec![list_entry(entity, name, self.bedrock_skin(), false)],
        };
        let mut packets = vec![
            client.serialize_packet(&list),
            client.serialize_packet(&player),
        ];
        // Only the skin comes from the list. It is not a player who is online.
        list.action = CPlayerList::ACTION_REMOVE;
        packets.push(client.serialize_packet(&list));
        packets.into_iter().flatten().for_each(send);
    }

    /// Shows Bedrock players the mannequin anew, because only that changes its skin.
    pub(super) fn show_bedrock_skin(&self) {
        let entity = &self.living_entity.entity;
        let world = entity.world.load();
        if let Some(tracked) = world.entity_tracker.get_tracked_entity(entity.entity_id) {
            tracked.pair_bedrock_viewers_again();
        }
    }

    fn skin_source(&self) -> Option<SkinSource> {
        let profile = self.get_profile();
        let textures =
            (profile.properties.into_iter()).find(|property| property.name == "textures");
        textures
            .map(|textures| SkinSource::Textures(textures.value.into()))
            .or_else(|| profile.name.map(SkinSource::Player))
    }

    /// The skin, or the default one while it is downloaded.
    fn bedrock_skin(&self) -> Skin {
        let source = self.skin_source();
        let mut shown = (self.bedrock_skin.lock()).unwrap_or_else(PoisonError::into_inner);
        if shown.source != source {
            shown.source.clone_from(&source);
            shown.skin = None;
            if let Some(source) = source {
                self.load_bedrock_skin(source);
            }
        }
        (shown.skin.clone()).unwrap_or_else(|| default_skin(self.living_entity.entity.entity_uuid))
    }

    fn load_bedrock_skin(&self, source: SkinSource) {
        let Some(mannequin) = self.this.upgrade() else {
            return;
        };
        let Some(server) = self.living_entity.entity.world.load().server.upgrade() else {
            return;
        };
        let loading = server.clone();
        server.spawn_task(async move {
            let textures = match &source {
                SkinSource::Textures(value) => Some(Property {
                    name: "textures".into(),
                    value: value.clone(),
                    signature: None,
                }),
                SkinSource::Player(name) => loading.fetch_textures_of(name).await,
            };
            let Some(textures) = textures else {
                return;
            };
            let config = &(loading.advanced_config.networking.java.authentication).textures;
            let skin = match fetch_skin(&textures, config).await {
                Ok(Some(skin)) => skin,
                Ok(None) => return,
                Err(error) => {
                    tracing::warn!("Bedrock players can't see the skin of a mannequin: {error}");
                    return;
                }
            };
            mannequin.set_bedrock_skin(&source, skin);
        });
    }

    fn set_bedrock_skin(self: &Arc<Self>, source: &SkinSource, skin: Skin) {
        {
            let mut shown = (self.bedrock_skin.lock()).unwrap_or_else(PoisonError::into_inner);
            if shown.source.as_ref() != Some(source) {
                return;
            }
            shown.skin = Some(skin);
        };
        self.show_bedrock_skin();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        content::Content,
        entity::{
            Entity, EntityBase,
            player::{
                bedrock_skin::tests::{join, serve_textures, textures_property},
                entity_texts::EntityText,
            },
        },
        test_support::{HANG_TIMEOUT, bedrock_packets, server_with},
    };
    use puffkin_data::{
        data_component_impl::{ProfileImpl, ProfileProperty},
        dimension::Dimension,
        entity::EntityType,
    };
    use puffkin_protocol::{
        bedrock::client::{
            CAddPlayer, move_player::CMovePlayer, remove_actor::CRemoveActor,
            set_actor_data::CSetActorData,
        },
        codec::var_uint::VarUInt,
        packet::Packet,
        serial::PacketRead,
    };
    use puffkin_util::{math::vector3::Vector3, text::TextComponent};

    /// The IDs and contents of the packets that show the mannequin.
    async fn sent(client: &BedrockClient) -> std::io::Result<Vec<(i32, Bytes)>> {
        let mut packets = Vec::new();
        for packet in bedrock_packets(client).await {
            let id = VarUInt::read(&mut packet.as_ref())?.0 as i32;
            let shows = [
                CPlayerList::PACKET_ID,
                CAddPlayer::PACKET_ID,
                CRemoveActor::PACKET_ID,
                CSetActorData::PACKET_ID,
                CMovePlayer::PACKET_ID,
            ];
            if shows.contains(&id) {
                packets.push((id, packet));
            }
        }
        Ok(packets)
    }

    fn ids(packets: &[(i32, Bytes)]) -> Vec<i32> {
        packets.iter().map(|(id, _)| *id).collect()
    }

    fn contains((_, data): &(i32, Bytes), text: &str) -> bool {
        (data.windows(text.len())).any(|window| window == text.as_bytes())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bedrock_players_see_a_player_with_the_skin() -> Result<(), Box<dyn std::error::Error>>
    {
        const SPAWN: [i32; 3] = [
            CPlayerList::PACKET_ID,
            CAddPlayer::PACKET_ID,
            CPlayerList::PACKET_ID,
        ];
        let folder = tempfile::tempdir()?;
        let server = server_with(&folder, Content::EMPTY, |config| {
            config.networking.bedrock.enabled = true;
            let textures = &mut config.networking.java.authentication.textures;
            textures.allowed_url_domains = vec!["localhost".into()];
        })
        .await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (client, viewer) = join(&server, &world, "Viewer", None).await?;
        let position = Vector3::new(0.0, 64.0, 0.0);
        let mannequin =
            MannequinEntity::new(Entity::new(world.clone(), position, &EntityType::MANNEQUIN));
        let base = mannequin.get_entity();
        base.set_rotation(0.0, 0.0);
        base.head_yaw.store(0.0);
        base.set_custom_name(TextComponent::text("Guide"));
        mannequin.set_description_state(TextComponent::text("Click me"), false);
        let entity: Arc<dyn EntityBase> = mannequin.clone();
        world.show_entity(&entity);
        let tracked =
            (world.entity_tracker.get_tracked_entity(base.entity_id)).ok_or("Not tracked")?;
        let _ = sent(&client).await?;
        tracked.add_pairing(&viewer);
        let packets = sent(&client).await?;
        assert_eq!(ids(&packets), SPAWN);
        assert!(contains(&packets[1], "Guide\n§rClick me"));

        // A skin has to be downloaded first
        let skin = format!("{}/skin", serve_textures().await?);
        let json = format!(r#"{{"textures":{{"SKIN":{{"url":"{skin}"}}}}}}"#);
        mannequin.set_profile(ProfileImpl {
            properties: vec![ProfileProperty {
                name: "textures".into(),
                value: textures_property(&json).value.into(),
                signature: None,
            }],
            ..Default::default()
        });
        let deadline = tokio::time::Instant::now() + HANG_TIMEOUT;
        let mut packets = sent(&client).await?;
        while !packets.iter().any(|packet| contains(packet, &skin)) {
            assert!(tokio::time::Instant::now() < deadline);
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            packets = sent(&client).await?;
        }
        let shown_again = [&[CRemoveActor::PACKET_ID], SPAWN.as_slice()].concat();
        assert!(ids(&packets).ends_with(&shown_again), "{:?}", ids(&packets));

        // One text for both lines
        viewer.set_entity_text(
            entity.as_ref(),
            EntityText::Description,
            Some(TextComponent::text("Click me")),
        );
        let packets = sent(&client).await?;
        assert_eq!(ids(&packets), [CSetActorData::PACKET_ID]);
        assert!(contains(&packets[0], "Guide\n§rClick me"));

        base.set_rotation(90.0, 0.0);
        tracked.send_changes(&world);
        assert_eq!(ids(&sent(&client).await?), [CMovePlayer::PACKET_ID]);
        client.close().await;
        server.shutdown().await;
        Ok(())
    }
}
