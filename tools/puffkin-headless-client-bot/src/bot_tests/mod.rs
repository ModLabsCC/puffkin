mod attack_event;
mod embedded_stop;
mod login_and_movement;
mod passenger_chunk_view;
mod peaceful_despawn;
mod seamless_transfer;
mod status_ping;
pub mod voice_chat;
mod world_border;

use std::{net::SocketAddr, sync::Arc};

use puffkin_core::{entity::EntityBase, server::Server};

pub async fn run_bot_tests(
    server: &Arc<Server>,
    addr: SocketAddr,
    voice_relay: &voice_chat::VoiceRelay,
    summary_lines: &mut Vec<String>,
) -> Result<(), String> {
    status_ping::run_bot_status_ping_test(addr, summary_lines).await?;

    let (mut bot1, bot2) =
        login_and_movement::run_login_and_movement_tests(server, addr, summary_lines).await?;

    // Use this isolated server to control the clock and difficulty without affecting
    // other GameTests sharing a world.
    let player = server
        .get_player_by_name(&bot1.name)
        .ok_or("Missing despawn test player")?;
    let chunk = player.get_entity().chunk_pos.load();
    // The bot's movement can finish before the fixture chunk loads, and mobs only tick in loaded chunks.
    player.world().level.get_or_fetch_chunk(chunk, |_| ()).await;
    peaceful_despawn::run_peaceful_despawn_test(server, &bot1, summary_lines)?;
    peaceful_despawn::run_mid_tick_difficulty_test(server, &bot1, summary_lines)?;

    attack_event::run_attack_event_test(server, &mut bot1, summary_lines).await?;
    world_border::run_world_border_test(server, &mut bot1, summary_lines).await?;

    drop(bot1);
    drop(bot2);

    passenger_chunk_view::run_passenger_chunk_view_test(server, addr, summary_lines).await?;

    voice_chat::run_voice_chat_test(server, addr, voice_relay, summary_lines).await?;

    seamless_transfer::run_seamless_transfer_test(summary_lines).await?;
    #[cfg(target_os = "linux")]
    seamless_transfer::run_same_machine_transfer_test(summary_lines).await?;
    seamless_transfer::run_proxy_switch_test(summary_lines).await?;

    embedded_stop::run_embedded_stop_test(summary_lines).await?;

    Ok(())
}
