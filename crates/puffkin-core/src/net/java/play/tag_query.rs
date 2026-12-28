#[allow(clippy::wildcard_imports)]
use super::*;
use puffkin_nbt::{Nbt, compound::NbtCompound};
use puffkin_protocol::java::{
    client::play::CTagQueryResponse,
    server::play::{SBlockEntityTagQuery, SEntityTagQuery},
};

impl JavaClient {
    pub fn handle_block_entity_tag_query(&self, player: &Player, packet: &SBlockEntityTagQuery) {
        if player.permission_lvl.load() < PermissionLvl::Two {
            return;
        }

        let mut compound = NbtCompound::new();
        if let Some(block_entity) = player.world().get_block_entity(&packet.location) {
            block_entity.write_nbt(&mut compound);
        }

        let nbt_bytes = Nbt::new(String::new(), compound).write_unnamed();
        self.try_send_packet(&CTagQueryResponse::new(packet.transaction_id, &nbt_bytes));
    }

    pub fn handle_entity_tag_query(&self, player: &Player, packet: &SEntityTagQuery) {
        if player.permission_lvl.load() < PermissionLvl::Two {
            return;
        }

        let mut compound = NbtCompound::new();
        if let Some(entity) = player.world().get_entity_by_id(packet.entity_id.0) {
            entity.write_nbt_without_id(&mut compound);
        }

        let nbt_bytes = Nbt::new(String::new(), compound).write_unnamed();
        self.try_send_packet(&CTagQueryResponse::new(packet.transaction_id, &nbt_bytes));
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use puffkin_data::{dimension::Dimension, entity::EntityType, packet::CURRENT_MC_VERSION};
    use puffkin_nbt::{
        Nbt,
        deserializer::{NbtReadHelperJava, NbtStreamReader},
    };
    use puffkin_protocol::{
        codec::var_int::VarInt,
        java::{
            client::play::{CKeepAlive, CTagQueryResponse},
            packet_decoder::TCPNetworkDecoder,
            server::play::SEntityTagQuery,
        },
        packet::MultiVersionJavaPacket,
        ser::NetworkReadExt,
    };
    use puffkin_util::{PermissionLvl, math::vector3::Vector3};
    use uuid::Uuid;

    use crate::entity::r#type::from_type;
    use crate::test_support;

    /// Vanilla `ServerGamePacketListenerImpl.handleEntityTagQuery` calls `Entity.saveWithoutId`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_entity_tag_query_is_answered_without_the_id()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = test_support::java_sound_recipient(&server, &world, "Operator")?;
        player.permission_lvl.store(PermissionLvl::Two);
        let pos = Vector3::new(0.5, 64.0, 0.5);
        let display = from_type(&EntityType::BLOCK_DISPLAY, pos, &world, Uuid::new_v4());
        assert!(world.add_entity_silent(display.clone()));

        let java = player.client.java().ok_or("missing Java client")?;
        let query = SEntityTagQuery {
            transaction_id: VarInt(7),
            entity_id: display.get_entity().entity_id.into(),
        };
        java.handle_entity_tag_query(&player, &query);
        let marker = 1357;
        assert!(java.try_send_packet(&CKeepAlive::new(marker)));
        let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
        let packets = test_support::read_java_packets_through_marker(
            &mut decoder,
            CURRENT_MC_VERSION,
            marker,
        )
        .await?;
        let answer = packets
            .iter()
            .find(|packet| packet.id == CTagQueryResponse::to_id(CURRENT_MC_VERSION))
            .ok_or("no answer")?;

        let mut payload = answer.payload.as_ref();
        assert_eq!(payload.get_var_int()?, query.transaction_id);
        let nbt = Nbt::read_unnamed(&mut NbtReadHelperJava::new(NbtStreamReader(Cursor::new(
            payload,
        ))))?
        .root_tag;
        assert_eq!(nbt.get_uuid("UUID"), Some(display.get_entity().entity_uuid));
        assert_eq!(nbt.get_string("id"), None);
        server.shutdown().await;
        Ok(())
    }
}
