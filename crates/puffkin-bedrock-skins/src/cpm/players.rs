//! Sends the models to players with the mod, `com.tom.cpm.shared.network`.

use std::{
    io::Cursor,
    sync::{Arc, Mutex, Weak},
};

use puffkin_core::{entity::player::Player, net::bedrock::skin::SkinLogin, server::Server};
use puffkin_nbt::{Nbt, compound::NbtCompound, deserializer::NbtReadHelperJava, tag::NbtTag};
use puffkin_protocol::{
    VarInt,
    bedrock::client::Skin,
    java::client::play::CCustomPayload,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use rustc_hash::{FxHashMap, FxHashSet};
use tracing::debug;
use uuid::Uuid;

use super::{convert, download::PersonaDownload};
use crate::{REGISTER, lock};

pub const CHANNELS: &str = "cpm_net:";
const HELLO: &str = "cpm_net:hello";
const GET_SKIN: &str = "cpm_net:get_skin";
const SET_SKIN: &str = "cpm_net:set_skin";
const REQUEST_PLAYER: &str = "cpm_net:req_pl";
/// Those that clients send on.
const LISTENED: [&str; 3] = [HELLO, SET_SKIN, REQUEST_PLAYER];

/// The NBT that a client gets for a model.
type Model = Arc<Vec<u8>>;

/// Shows the models of the players who are online to those with the mod.
pub struct Cpm {
    persona: PersonaDownload,
    sessions: Mutex<FxHashMap<Uuid, Session>>,
}

struct Session {
    player: Weak<Player>,
    /// The ID of a Bedrock player's Xbox account, if it is authenticated.
    xuid: Option<String>,
    /// The Bedrock skin that `model` is made from.
    skin: Option<Arc<Skin>>,
    model: Option<Model>,
    viewer: Viewer,
    /// What the client knows. It keeps the models of players that it doesn't see any more.
    shown: FxHashMap<Uuid, Weak<Vec<u8>>>,
    /// Players who came into view with a model that the client doesn't know.
    appeared: FxHashSet<Uuid>,
}

/// How far the greeting of a player got.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Viewer {
    New,
    /// Is in the game long enough to be greeted.
    Ready,
    /// Players without the mod stay here.
    Greeted,
    HasMod,
}

impl Cpm {
    pub fn new(persona_url: Option<&str>) -> Self {
        Self {
            persona: PersonaDownload::new(persona_url),
            sessions: Mutex::default(),
        }
    }

    pub fn join(&self, player: &Arc<Player>, login: Option<&SkinLogin>) {
        if player.client.java().is_some() {
            // Mod loaders only send on channels the server listens to.
            let channels = LISTENED.join("\0");
            player.try_send_client_packet(&CCustomPayload::new(REGISTER, channels.as_bytes()));
        }
        let session = Session {
            player: Arc::downgrade(player),
            xuid: login.map(|login| login.xuid.clone()),
            skin: None,
            model: None,
            viewer: Viewer::New,
            shown: FxHashMap::default(),
            appeared: FxHashSet::default(),
        };
        lock(&self.sessions).insert(player.gameprofile.id, session);
    }

    pub fn leave(&self, player: &Player) {
        lock(&self.sessions).remove(&player.gameprofile.id);
    }

    pub fn receive(&self, player: &Player, channel: &str, mut data: &[u8]) {
        let mut sessions = lock(&self.sessions);
        let Some(session) = sessions.get_mut(&player.gameprofile.id) else {
            return;
        };
        match channel {
            HELLO => {
                session.viewer = Viewer::HasMod;
                drop(sessions);
                player.try_send_client_packet(&CCustomPayload::new(GET_SKIN, &[0]));
            }
            // The player's own model, or nothing for the normal skin
            SET_SKIN => {
                let Ok(nbt) = Nbt::read(&mut NbtReadHelperJava::new(Cursor::new(data))) else {
                    return;
                };
                session.model = (nbt.get_byte_array("data")).map(|model| skin_data(model.into()));
            }
            REQUEST_PLAYER => {
                // The least significant half comes first.
                let (Ok(low), Ok(high), Ok(with_model)) =
                    (data.get_u64_be(), data.get_u64_be(), data.get_bool())
                else {
                    return;
                };
                if with_model {
                    session.shown.remove(&Uuid::from_u64_pair(high, low));
                }
            }
            _ => {}
        }
    }

    /// Runs once a second.
    pub fn tick(self: &Arc<Self>, server: &Arc<Server>) {
        let mut greeted = Vec::new();
        let mut changed = Vec::new();
        let mut updates = Vec::new();
        {
            let mut sessions = lock(&self.sessions);
            let mut players = Vec::with_capacity(sessions.len());
            for (id, session) in sessions.iter() {
                if let Some(player) = session.player.upgrade() {
                    // A skin from a plugin replaces the model.
                    let shows_model =
                        player.client.bedrock().is_none() || player.shows_own_bedrock_skin();
                    let model = session.model.clone().filter(|_| shows_model);
                    players.push((*id, player, model));
                }
            }
            let is_used = (sessions.values()).any(|session| session.viewer == Viewer::HasMod);
            for (id, player, _) in &players {
                let Some(session) = sessions.get_mut(id) else {
                    continue;
                };
                if player.client.java().is_some() {
                    match session.viewer {
                        Viewer::New => session.viewer = Viewer::Ready,
                        Viewer::Ready => {
                            session.viewer = Viewer::Greeted;
                            greeted.push(player.clone());
                        }
                        Viewer::Greeted => {}
                        Viewer::HasMod => session.update(id, player, &players, &mut updates),
                    }
                } else if is_used
                    && let Some(skin) = player.own_bedrock_skin()
                    && !(session.skin.as_ref()).is_some_and(|last| Arc::ptr_eq(last, &skin))
                {
                    session.skin = Some(skin.clone());
                    changed.push((player.clone(), skin, session.xuid.clone()));
                }
            }
        }
        // Plugins see the packets, so the sessions must not be locked here.
        for player in greeted {
            player.try_send_client_packet(&CCustomPayload::new(HELLO, &hello()));
        }
        for (viewer, player, model) in updates {
            let mut data = Vec::new();
            if data.write_var_int(&VarInt(player.entity_id())).is_ok() {
                match model {
                    Some(model) => data.extend_from_slice(&model),
                    None => data.extend_from_slice(&Nbt::from(NbtCompound::new()).write()),
                }
                viewer.try_send_client_packet(&CCustomPayload::new(SET_SKIN, &data));
            }
        }
        for (player, skin, xuid) in changed {
            self.prepare(server, &player, skin, xuid);
        }
    }

    /// Makes the model for a new skin.
    fn prepare(
        self: &Arc<Self>,
        server: &Arc<Server>,
        player: &Arc<Player>,
        skin: Arc<Skin>,
        xuid: Option<String>,
    ) {
        let cpm = self.clone();
        let compute_pool = server.compute_pool.clone();
        let task_player = player.clone();
        player.client.spawn_task(async move {
            let player = task_player;
            let model = async {
                let persona = match &xuid {
                    Some(xuid) if skin.is_persona => cpm.persona.fetch(xuid, &skin).await,
                    _ => None,
                };
                let (send, receive) = tokio::sync::oneshot::channel();
                let skin = skin.clone();
                compute_pool.spawn(move || {
                    let model = convert(&skin, persona.as_deref());
                    let _ = send.send(model.map(|model| {
                        let model: Box<[i8]> = model.into_iter().map(u8::cast_signed).collect();
                        skin_data(model)
                    }));
                });
                receive.await.ok().flatten()
            };
            let model = tokio::select! {
                () = player.client.await_close_interrupt() => return,
                model = model => model,
            };
            if model.is_none() {
                debug!("The skin of {} has no 3D model", player.gameprofile.name);
            }
            if let Some(session) = lock(&cpm.sessions).get_mut(&player.gameprofile.id)
                && (session.skin.as_ref()).is_some_and(|current| Arc::ptr_eq(current, &skin))
            {
                session.model = model;
            }
        });
    }
}

type Update = (Arc<Player>, Arc<Player>, Option<Model>);

impl Session {
    /// Collects the models that a client with the mod doesn't know yet. It only takes those of
    /// players that it sees.
    fn update(
        &mut self,
        id: &Uuid,
        viewer: &Arc<Player>,
        players: &[(Uuid, Arc<Player>, Option<Model>)],
        updates: &mut Vec<Update>,
    ) {
        let appeared = std::mem::take(&mut self.appeared);
        for (other, player, model) in players {
            let known = self.shown.get(other);
            let is_known = match (known, model) {
                (Some(known), Some(model)) => known.ptr_eq(&Arc::downgrade(model)),
                (None, None) => true,
                _ => false,
            };
            let is_seen = || {
                (player.world().entity_tracker)
                    .get_tracked_entity(player.entity_id())
                    .is_some_and(|entity| entity.is_seen_by(id))
            };
            if other == id || is_known || !is_seen() {
                continue;
            }
            // The client may still wait for the packet with the player.
            if !appeared.contains(other) {
                self.appeared.insert(*other);
                continue;
            }
            match model {
                Some(model) => self.shown.insert(*other, Arc::downgrade(model)),
                None => self.shown.remove(other),
            };
            updates.push((viewer.clone(), player.clone(), model.clone()));
        }
    }
}

/// Tells the client that the server has the mod, but none of its optional features.
fn hello() -> Vec<u8> {
    let mut hello = NbtCompound::new();
    // Players without the mod may stay.
    hello.put_int("kickTime", 0);
    hello.put_compound("caps", NbtCompound::new());
    hello.put_compound("scaling", NbtCompound::new());
    Nbt::from(hello).write().to_vec()
}

fn skin_data(model: Box<[i8]>) -> Model {
    let mut data = NbtCompound::new();
    data.put_bool("forced", false);
    data.put("data", NbtTag::ByteArray(model));
    Arc::new(Nbt::from(data).write().to_vec())
}
