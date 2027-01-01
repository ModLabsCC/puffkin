//! The dialogs that a client opens by itself, without telling the server: with the key for quick
//! actions and from the pause screen. It finds them in two tags, which can differ for each player.

use std::{collections::BTreeMap, sync::PoisonError};

use puffkin_data::{
    loaded_tags,
    tag::{self, RegistryKey},
};
use puffkin_protocol::java::client::play::CUpdateRegistryTags;
use puffkin_util::version::JavaMinecraftVersion;

use super::Player;
use crate::{data::datapack::dynamic_registry_manager::DIALOGS, net::java::JavaClient};

/// The tags that plugins changed for a player, with the numbers of the dialogs.
pub(super) type DialogTags = BTreeMap<&'static str, Vec<u16>>;

impl Player {
    /// Whether the client has a key for quick actions and shows dialogs on the pause screen. Those of
    /// Java Edition do since 1.21.6.
    #[must_use]
    pub fn has_quick_actions_key(&self) -> bool {
        self.dialog_client().is_some()
    }

    fn dialog_client(&self) -> Option<&JavaClient> {
        let client = self.client.java()?;
        (client.version.load() >= JavaMinecraftVersion::V_1_21_6).then_some(client)
    }

    /// Changes what the key for quick actions opens for this player until they leave. With several
    /// dialogs it is a list of them, and without any it does nothing.
    ///
    /// Fails for a dialog that is neither in a data pack nor registered. Does nothing for clients
    /// without this key.
    pub fn set_quick_actions(&self, dialogs: &[&str]) -> Result<(), String> {
        self.set_dialog_tag(&tag::Dialog::MINECRAFT_QUICK_ACTIONS, dialogs)
    }

    /// Like [`Self::set_quick_actions`], for the button that the pause screen has for dialogs.
    /// Without any, it leads to the links of the server if there are some.
    pub fn set_pause_screen_additions(&self, dialogs: &[&str]) -> Result<(), String> {
        self.set_dialog_tag(&tag::Dialog::MINECRAFT_PAUSE_SCREEN_ADDITIONS, dialogs)
    }

    fn set_dialog_tag(&self, tag: &tag::Tag, dialogs: &[&str]) -> Result<(), String> {
        let world = self.world();
        let Some(server) = world.server.upgrade() else {
            return Ok(());
        };
        let registries = &server.datapack_manager.dynamic_registry_manager;
        let ids = dialogs.iter().map(|name| {
            let id = registries.get_raw_id(DIALOGS, name);
            id.and_then(|id| id.try_into().ok())
                .ok_or_else(|| format!("there is no dialog {name}"))
        });
        let ids = ids.collect::<Result<_, _>>()?;
        self.dialog_tags
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(tag.name(), ids);
        self.send_own_dialog_tags();
        Ok(())
    }

    /// Replaces the tags of the data packs, which are the same for everybody.
    pub(crate) fn send_own_dialog_tags(&self) {
        let own = self
            .dialog_tags
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if own.is_empty() {
            return;
        }
        let Some(client) = self.dialog_client() else {
            return;
        };
        let loaded = loaded_tags::snapshot();
        let mut tags = loaded.all(RegistryKey::Dialog);
        tags.retain(|(name, _)| !own.contains_key(name));
        tags.extend(own.iter().map(|(name, ids)| (*name, &ids[..])));
        client.try_send_packet(&CUpdateRegistryTags::new(RegistryKey::Dialog, &tags));
    }

    /// Whether plugins changed the tags for this player.
    pub(super) fn has_own_dialog_tags(&self) -> bool {
        let tags = self.dialog_tags.lock();
        !tags.unwrap_or_else(PoisonError::into_inner).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::{error::Error, sync::Arc};

    use puffkin_data::{
        dimension::Dimension,
        packet::{CURRENT_MC_VERSION, clientbound::play::UPDATE_TAGS},
    };
    use puffkin_nbt::compound::NbtCompound;
    use puffkin_protocol::{
        ConnectionState,
        java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder},
        ser::{NetworkReadExt, NetworkReadSliceExt},
    };
    use tokio::io::{BufReader, DuplexStream};

    use super::*;
    use crate::{
        server::Server,
        test_support::{java_sound_recipient, read_java_packets_through_marker, server},
    };

    const KEY: &str = "minecraft:quick_actions";
    const PAUSE: &str = "minecraft:pause_screen_additions";

    /// A client with the tags of the dialogs that it was told.
    struct Client {
        player: Arc<Player>,
        decoder: TCPNetworkDecoder<BufReader<DuplexStream>>,
        tags: BTreeMap<String, Vec<i32>>,
    }

    impl Client {
        fn new(server: &Arc<Server>, name: &str) -> Result<Self, Box<dyn Error>> {
            let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
            let (player, peer) = java_sound_recipient(server, &world, name)?;
            Ok(Self {
                player,
                decoder: TCPNetworkDecoder::new(BufReader::new(peer)),
                tags: BTreeMap::new(),
            })
        }

        fn client(&self) -> &JavaClient {
            self.player.client.java().unwrap()
        }

        /// How often it was told the tags since the last call.
        async fn read(&mut self) -> Result<usize, Box<dyn Error>> {
            self.client().try_send_packet(&CKeepAlive::new(1));
            let read = read_java_packets_through_marker(&mut self.decoder, CURRENT_MC_VERSION, 1);
            let packets = read.await?.into_iter();
            let packets = packets.filter(|packet| packet.id == UPDATE_TAGS.0);
            let mut count = 0;
            for packet in packets {
                self.apply(&packet.payload)?;
                count += 1;
            }
            Ok(count)
        }

        fn apply(&mut self, mut packet: &[u8]) -> Result<(), Box<dyn Error>> {
            for _ in 0..packet.get_var_int()?.0 {
                let is_dialogs = packet.get_str_borrowed()? == DIALOGS;
                let mut tags = BTreeMap::new();
                for _ in 0..packet.get_var_int()?.0 {
                    let name = packet.get_str_borrowed()?.to_owned();
                    let ids = packet.get_list(|packet| Ok(packet.get_var_int()?.0))?;
                    tags.insert(name, ids);
                }
                if is_dialogs {
                    self.tags = tags;
                }
            }
            Ok(())
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_player_has_own_dialogs_until_they_leave() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let registries = &server.datapack_manager.dynamic_registry_manager;
        for name in ["test:lobby", "test:shop"] {
            registries.register_dialog(name, NbtCompound::new())?;
        }
        let id = |name| registries.get_raw_id(DIALOGS, name).unwrap().cast_signed();
        let [lobby, shop] = ["test:lobby", "test:shop"].map(id);
        let mut alex = Client::new(&server, "Alex")?;
        let mut steve = Client::new(&server, "Steve")?;

        alex.player.set_quick_actions(&["test:lobby"])?;
        steve
            .player
            .set_quick_actions(&["test:shop", "test:lobby"])?;
        steve.player.set_pause_screen_additions(&["test:shop"])?;
        assert_eq!((alex.read().await?, steve.read().await?), (1, 2));
        assert_eq!(
            (&alex.tags[KEY], &alex.tags[PAUSE]),
            (&vec![lobby], &vec![])
        );
        let steves = steve.tags.clone();
        assert_eq!(
            (&steves[KEY], &steves[PAUSE]),
            (&vec![shop, lobby], &vec![shop])
        );

        let unknown = steve.player.set_quick_actions(&["test:shop", "test:none"]);
        assert_eq!(unknown, Err("there is no dialog test:none".to_owned()));
        alex.player.set_quick_actions(&[])?;
        assert_eq!((alex.read().await?, steve.read().await?), (1, 0));
        assert!(alex.tags[KEY].is_empty());

        // Everybody gets the tags of the data packs again
        server.reload_datapacks();
        assert_eq!((alex.read().await?, steve.read().await?), (2, 2));
        assert_eq!((&alex.tags[KEY], &steve.tags), (&vec![], &steves));

        // The next server doesn't know them
        steve.player.set_client_loaded(true);
        steve.client().connection_state.store(ConnectionState::Play);
        let session = steve.player.play_session(steve.client(), &server, true);
        for packet in session.ok_or("Steve has to load again")?.cleanup {
            let mut packet = &packet[..];
            if packet.get_var_int()?.0 == UPDATE_TAGS.0 {
                steve.apply(packet)?;
            }
        }
        assert_eq!((&steve.tags[KEY], &steve.tags[PAUSE]), (&vec![], &vec![]));

        let old = alex.client();
        old.version.store(JavaMinecraftVersion::V_1_21_5);
        assert!(!alex.player.has_quick_actions_key());
        alex.player.set_quick_actions(&["test:shop"])?;
        old.version.store(CURRENT_MC_VERSION);
        assert_eq!(alex.read().await?, 0);
        server.stop();
        server.shutdown().await;
        Ok(())
    }
}
