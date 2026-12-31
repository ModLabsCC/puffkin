//! The resource packs that a client has.
//!
//! When a player is sent to another server, a cookie tells it about them. Clients keep their packs
//! then, but load every pack again that they are offered, also the same one.

use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

use percent_encoding::percent_decode_str;
use puffkin_data::packet::clientbound::play::{RESOURCE_PACK_POP, RESOURCE_PACK_PUSH};
use puffkin_protocol::{
    java::{
        client::play::{CAddResourcePack, CRemoveResourcePack, CStoreCookie},
        server::play::PlayResourcePackResult,
    },
    ser::{NetworkReadExt, NetworkReadSliceExt},
};
use puffkin_util::version::JavaMinecraftVersion;
use serde::{Deserialize, Serialize};
use tracing::debug;
use uuid::Uuid;

use super::{JavaClient, resource_packs::OfferedPack};
use crate::{
    entity::player::Player,
    plugin::api::events::player::player_resource_pack_status::PlayerResourcePackStatusEvent,
};

pub(super) const PACK_COOKIE: &str = "puffkin:resource_packs";

/// `ClientboundStoreCookiePacket.MAX_PAYLOAD_SIZE`.
const MAX_COOKIE_BYTES: usize = 5120;

/// How long the cookie counts, and by how much the clocks of two servers may differ.
const PACK_COOKIE_LIFETIME: Duration = Duration::from_mins(1);

/// Who wants a client to have a pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackOwner {
    /// It is in the settings or in the folder.
    Server,
    Plugin,
    /// A plugin of the server that the player came from. The pack goes once the player has joined,
    /// unless a plugin sends it here as well.
    PreviousServer,
}

/// A pack that a client was told to load. Later ones are on top.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientPack {
    /// What the client calls it. The same pack has another ID on every server.
    pub id: Uuid,
    pub sha1: String,
    /// Whether the client said that it uses the pack.
    pub loaded: bool,
    pub owner: PackOwner,
}

impl ClientPack {
    /// A pack of which only the ID is known.
    pub(super) const fn unknown(id: Uuid) -> Self {
        Self {
            id,
            sha1: String::new(),
            loaded: false,
            owner: PackOwner::Server,
        }
    }

    /// Whether the client uses this very file. Never if there is no hash to tell.
    pub(super) fn has_loaded(&self, sha1: &str) -> bool {
        let is_hash = sha1.len() == 40 && sha1.bytes().all(|byte| byte.is_ascii_hexdigit());
        self.loaded && is_hash && self.sha1.eq_ignore_ascii_case(sha1)
    }

    /// Whether a player in the game was sent this pack already, also if they declined it.
    pub(crate) fn was_sent(&self, offered: &OfferedPack) -> bool {
        self.owner == PackOwner::Server && (self.id == offered.id || self.has_loaded(&offered.sha1))
    }
}

/// How the packs of a client become those that it is offered.
pub(crate) struct PackChanges<'a> {
    /// To send in this order, because a client puts every pack it is sent on top.
    pub push: &'a [OfferedPack],
    /// To remove after that, so that the client only loads its resources once.
    pub pop: Vec<Uuid>,
}

impl<'a> PackChanges<'a> {
    /// Changes the list as the client will. `has` tells whether it does not need an offered pack.
    /// Packs of plugins stay where they are.
    pub(crate) fn apply(
        packs: &mut Vec<ClientPack>,
        offered: &'a [OfferedPack],
        has: impl Fn(&ClientPack, &OfferedPack) -> bool,
    ) -> Self {
        let mut kept = 0;
        let mut pop = Vec::new();
        packs.retain_mut(|pack| {
            if let Some(next) = offered.get(kept)
                && has(pack, next)
            {
                kept += 1;
                pack.owner = PackOwner::Server;
                pack.sha1.clone_from(&next.sha1);
                return true;
            }
            if pack.owner == PackOwner::Server {
                pop.push(pack.id);
                return false;
            }
            true
        });
        let push = &offered[kept..];
        for pack in push {
            // The client replaces a pack with the same ID
            pop.retain(|id| *id != pack.id);
            packs.retain(|known| known.id != pack.id);
            packs.push(ClientPack {
                sha1: pack.sha1.clone(),
                ..ClientPack::unknown(pack.id)
            });
        }
        Self { push, pop }
    }
}

/// What the next server learns about the packs of a player.
#[derive(Serialize, Deserialize)]
struct PackCookie {
    /// Where the player is sent. They may visit a server in between that changes their packs.
    host: String,
    port: u16,
    /// In seconds since 1970.
    sent_at: u64,
    /// ID, SHA-1 and whether a plugin sent it. The hash is empty if the client may have something
    /// else.
    packs: Vec<(Uuid, String, bool)>,
}

fn seconds_since_1970() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// Empty if the packs do not fit, which the next server treats like no cookie.
pub(super) fn write_pack_cookie(packs: &[ClientPack], host: &str, port: u16) -> Vec<u8> {
    let packs = packs.iter().map(|pack| {
        let sha1 = if pack.loaded { &pack.sha1 } else { "" };
        (pack.id, sha1.to_owned(), pack.owner != PackOwner::Server)
    });
    let cookie = PackCookie {
        host: host.to_owned(),
        port,
        sent_at: seconds_since_1970(),
        packs: packs.collect(),
    };
    let mut cookie = serde_json::to_vec(&cookie).unwrap_or_default();
    if cookie.len() > MAX_COOKIE_BYTES {
        cookie.clear();
    }
    cookie
}

/// The packs of a client that was sent here from another server. `None` if the cookie is not about
/// this transfer.
pub(super) async fn read_pack_cookie(
    cookie: &[u8],
    server_address: &str,
    server_port: u16,
    version: JavaMinecraftVersion,
) -> Option<Vec<ClientPack>> {
    let cookie: PackCookie = serde_json::from_slice(cookie).ok()?;
    if cookie.sent_at.abs_diff(seconds_since_1970()) > PACK_COOKIE_LIFETIME.as_secs()
        || !leads_here(&cookie, server_address, server_port, version).await
    {
        debug!(
            "Ignoring what the client says about its packs for {}:{}",
            cookie.host, cookie.port
        );
        return None;
    }
    let packs = cookie.packs.into_iter().map(|(id, sha1, plugin)| {
        let owner = if plugin {
            PackOwner::PreviousServer
        } else {
            PackOwner::Server
        };
        ClientPack {
            id,
            sha1,
            loaded: true,
            owner,
        }
    });
    Some(packs.collect())
}

/// Whether a client that was sent to the address in the cookie joins with this handshake.
async fn leads_here(
    cookie: &PackCookie,
    server_address: &str,
    server_port: u16,
    version: JavaMinecraftVersion,
) -> bool {
    let address = server_address.split('\0').next().unwrap_or_default();
    let (host, properties) = address.split_once('?').unwrap_or((address, ""));
    // `ServerConnectionDetails.KEY_ORIGIN_ADDRESS`: the address before it was looked up
    let origin = properties
        .split('&')
        .find_map(|property| property.strip_prefix("_o="));
    if let Some(origin) = origin {
        let origin = percent_decode_str(origin).decode_utf8_lossy();
        return origin.rsplit_once(':').is_some_and(|(host, port)| {
            port.parse() == Ok(cookie.port) && same_host(host, cookie)
        });
    }
    if server_port != cookie.port {
        return false;
    }
    if same_host(host, cookie) {
        return true;
    }
    // Older clients look up the name of an IP address and only send that
    let Ok(ip) = cookie.host.parse::<IpAddr>() else {
        return false;
    };
    version < JavaMinecraftVersion::V_26_4
        && tokio::net::lookup_host((host, server_port))
            .await
            .is_ok_and(|mut found| found.any(|found| found == SocketAddr::new(ip, server_port)))
}

fn same_host(host: &str, cookie: &PackCookie) -> bool {
    let plain = |host: &str| {
        host.trim_matches(['[', ']'])
            .trim_end_matches('.')
            .to_lowercase()
    };
    plain(host) == plain(&cookie.host)
}

impl JavaClient {
    pub(super) fn packs(&self) -> MutexGuard<'_, Vec<ClientPack>> {
        self.resource_packs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells the server that the player is about to be sent to which packs they have.
    pub(crate) fn send_pack_cookie(&self, host: &str, port: u16) {
        if self.version.load() >= JavaMinecraftVersion::V_1_20_5 {
            let cookie = write_pack_cookie(&self.packs(), host, port);
            self.try_send_packet(&CStoreCookie::new(&PACK_COOKIE.to_owned(), &cookie));
        }
    }

    pub(super) fn pack_answered(&self, id: Uuid, result: &PlayResourcePackResult) {
        let loaded = match result {
            // The client goes on with the pack and answers again
            PlayResourcePackResult::Accepted | PlayResourcePackResult::Downloaded => return,
            result => *result == PlayResourcePackResult::DownloadSuccess,
        };
        if let Some(pack) = self.packs().iter_mut().find(|pack| pack.id == id) {
            pack.loaded = loaded;
        }
    }

    /// Takes over a pack that a plugin sends and the player brought along. `false` if the client
    /// has to load it, because it does not have it or something else is on top of it.
    fn claim_pack(&self, id: Uuid, sha1: &str) -> bool {
        let mut packs = self.packs();
        let last_claimed = packs
            .iter()
            .rposition(|pack| pack.owner != PackOwner::PreviousServer);
        let claimed = packs.iter_mut().enumerate().find(|(index, pack)| {
            pack.id == id && last_claimed.is_none_or(|last| *index > last) && pack.has_loaded(sha1)
        });
        if let Some((_, pack)) = claimed {
            pack.owner = PackOwner::Plugin;
            return true;
        }
        packs.retain(|pack| pack.id != id);
        packs.push(ClientPack {
            sha1: sha1.to_owned(),
            owner: PackOwner::Plugin,
            ..ClientPack::unknown(id)
        });
        false
    }

    /// Packs of the server stay in the list, so that a plugin can keep them away.
    fn forget_packs(&self, id: Option<Uuid>) {
        self.packs().retain_mut(|pack| {
            let removed = id.is_none_or(|id| id == pack.id);
            pack.loaded &= !removed;
            !removed || pack.owner == PackOwner::Server
        });
    }

    /// Removes what plugins of the previous server sent and no plugin sent here.
    pub(crate) async fn remove_packs_of_previous_server(&self) {
        let mut removed = Vec::new();
        self.packs().retain(|pack| {
            let stays = pack.owner != PackOwner::PreviousServer;
            if !stays {
                removed.push(pack.id);
            }
            stays
        });
        for id in removed {
            self.send_packet(&CRemoveResourcePack::new(Some(&id))).await;
        }
    }

    /// Notices when a plugin sends or removes packs with a packet of its own.
    pub(super) fn observe_raw_pack(&self, packet_id: i32, mut payload: &[u8]) {
        if packet_id == RESOURCE_PACK_PUSH.0
            && let Ok(id) = payload.get_uuid()
            && payload.get_str_borrowed().is_ok()
            && let Ok(sha1) = payload.get_str_borrowed()
        {
            // The packet is sent anyway
            self.forget_packs(Some(id));
            self.claim_pack(id, sha1);
        } else if packet_id == RESOURCE_PACK_POP.0
            && let Ok(one) = payload.get_bool()
        {
            self.forget_packs(one.then(|| payload.get_uuid().ok()).flatten());
        }
    }
}

impl Player {
    /// Sends a resource pack for a plugin. If the player brought it along from another server, it is
    /// not loaded again, and plugins learn at once that it is there.
    pub fn send_resource_pack(self: &Arc<Self>, pack: &CAddResourcePack) {
        let Some(client) = self.client.java() else {
            return;
        };
        if !client.claim_pack(*pack.uuid, pack.hash) {
            client.try_send_packet(pack);
            return;
        }
        let Some(server) = self.world().server.upgrade() else {
            return;
        };
        let event = PlayerResourcePackStatusEvent::new(
            self.clone(),
            pack.uuid.to_string(),
            format!("{:?}", PlayResourcePackResult::DownloadSuccess),
        );
        // Not here, because the plugin that sends the pack may still be in an event
        let firing = server.clone();
        server.spawn_task(async move {
            firing.plugin_manager.fire(&firing, event).await;
        });
    }

    /// Removes a resource pack for a plugin, or all of them.
    pub fn remove_resource_packs(&self, id: Option<Uuid>) {
        if let Some(client) = self.client.java() {
            client.forget_packs(id);
            client.try_send_packet(&CRemoveResourcePack::new(id.as_ref()));
        }
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::packet::CURRENT_MC_VERSION;

    use super::*;
    use crate::test_support::{java_sound_recipient, server};

    /// A pack is a letter for its content and a number for the server, which decides its ID.
    fn id(name: &str) -> Uuid {
        Uuid::new_v3(&Uuid::NAMESPACE_DNS, name.as_bytes())
    }

    fn sha1(name: &str) -> String {
        name[..1].repeat(40)
    }

    fn pack(name: &str, owner: PackOwner) -> ClientPack {
        ClientPack {
            id: id(name),
            sha1: sha1(name),
            loaded: true,
            owner,
        }
    }

    #[test]
    fn a_client_only_gets_what_it_does_not_have_in_this_order() {
        for (had, offered, pushed, popped) in [
            ("a1 b1", "a2 b2", "", ""),
            ("a1 b1", "a2 b2 c2", "c2", ""),
            ("a1 b1 c1", "a2 c2", "", "b1"),
            ("a1 b1", "b2 a2", "a2", "a1"),
            ("a1 b1", "c2 b2", "c2 b2", "a1 b1"),
            ("b1", "a2 b1", "a2 b1", ""),
            ("a1", "", "", "a1"),
        ] {
            let names = |names: &'static str| names.split_whitespace();
            let mut packs: Vec<_> = names(had)
                .map(|name| pack(name, PackOwner::Server))
                .collect();
            packs.insert(0, pack("f1", PackOwner::Plugin));
            let offered: Vec<_> = names(offered)
                .map(|name| OfferedPack {
                    id: id(name),
                    url: String::new(),
                    sha1: sha1(name).to_uppercase(),
                    required: false,
                })
                .collect();
            let has = |pack: &ClientPack, offered: &OfferedPack| pack.has_loaded(&offered.sha1);
            let changes = PackChanges::apply(&mut packs, &offered, has);

            let push: Vec<_> = changes.push.iter().map(|pack| pack.id).collect();
            assert_eq!(push, names(pushed).map(id).collect::<Vec<_>>(), "{had}");
            assert_eq!(changes.pop, names(popped).map(id).collect::<Vec<_>>());
            assert_eq!(packs[0], pack("f1", PackOwner::Plugin));
            let hashes = packs[1..].iter().map(|pack| &pack.sha1);
            assert!(hashes.eq(offered.iter().map(|pack| &pack.sha1)), "{had}");
        }
    }

    #[test]
    fn a_pack_without_a_hash_or_that_failed_is_not_there() {
        let mut known = pack("a1", PackOwner::Server);
        assert!(known.has_loaded(&sha1("a")));
        known.loaded = false;
        assert!(!known.has_loaded(&sha1("a")));
        known.loaded = true;
        known.sha1.clear();
        assert!(!known.has_loaded(""));
    }

    #[tokio::test]
    async fn the_cookie_only_counts_where_it_leads() -> Result<(), Box<dyn std::error::Error>> {
        const OLDER: JavaMinecraftVersion = JavaMinecraftVersion::V_26_3;
        for (target, joined, version, counts) in [
            ("a.example", ("A.example.", 1), CURRENT_MC_VERSION, true),
            ("a.example", ("a.example\0FML3\0", 1), OLDER, true),
            ("a.example", ("a.example", 2), CURRENT_MC_VERSION, false),
            ("a.example", ("b.example", 1), CURRENT_MC_VERSION, false),
            // An SRV record or an IP address
            (
                "a.example",
                ("node.example?_id=x&_o=a.example%3A1", 9),
                CURRENT_MC_VERSION,
                true,
            ),
            (
                "a.example",
                ("a.example?_o=b.example%3A1", 1),
                CURRENT_MC_VERSION,
                false,
            ),
            (
                "::1",
                ("host.example?_o=::1:1", 1),
                CURRENT_MC_VERSION,
                true,
            ),
            ("127.0.0.1", ("localhost", 1), OLDER, true),
            ("127.0.0.2", ("localhost", 1), OLDER, false),
        ] {
            let packs = [pack("a1", PackOwner::Server), pack("b1", PackOwner::Plugin)];
            let cookie = write_pack_cookie(&packs, target, 1);
            let read = read_pack_cookie(&cookie, joined.0, joined.1, version).await;
            let expected = [
                pack("a1", PackOwner::Server),
                pack("b1", PackOwner::PreviousServer),
            ];
            assert_eq!(read, counts.then(|| expected.to_vec()), "{joined:?}");
        }

        let mut old: PackCookie = serde_json::from_slice(&write_pack_cookie(&[], "a", 1))?;
        old.sent_at -= 61;
        let old = serde_json::to_vec(&old)?;
        assert_eq!(
            read_pack_cookie(&old, "a", 1, CURRENT_MC_VERSION).await,
            None
        );
        let many = vec![pack("a1", PackOwner::Server); 100];
        assert!(write_pack_cookie(&many, "a", 1).is_empty());
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plugins_keep_the_packs_that_players_bring_along()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.worlds.load().first().cloned().ok_or("no world")?;
        let (player, _peer) = java_sound_recipient(&server, &world, "Packs")?;
        let client = player.client.java().ok_or("no client")?;
        let brought = |name| pack(name, PackOwner::PreviousServer);
        *client.packs() = vec![
            pack("s1", PackOwner::Server),
            brought("a1"),
            brought("b1"),
            brought("c1"),
        ];

        let claimed = |name| client.claim_pack(id(name), &sha1(name));
        assert!(claimed("a1"));
        assert!(claimed("c1"));
        // It would end up on top of c1 for somebody who just joined
        assert!(!claimed("b1"));
        assert!(!client.claim_pack(id("a1"), &sha1("d")));
        client.packs().insert(0, brought("e1"));
        client.remove_packs_of_previous_server().await;
        let left: Vec<_> = client.packs().iter().map(|pack| pack.id).collect();
        assert_eq!(left, ["s1", "c1", "b1", "a1"].map(id));

        // The server still knows that it sent s1, but the next one must not count on it
        player.remove_resource_packs(None);
        let mut removed = pack("s1", PackOwner::Server);
        removed.loaded = false;
        assert_eq!(*client.packs(), [removed]);
        client.close();
        server.shutdown().await;
        Ok(())
    }
}
