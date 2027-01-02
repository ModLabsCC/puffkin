//! What plugins keep in the game of a Java player. The game takes it along when a server sends it
//! on to another one.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_java_multiversion::play_packet_to_current;
use puffkin_protocol::{
    RawPacket, ServerPacket,
    java::{
        client::play::{CPlayCookieRequest, CStoreCookie},
        server::play::SCookieResponse,
    },
    packet::MultiVersionJavaPacket,
};
use puffkin_util::{identifier::Identifier, version::JavaMinecraftVersion};
use thiserror::Error;
use tokio::sync::oneshot;

use super::JavaClient;

/// A client answers right away, so there is no use in waiting longer.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

type Cookie = Option<Box<[u8]>>;

/// Who waits for which cookie.
#[derive(Default)]
pub(super) struct AwaitedCookies(Mutex<Vec<(String, oneshot::Sender<Cookie>)>>);

impl AwaitedCookies {
    fn lock(&self) -> MutexGuard<'_, Vec<(String, oneshot::Sender<Cookie>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, name: String) -> oneshot::Receiver<Cookie> {
        let (sender, cookie) = oneshot::channel();
        let mut awaited = self.lock();
        awaited.retain(|(_, sender)| !sender.is_closed());
        awaited.push((name, sender));
        cookie
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CookieError {
    #[error("{0} is no valid name for a cookie")]
    InvalidName(String),
    #[error("a cookie has at most {} bytes", CStoreCookie::MAX_PAYLOAD_SIZE)]
    TooLong,
    #[error("the game of the player is older than 1.20.5, which has no cookies")]
    TooOld,
    #[error("the player has left")]
    Left,
    #[error("the game of the player did not answer")]
    NoAnswer,
}

impl JavaClient {
    /// Stores something in the game until the player closes it or connects to a server by
    /// themselves. Like [`Self::request_cookie`] it also works before the player has joined.
    ///
    /// # Errors
    ///
    /// Fails if it can't be stored.
    pub fn store_cookie(&self, name: &str, value: &[u8]) -> Result<(), CookieError> {
        let name = self.cookie_name(name)?;
        if value.len() > CStoreCookie::MAX_PAYLOAD_SIZE {
            return Err(CookieError::TooLong);
        }
        self.queue_before_login(&CStoreCookie::new(&name, value))
            .map(drop)
            .ok_or(CookieError::Left)
    }

    /// Asks the game for a cookie. `None` if it has none with this name.
    ///
    /// # Errors
    ///
    /// Fails if the game can't be asked or doesn't answer.
    pub async fn request_cookie(&self, name: &str) -> Result<Cookie, CookieError> {
        let name = self.cookie_name(name)?;
        let cookie = self.awaited_cookies.add(name.clone());
        self.queue_before_login(&CPlayCookieRequest::new(&name))
            .ok_or(CookieError::Left)?;
        tokio::select! {
            cookie = tokio::time::timeout(ANSWER_LIMIT, cookie) => {
                cookie.ok().and_then(Result::ok).ok_or(CookieError::NoAnswer)
            }
            () = self.await_close_interrupt() => Err(CookieError::Left),
        }
    }

    /// The name with its namespace, if the client has cookies.
    fn cookie_name(&self, name: &str) -> Result<String, CookieError> {
        if self.version.load() < JavaMinecraftVersion::V_1_20_5 {
            return Err(CookieError::TooOld);
        }
        Identifier::parse(name)
            .map(|name| name.to_string())
            .map_err(|_| CookieError::InvalidName(name.to_owned()))
    }

    /// Hands a cookie over as soon as it is there. A plugin may hold up the join until it has the
    /// cookie, and packets are only handled after the join.
    pub(super) fn receive_cookie_early(&self, packet: &RawPacket) {
        if self.translated_by_plugin || self.awaited_cookies.lock().is_empty() {
            return;
        }
        let translated = self.translated_version().and_then(|version| {
            play_packet_to_current(packet.id, &packet.payload, version, Default::default)
        });
        let (id, mut payload) = (translated.as_ref())
            .map_or((packet.id, &*packet.payload), |(id, payload)| {
                (*id, payload.as_slice())
            });
        if id == SCookieResponse::to_id(CURRENT_MC_VERSION)
            && let Ok(cookie) = SCookieResponse::read(&mut payload, &CURRENT_MC_VERSION)
        {
            self.hand_over_cookie(&cookie);
        }
    }

    /// All but the cookies of clients that a plugin translates for were handed over in
    /// [`Self::receive_cookie_early`].
    pub(super) fn handle_cookie_response(&self, cookie: &SCookieResponse<'_>) {
        if self.translated_by_plugin {
            self.hand_over_cookie(cookie);
        }
    }

    fn hand_over_cookie(&self, cookie: &SCookieResponse<'_>) {
        let mut awaited = self.awaited_cookies.lock();
        if let Some(index) = awaited.iter().position(|(name, _)| name == cookie.key) {
            let (_, sender) = awaited.remove(index);
            // Whoever asked may not wait any more
            let _ = sender.send(cookie.payload.map(Into::into));
        }
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::dimension::Dimension;
    use puffkin_protocol::{
        ClientPacket,
        java::{packet_decoder::TCPNetworkDecoder, packet_encoder::TCPNetworkEncoder},
    };
    use tokio::{io::BufReader, time::timeout};

    use super::*;
    use crate::test_support::{HANG_TIMEOUT, java_sound_recipient, server};

    fn payload(packet: &impl ClientPacket) -> Vec<u8> {
        let mut payload = Vec::new();
        (packet.write_packet_data(&mut payload, &CURRENT_MC_VERSION)).expect("The packet is valid");
        payload
    }

    #[tokio::test]
    async fn a_cookie_can_decide_about_a_login() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = java_sound_recipient(&server, &world, "Alex")?;
        let client = player.client.java().ok_or("Expected Java client")?;
        let (reader, writer) = tokio::io::split(peer);
        let mut decoder = TCPNetworkDecoder::new(BufReader::new(reader));
        let mut encoder = TCPNetworkEncoder::new(writer);

        client.hold_until_login();
        let check = client.await_admission(&server, async {
            client.store_cookie("lobby:visits", b"3")?;
            // Two plugins can ask for the same one
            let first = client.request_cookie("lobby:visits");
            tokio::try_join!(first, client.request_cookie("lobby:visits"))
        });
        let game = async {
            for (id, expected) in [
                (
                    CStoreCookie::to_id(CURRENT_MC_VERSION),
                    &b"\x0clobby:visits\x013"[..],
                ),
                (
                    CPlayCookieRequest::to_id(CURRENT_MC_VERSION),
                    b"\x0clobby:visits",
                ),
                (
                    CPlayCookieRequest::to_id(CURRENT_MC_VERSION),
                    b"\x0clobby:visits",
                ),
            ] {
                let packet = loop {
                    let packet = decoder.get_raw_packet().await?;
                    if packet.id == id {
                        break packet;
                    }
                };
                assert_eq!(&packet.payload[..], expected);
            }
            for (key, payload) in [
                ("other:visits", Some(&b"1"[..])),
                ("lobby:visits", Some(b"3")),
                ("lobby:visits", None),
            ] {
                let answer = client.serialize_packet(&SCookieResponse { key, payload })?;
                encoder.write_packet(answer).await?;
            }
            encoder.flush().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (cookies, sent) = timeout(HANG_TIMEOUT, async { tokio::join!(check, game) }).await?;
        sent?;
        assert_eq!(cookies?, (Some(Box::from(&b"3"[..])), None));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn says_why_there_is_no_cookie() -> Result<(), Box<dyn std::error::Error>> {
        /// Of 1.20.5
        const OLD_COOKIE_RESPONSE: i32 = 17;

        let folder = tempfile::tempdir()?;
        let server = server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = java_sound_recipient(&server, &world, "Alex")?;
        let client = player.client.java().ok_or("Expected Java client")?;

        let invalid = Err(CookieError::InvalidName("My Plugin".into()));
        assert_eq!(client.store_cookie("My Plugin", b""), invalid);
        assert_eq!(client.store_cookie("a", &[0; 5120]), Ok(()));
        let too_long = client.store_cookie("a", &[0; 5121]);
        assert_eq!(too_long, Err(CookieError::TooLong));
        tokio::time::pause();
        assert_eq!(client.request_cookie("a").await, Err(CookieError::NoAnswer));
        tokio::time::resume();

        // An older game has other numbers for the packets
        client.version.store(JavaMinecraftVersion::V_1_20_5);
        let answer = async {
            tokio::task::yield_now().await;
            let answer = SCookieResponse {
                key: "minecraft:a",
                payload: Some(b"1"),
            };
            client.receive_cookie_early(&RawPacket {
                id: OLD_COOKIE_RESPONSE,
                payload: payload(&answer).into(),
            });
        };
        let (cookie, ()) = tokio::join!(client.request_cookie("a"), answer);
        assert_eq!(cookie, Ok(Some(Box::from(&b"1"[..]))));
        client.version.store(JavaMinecraftVersion::V_1_20_3);
        assert_eq!(client.request_cookie("a").await, Err(CookieError::TooOld));

        client.version.store(CURRENT_MC_VERSION);
        let leave = async {
            tokio::task::yield_now().await;
            client.close();
        };
        let (cookie, ()) = tokio::join!(client.request_cookie("a"), leave);
        assert_eq!(cookie, Err(CookieError::Left));
        server.shutdown().await;
        Ok(())
    }
}
