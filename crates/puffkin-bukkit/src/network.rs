//! Plugin messages and raw packets.

use bytes::Bytes;
use pumpkin_core::net::ClientPlatform;
use pumpkin_protocol::java::client::play::CCustomPayload;
use soulshale_abi::{Uuid, network::packet_send, status};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{packets, server::GameServer};

/// The longest message a client takes.
const MAX_MESSAGE: usize = 1024 * 1024;

impl api::NetworkGlobal for GameServer {
    fn send_plugin_message(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        channel: &str,
        data: &[u8],
    ) -> Result<()> {
        if data.len() > MAX_MESSAGE {
            return Err(Error::invalid("the message is too long"));
        }
        self.player(player)?
            .try_send_client_packet(&CCustomPayload::new(channel, data));
        Ok(())
    }

    fn send(&self, _: &Caller<'_>, player: Uuid, body: &[u8], flags: u32) -> Result<()> {
        let player = self.player(player)?;
        let ClientPlatform::Java(client) = &*player.client else {
            return Err(Error::unsupported());
        };
        let body = Bytes::copy_from_slice(body);
        if flags & packet_send::SKIP_LISTENERS == 0 {
            client.try_enqueue_packet(body);
        } else {
            client.try_enqueue_packet_data_unobserved(body);
        }
        Ok(())
    }

    fn receive(&self, _: &Caller<'_>, player: Uuid, body: &[u8], flags: u32) -> Result<()> {
        let player = self.player(player)?;
        if !matches!(&*player.client, ClientPlatform::Java(_)) {
            return Err(Error::unsupported());
        }
        let (id, payload) = packets::split(&Bytes::copy_from_slice(body))
            .ok_or_else(|| Error::invalid("the packet has no id"))?;
        let silent = flags & packet_send::SKIP_LISTENERS != 0;
        if self.packets.feed(&player, id, payload, silent) {
            Ok(())
        } else {
            Err(Error::new(status::LIMIT, "too many packets wait"))
        }
    }
}
