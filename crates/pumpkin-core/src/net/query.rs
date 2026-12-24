use std::{
    ffi::{CString, NulError},
    hash::{BuildHasher, RandomState},
    io::ErrorKind,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use pumpkin_protocol::query::{
    CBasicStatus, CFullStatus, CHandshake, PacketType, RawQueryPacket, SHandshake, SStatusRequest,
};
use pumpkin_util::text::{TextComponent, color::NamedColor};
use pumpkin_world::CURRENT_MC_VERSION;
use tokio::{net::UdpSocket, time};
use tracing::{debug, error, info};

use crate::server::Server;

/// Seconds after which new challenge tokens are given out. The previous ones stay valid for
/// another window.
const TOKEN_WINDOW: u64 = 30;
const MAX_DATAGRAM_SIZE: usize = 1024;

pub async fn start_query_handler(server: Arc<Server>, query_addr: SocketAddr) {
    let Ok(socket) = UdpSocket::bind(query_addr).await else {
        error!("Unable to bind query UDP socket");
        return;
    };
    QueryHandler::new(server, Arc::new(socket), query_addr)
        .run()
        .await;
}

/// The token that proves a client receives what is sent to the address it claims.
///
/// It is derived instead of stored, so a flood of spoofed handshakes has no table to fill.
fn challenge_token(key: &RandomState, client: SocketAddr, window: u64) -> i32 {
    let hash = key.hash_one((client.ip(), client.port(), window));
    // Clients expect a positive number.
    ((hash >> 33) as i32).max(1)
}

/// Answers query datagrams on a socket that another service may share.
pub struct QueryHandler {
    server: Arc<Server>,
    socket: Arc<UdpSocket>,
    /// The configured address, which full status responses report.
    pub address: SocketAddr,
    /// Random for each process, so clients cannot compute tokens.
    token_key: RandomState,
    started: Instant,
}

impl QueryHandler {
    pub fn new(server: Arc<Server>, socket: Arc<UdpSocket>, address: SocketAddr) -> Self {
        if let Ok(local_addr) = socket.local_addr() {
            info!(
                "Server query running on port {}",
                TextComponent::text(format!("{}", local_addr.port()))
                    .color_named(NamedColor::DarkBlue)
                    .to_pretty_console()
            );
        }

        Self {
            server,
            socket,
            address,
            token_key: RandomState::new(),
            started: Instant::now(),
        }
    }

    async fn run(self) {
        let mut buf = vec![0; MAX_DATAGRAM_SIZE];
        loop {
            tokio::select! {
                received = self.socket.recv_from(&mut buf) => match received {
                    Ok((length, from)) => self.handle(buf[..length].to_vec(), from).await,
                    // Windows reports that an earlier send reached a closed port.
                    Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
                    Err(error) => {
                        debug!("Failed to receive a query: {error}");
                        time::sleep(Duration::from_millis(50)).await;
                    }
                },
                () = self.server.stop_token.cancelled() => break,
            }
        }
    }

    /// Answers one datagram without waiting, so it can run on the loop that receives them.
    pub async fn handle(&self, datagram: Vec<u8>, from: SocketAddr) {
        if let Err(err) = handle_packet(self, datagram, from).await {
            error!("Interior 0 bytes found! Cannot encode query response! {err}");
        }
    }

    fn token_window(&self) -> u64 {
        self.started.elapsed().as_secs() / TOKEN_WINDOW
    }

    fn new_token(&self, client: SocketAddr) -> i32 {
        challenge_token(&self.token_key, client, self.token_window())
    }

    fn is_valid_token(&self, client: SocketAddr, token: i32) -> bool {
        let window = self.token_window();
        [window, window.saturating_sub(1)]
            .into_iter()
            .any(|window| challenge_token(&self.token_key, client, window) == token)
    }

    /// Drops the answer when the socket is busy: the client asks again, and waiting would hold up
    /// everything else that arrives on it.
    fn answer(&self, response: Option<Vec<u8>>, client: SocketAddr) {
        if let Some(response) = response {
            let _ = self.socket.try_send_to(&response, client);
        }
    }
}

// Errors of packets that don't meet the format aren't returned since we won't handle them anyway
// The only errors that are thrown are because of a null terminator in a CString
// since those errors need to be corrected by server owner
async fn handle_packet(
    handler: &QueryHandler,
    buf: Vec<u8>,
    addr: SocketAddr,
) -> Result<(), NulError> {
    let server = &handler.server;
    let bound_addr = handler.address;
    if let Ok(mut raw_packet) = RawQueryPacket::decode(buf).await {
        match raw_packet.packet_type {
            PacketType::Handshake => {
                if let Ok(packet) = SHandshake::decode(&mut raw_packet).await {
                    let response = CHandshake {
                        session_id: packet.session_id,
                        challenge_token: handler.new_token(addr),
                    };
                    handler.answer(response.encode(), addr);
                }
            }
            PacketType::Status => {
                if let Ok(packet) = SStatusRequest::decode(&mut raw_packet).await
                    && handler.is_valid_token(addr, packet.challenge_token)
                {
                    if packet.is_full_request {
                        // Get 4 players
                        let mut players: Vec<CString> = Vec::new();
                        for world in server.worlds.load().iter() {
                            let mut world_players = world
                                .players
                                .load()
                                // Although there is no documented limit, we will limit to 4 players
                                .iter()
                                .take(4 - players.len())
                                .filter_map(|player| {
                                    CString::new(player.gameprofile.name.as_str()).ok()
                                })
                                .collect::<Vec<_>>();

                            players.append(&mut world_players); // Append players from this world

                            if players.len() >= 4 {
                                break; // Stop if we've collected 4 players
                            }
                        }

                        let plugins = server
                            .plugin_manager
                            .active_plugins()
                            .into_iter()
                            .map(|meta| meta.name)
                            .reduce(|acc, name| format!("{acc}, {name}"))
                            .unwrap_or_default();

                        let response = CFullStatus {
                            session_id: packet.session_id,
                            hostname: CString::new(
                                TextComponent::from_mini_message(
                                    &server.advanced_config.networking.java.motd,
                                )
                                .get_text(),
                            )?,
                            version: CString::new(CURRENT_MC_VERSION)?,
                            plugins: CString::new(plugins)?,
                            map: CString::new(
                                server
                                    .worlds
                                    .load()
                                    .first()
                                    .map_or("world", |w| w.get_world_name()),
                            )?,
                            num_players: server.get_player_count(),
                            max_players: server.advanced_config.networking.java.max_players
                                as usize,
                            host_port: bound_addr.port(),
                            host_ip: CString::new(bound_addr.ip().to_string())?,
                            players,
                        };
                        handler.answer(response.encode(), addr);
                    } else {
                        let response = CBasicStatus {
                            session_id: packet.session_id,
                            motd: CString::new(
                                TextComponent::from_mini_message(
                                    &server.advanced_config.networking.java.motd,
                                )
                                .get_text(),
                            )?,
                            map: CString::new(
                                server
                                    .worlds
                                    .load()
                                    .first()
                                    .map_or("world", |w| w.get_world_name()),
                            )?,
                            num_players: server.get_player_count(),
                            max_players: server.advanced_config.networking.java.max_players
                                as usize,
                            host_port: bound_addr.port(),
                            host_ip: CString::new(bound_addr.ip().to_string())?,
                        };
                        handler.answer(response.encode(), addr);
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_token_is_bound_to_the_address_and_time() {
        let key = RandomState::new();
        let client = SocketAddr::from(([203, 0, 113, 7], 5000));
        let token = challenge_token(&key, client, 1);
        assert!(token > 0);
        assert_eq!(token, challenge_token(&key, client, 1));
        assert_ne!(token, challenge_token(&key, client, 2));
        let other_port = SocketAddr::from(([203, 0, 113, 7], 5001));
        assert_ne!(token, challenge_token(&key, other_port, 1));
    }
}
