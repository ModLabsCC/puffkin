//! Lets Velocity or `BungeeCord` send a player to another of their servers. The client keeps its
//! connection to the proxy.
//!
//! They only know their servers by name, so this first looks for the one with the address of the
//! transfer. Both understand the messages of the
//! [`BungeeCord` channel](https://docs.papermc.io/paper/dev/plugin-messaging/#plugin-message-types).

use std::{collections::HashSet, net::IpAddr, sync::Arc, time::Duration};

use puffkin_protocol::java::client::play::CCustomPayload;
use puffkin_util::version::JavaMinecraftVersion;
use tokio::time::{sleep, timeout};

use crate::{
    entity::player::{Player, TransferArrival, TransferError, TransferWay},
    net::java::{
        JavaClient,
        seamless_transfer::{NotSent, hold, unless_gone},
    },
    plugin::events::player::PlayerTransferArriveEvent,
    server::Server,
};

pub const CHANNEL: &str = "bungeecord:main";
/// How long the proxy may take to name its servers.
const ANSWER_LIMIT: Duration = Duration::from_secs(3);
/// The answers count towards the packet limit of the player.
const ASKED_AT_ONCE: usize = 20;
const ASK_PAUSE: Duration = Duration::from_millis(100);
/// How long the proxy may take to let the player go. Both proxies give up on a server that cannot be
/// reached after 5 seconds, and tell the player.
const SWITCH_LIMIT: Duration = Duration::from_secs(6);

/// Whether a proxy that can switch servers is in front of this one.
pub const fn is_in_front(server: &Server) -> bool {
    let proxy = &server.advanced_config.networking.proxy;
    proxy.enabled && !proxy.vine.enabled && (proxy.velocity.enabled || proxy.bungeecord.enabled)
}

/// Asks the proxy to send a player to its server at this address, once plugins let go. It cannot
/// take `data` along, so plugins only see it again if the player stays.
pub async fn switch(
    server: &Arc<Server>,
    player: &Arc<Player>,
    client: &JavaClient,
    host: &str,
    port: u16,
    data: Vec<u8>,
) -> Result<TransferWay, NotSent> {
    let way = if client.version.load() >= JavaMinecraftVersion::V_1_20_2 {
        TransferWay::Configuration
    } else {
        TransferWay::NewWorld
    };
    let prepare = async {
        let found = timeout(ANSWER_LIMIT, find(client, host, port)).await;
        let unknown = || NotSent::Impossible("The proxy does not know that server".to_owned());
        let name = found.ok().flatten().ok_or_else(unknown)?;
        let data = hold(server, player, host, port, way, data).await?;
        Ok((name, data))
    };
    let (name, data) = unless_gone(server, client, prepare).await?;
    tell(client, &["Connect", &name]);
    tokio::select! {
        () = client.await_close_interrupt() => return Ok(way),
        () = sleep(SWITCH_LIMIT) => (),
    }
    // Plugins let the player go, so they have to know
    let arrival = TransferArrival {
        way: TransferWay::SameWorld,
        data,
        came_back: true,
    };
    let player = player.clone();
    let event = PlayerTransferArriveEvent { player, arrival };
    server.plugin_manager.fire(server, event).await;
    Err(NotSent::Stays(TransferError::Failed))
}

/// The name under which the proxy knows the server at this address.
async fn find(client: &JavaClient, host: &str, port: u16) -> Option<String> {
    let mut answers = client.listen_to_proxy();
    tell(client, &["GetServers"]);
    let names = loop {
        if let Some(Answer::Servers(names)) = Answer::read(&answers.recv().await?) {
            break names;
        }
    };
    let wanted = addresses(host, port).await;
    for (index, names) in names.chunks(ASKED_AT_ONCE).enumerate() {
        if index > 0 {
            sleep(ASK_PAUSE).await;
        }
        for name in names {
            tell(client, &["ServerIP", name]);
        }
        let mut awaited = names.len();
        while awaited > 0 {
            let Some(Answer::Address(name, known_host, known_port)) =
                Answer::read(&answers.recv().await?)
            else {
                continue;
            };
            awaited -= 1;
            if known_port == port
                && (known_host.eq_ignore_ascii_case(host)
                    || !addresses(&known_host, port).await.is_disjoint(&wanted))
            {
                return Some(name);
            }
        }
    }
    None
}

async fn addresses(host: &str, port: u16) -> HashSet<IpAddr> {
    let found = tokio::net::lookup_host((host, port)).await;
    found.map_or_else(
        |_| HashSet::new(),
        |found| found.map(|address| address.ip()).collect(),
    )
}

fn tell(client: &JavaClient, message: &[&str]) {
    client.try_send_packet(&CCustomPayload::new(CHANNEL, &encode(message)));
}

/// `DataOutput.writeUTF` for each part.
fn encode(parts: &[&str]) -> Vec<u8> {
    let mut message = Vec::new();
    for part in parts {
        message.extend((part.len() as u16).to_be_bytes());
        message.extend(part.as_bytes());
    }
    message
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Servers(Vec<String>),
    /// The name of a server and where the proxy reaches it.
    Address(String, String, u16),
}

impl Answer {
    fn read(mut message: &[u8]) -> Option<Self> {
        match take_text(&mut message)? {
            "GetServers" => {
                let names = take_text(&mut message)?.split(", ");
                Some(Self::Servers(names.map(str::to_owned).collect()))
            }
            "ServerIP" => {
                let name = take_text(&mut message)?.to_owned();
                let host = take_text(&mut message)?.to_owned();
                let port = u16::from_be_bytes(*message.first_chunk()?);
                Some(Self::Address(name, host, port))
            }
            _ => None,
        }
    }
}

fn take_text<'a>(message: &mut &'a [u8]) -> Option<&'a str> {
    let (len, rest) = message.split_first_chunk()?;
    let (text, rest) = rest.split_at_checked(u16::from_be_bytes(*len).into())?;
    *message = rest;
    std::str::from_utf8(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_proxy_answers() {
        assert_eq!(encode(&["Connect", "game"]), b"\0\x07Connect\0\x04game");
        assert_eq!(
            Answer::read(b"\0\x0aGetServers\0\x0blobby, game"),
            Some(Answer::Servers(vec!["lobby".into(), "game".into()]))
        );
        let address = b"\0\x08ServerIP\0\x04game\0\x0810.0.0.2\x63\xde";
        assert_eq!(
            Answer::read(address),
            Some(Answer::Address("game".into(), "10.0.0.2".into(), 25566))
        );
        for len in 0..address.len() {
            assert_eq!(Answer::read(&address[..len]), None);
        }
        assert_eq!(Answer::read(b"\0\x0bPlayerCount\0\x04game\0\0\0\x01"), None);
    }
}
