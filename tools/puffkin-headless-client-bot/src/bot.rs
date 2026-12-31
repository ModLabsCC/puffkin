use std::{net::SocketAddr, time::Duration};

use bytes::Bytes;
use puffkin_core::net::java::{JavaReadHalf, JavaWriteHalf};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::{
    ClientPacket, ConnectionState, RawPacket, ServerPacket,
    codec::var_int::VarInt,
    java::{
        client::{
            config::{CFinishConfig, CKnownPacks},
            login::CLoginSuccess,
            play::{CChunkBatchEnd, CLogin, CPlayerPosition, CStartConfiguration},
        },
        packet_decoder::TCPNetworkDecoder,
        packet_encoder::TCPNetworkEncoder,
        server::{
            config::{SAcknowledgeFinishConfig, SClientInformationConfig, SKnownPacks},
            handshake::SHandShake,
            login::{SLoginAcknowledged, SLoginStart},
            play::{
                SChunkBatch, SConfigurationAcknowledged, SConfirmTeleport, SPlayerLoaded,
                SPlayerPosition,
            },
        },
    },
    packet::MultiVersionJavaPacket,
    ser::NetworkWriteExt,
};
use puffkin_util::math::vector3::Vector3;
use tokio::{
    io::{AsyncWrite, BufReader, BufWriter},
    net::TcpStream,
    time::timeout,
};
use uuid::Uuid;

pub const PACKET_TIMEOUT: Duration = Duration::from_secs(60);
pub const MAX_POLL_TICKS: usize = 500;
const DEFAULT_VIEW_DISTANCE: i8 = 4;
/// The rate the vanilla client asks for before it has measured its own.
const INITIAL_CHUNKS_PER_TICK: f32 = 9.0;

pub struct HeadlessBot {
    pub name: String,
    pub reader: TCPNetworkDecoder<BufReader<JavaReadHalf>>,
    pub writer: TCPNetworkEncoder<BufWriter<JavaWriteHalf>>,
    pub position: Vector3<f64>,
    pub yaw: f32,
    pub pitch: f32,
}

impl HeadlessBot {
    pub async fn send_packet<P: ClientPacket + MultiVersionJavaPacket>(
        &mut self,
        packet: &P,
    ) -> Result<(), String> {
        send_framed_packet(&mut self.writer, packet).await
    }

    pub async fn next_packet(&mut self) -> Result<RawPacket, String> {
        match timeout(PACKET_TIMEOUT, self.reader.get_raw_packet()).await {
            Ok(Ok(packet)) => Ok(packet),
            Ok(Err(err)) => Err(format!("Bot '{}' packet decode error: {err}", self.name)),
            Err(_) => Err(format!(
                "Bot '{}' timed out waiting for packet from server",
                self.name
            )),
        }
    }

    pub async fn connect_and_join(addr: SocketAddr, name: &str) -> Result<Self, String> {
        Self::connect_with_view_distance(addr, name, DEFAULT_VIEW_DISTANCE).await
    }

    pub async fn connect_with_view_distance(
        addr: SocketAddr,
        name: &str,
        view_distance: i8,
    ) -> Result<Self, String> {
        let stream = TcpStream::connect(addr)
            .await
            .map_err(|err| format!("Bot '{name}' failed to connect to {addr}: {err}"))?;
        let _ = stream.set_nodelay(true);
        let (read_half, write_half) = stream.into_split();
        Self::join_with_view_distance(
            Box::new(read_half),
            Box::new(write_half),
            addr.port(),
            name,
            view_distance,
        )
        .await
    }

    pub async fn join(
        read_half: JavaReadHalf,
        write_half: JavaWriteHalf,
        port: u16,
        name: &str,
    ) -> Result<Self, String> {
        Self::join_with_view_distance(read_half, write_half, port, name, DEFAULT_VIEW_DISTANCE)
            .await
    }

    async fn join_with_view_distance(
        read_half: JavaReadHalf,
        write_half: JavaWriteHalf,
        port: u16,
        name: &str,
        view_distance: i8,
    ) -> Result<Self, String> {
        let mut bot = Self {
            name: name.to_string(),
            reader: TCPNetworkDecoder::new(BufReader::new(read_half)),
            writer: TCPNetworkEncoder::new(BufWriter::new(write_half)),
            position: Vector3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
        };

        // 1. Handshake -> Login
        bot.send_packet(&SHandShake {
            protocol_version: VarInt(CURRENT_MC_VERSION.protocol_version()),
            server_address: "127.0.0.1".into(),
            server_port: port,
            next_state: ConnectionState::Login,
        })
        .await?;

        bot.send_packet(&SLoginStart {
            name: name.into(),
            uuid: Uuid::new_v4(),
        })
        .await?;

        let login_success_id = CLoginSuccess::to_id(CURRENT_MC_VERSION);
        loop {
            let pkt = bot.next_packet().await?;
            if pkt.id == login_success_id {
                break;
            }
        }

        bot.send_packet(&SLoginAcknowledged).await?;

        // 2. Configuration state
        bot.send_packet(&SClientInformationConfig {
            locale: "en_us",
            view_distance,
            chat_mode: VarInt(0),
            chat_colors: true,
            skin_parts: 0x7F,
            main_hand: VarInt(1),
            text_filtering: false,
            server_listing: true,
        })
        .await?;
        bot.finish_configuration().await?;
        Ok(bot)
    }

    /// Goes through the configuration phase again when the server asks for it, and joins.
    pub async fn configure_again(&mut self) -> Result<(), String> {
        self.start_configuration().await?;
        self.finish_configuration().await
    }

    pub async fn start_configuration(&mut self) -> Result<(), String> {
        let start_configuration_id = CStartConfiguration::to_id(CURRENT_MC_VERSION);
        while self.next_packet().await?.id != start_configuration_id {}
        self.send_packet(&SConfigurationAcknowledged).await
    }

    /// The configuration phase, and the play phase until the player is in the world.
    async fn finish_configuration(&mut self) -> Result<(), String> {
        let bot = self;
        let known_packs_id = CKnownPacks::to_id(CURRENT_MC_VERSION);
        let finish_config_id = CFinishConfig::to_id(CURRENT_MC_VERSION);
        loop {
            let pkt = bot.next_packet().await?;
            if pkt.id == known_packs_id {
                bot.send_packet(&SKnownPacks {
                    known_packs: Vec::new(),
                })
                .await?;
            } else if pkt.id == finish_config_id {
                bot.send_packet(&SAcknowledgeFinishConfig).await?;
                break;
            }
        }

        // 3. Play state: wait for CLogin and initial CPlayerPosition synchronize packet
        let play_login_id = CLogin::to_id(CURRENT_MC_VERSION);
        let player_pos_id = CPlayerPosition::to_id(CURRENT_MC_VERSION);
        let chunk_batch_end_id = CChunkBatchEnd::to_id(CURRENT_MC_VERSION);
        let mut saw_play_login = false;
        let mut saw_initial_pos = false;

        while !(saw_play_login && saw_initial_pos) {
            let pkt = bot.next_packet().await?;
            if pkt.id == play_login_id {
                saw_play_login = true;
            } else if pkt.id == chunk_batch_end_id {
                // The server sends no more chunks until its first batch is acknowledged.
                bot.send_packet(&SChunkBatch {
                    chunks_per_tick: INITIAL_CHUNKS_PER_TICK,
                })
                .await?;
            } else if pkt.id == player_pos_id {
                let mut slice = &pkt.payload[..];
                let pos_pkt = CPlayerPosition::read(&mut slice, &CURRENT_MC_VERSION)
                    .map_err(|err| format!("Failed to read CPlayerPosition: {err}"))?;
                bot.position = pos_pkt.position;
                bot.yaw = pos_pkt.yaw;
                bot.pitch = pos_pkt.pitch;

                bot.send_packet(&SConfirmTeleport {
                    teleport_id: pos_pkt.teleport_id,
                    position: pos_pkt.position,
                    yaw: pos_pkt.yaw,
                    pitch: pos_pkt.pitch,
                })
                .await?;
                bot.send_packet(&SPlayerLoaded).await?;
                saw_initial_pos = true;
            }
        }

        Ok(())
    }

    pub async fn move_to(&mut self, position: Vector3<f64>, on_ground: bool) -> Result<(), String> {
        self.position = position;
        self.send_packet(&SPlayerPosition {
            position,
            collision: u8::from(on_ground),
        })
        .await
    }
}

pub async fn send_framed_packet<P: ClientPacket + MultiVersionJavaPacket, W: AsyncWrite + Unpin>(
    writer: &mut TCPNetworkEncoder<BufWriter<W>>,
    packet: &P,
) -> Result<(), String> {
    let packet_id = P::to_id(CURRENT_MC_VERSION);
    let mut buf = Vec::new();
    buf.write_var_int(&VarInt(packet_id))
        .map_err(|err| format!("Failed to write packet id {packet_id}: {err:?}"))?;
    packet
        .write_packet_data(&mut buf, &CURRENT_MC_VERSION)
        .map_err(|err| format!("Failed to serialize packet {packet_id}: {err:?}"))?;
    writer
        .write_packet(Bytes::from(buf))
        .await
        .map_err(|err| format!("Failed to write packet to socket: {err}"))?;
    writer
        .flush()
        .await
        .map_err(|err| format!("Failed to flush socket: {err}"))
}
