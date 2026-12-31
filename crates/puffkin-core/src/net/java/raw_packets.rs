//! What raw packets of plugins leave on a client.
//!
//! A player only stays in the game on the way to another server or process if this one can remove
//! everything that the next one does not know of.

use std::collections::HashSet;

use puffkin_data::packet::{PacketId, clientbound::play as packets};
use puffkin_java_multiversion::listed_players;
use puffkin_protocol::{
    java::client::play::GameEvent,
    ser::{NetworkReadExt, ReadingError},
};
use uuid::Uuid;

const WEATHER: [u8; 4] = [
    GameEvent::BeginRaining as u8,
    GameEvent::EndRaining as u8,
    GameEvent::RainLevelChange as u8,
    GameEvent::ThunderLevelChange as u8,
];

/// What a client may still show because of raw packets. The server sends or removes everything
/// else for every player who arrives.
#[derive(Default)]
pub struct RawTraces {
    /// Whether there was a packet that can have left anything.
    pub unknown: bool,
    pub bossbars: HashSet<Uuid>,
    pub waypoints: HashSet<Uuid>,
    /// Those in the tab list.
    pub players: HashSet<Uuid>,
}

impl RawTraces {
    /// `own_id` is the UUID of the client's player.
    pub fn observe(&mut self, own_id: Uuid, packet_id: i32, payload: &[u8]) {
        if !self.unknown {
            let is_known = self.follow(own_id, PacketId(packet_id), payload);
            self.unknown = !is_known.unwrap_or(false);
        }
    }

    /// Whether everything that the packet leaves is known.
    fn follow(
        &mut self,
        own_id: Uuid,
        id: PacketId,
        mut payload: &[u8],
    ) -> Result<bool, ReadingError> {
        match id {
            // Over by themselves
            packets::CLEAR_TITLES
            | packets::DISGUISED_CHAT
            | packets::LEVEL_EVENT
            | packets::LEVEL_PARTICLES
            | packets::SET_ACTION_BAR_TEXT
            | packets::SET_SUBTITLE_TEXT
            | packets::SET_TITLES_ANIMATION
            | packets::SET_TITLE_TEXT
            | packets::SOUND
            | packets::SOUND_ENTITY
            | packets::STOP_SOUND
            | packets::SYSTEM_CHAT
            // Gone with the chunks
            | packets::BLOCK_DESTRUCTION
            | packets::BLOCK_ENTITY_DATA
            | packets::BLOCK_EVENT
            | packets::BLOCK_UPDATE
            | packets::CHUNKS_BIOMES
            | packets::SECTION_BLOCKS_UPDATE
            // Part of every cleanup or arrival
            | packets::CLEAR_DIALOG
            | packets::SET_TIME
            | packets::SHOW_DIALOG
            | packets::TAB_LIST
            | packets::UPDATE_ADVANCEMENTS => {}
            packets::GAME_EVENT => return Ok(WEATHER.contains(&payload.get_u8()?)),
            packets::BOSS_EVENT => {
                let bossbar = payload.get_uuid()?;
                match payload.get_var_int()?.0 {
                    0 => self.bossbars.insert(bossbar),
                    1 => self.bossbars.remove(&bossbar),
                    _ => true,
                };
            }
            packets::WAYPOINT => {
                let operation = payload.get_var_int()?.0;
                let has_uuid = payload.get_bool()?;
                if !has_uuid {
                    return Ok(false);
                }
                let waypoint = payload.get_uuid()?;
                match operation {
                    0 => self.waypoints.insert(waypoint),
                    1 => self.waypoints.remove(&waypoint),
                    _ => true,
                };
            }
            packets::PLAYER_INFO_UPDATE => match listed_players(payload) {
                Some(players) => self.players.extend(players),
                None => return Ok(false),
            },
            packets::PLAYER_INFO_REMOVE => {
                for player in payload.get_list(NetworkReadExt::get_uuid)? {
                    // The next entry can have another skin, and clients keep the first one they get
                    if player == own_id {
                        return Ok(false);
                    }
                    self.players.remove(&player);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use puffkin_protocol::{
        ClientPacket,
        java::client::play::{
            BosseventAction, CBossEvent, CGameEvent, CRemovePlayerInfo, CTitleText,
        },
        ser::WritingError,
    };
    use puffkin_util::text::TextComponent;

    use super::*;
    use crate::net::java::{JavaClient, split_packet};

    const OWN_ID: Uuid = Uuid::from_u128(2);

    fn observe<P: ClientPacket>(traces: &mut RawTraces, packet: &P) -> Result<(), WritingError> {
        let packet = JavaClient::encode_packet(packet)?;
        if let Some((id, payload)) = split_packet(&packet) {
            traces.observe(OWN_ID, id, &payload);
        }
        Ok(())
    }

    #[test]
    fn only_packets_that_can_leave_something_unknown_count() -> Result<(), WritingError> {
        let bossbar = Uuid::from_u128(1);
        let mut traces = RawTraces::default();
        observe(&mut traces, &CTitleText::new(&TextComponent::text("Hello")))?;
        observe(&mut traces, &CGameEvent::new(GameEvent::BeginRaining, 0.0))?;
        for action in [
            BosseventAction::Add {
                title: TextComponent::text("Wave 1"),
                health: 1.0,
                color: 0.into(),
                division: 0.into(),
                flags: 0,
            },
            BosseventAction::UpdateHealth(0.5),
        ] {
            observe(&mut traces, &CBossEvent::new(&bossbar, action))?;
            assert_eq!(traces.bossbars, HashSet::from([bossbar]));
        }
        observe(
            &mut traces,
            &CBossEvent::new(&bossbar, BosseventAction::Remove),
        )?;
        assert!(traces.bossbars.is_empty() && !traces.unknown);

        let gamemode = CGameEvent::new(GameEvent::ChangeGameMode, 3.0);
        observe(&mut traces, &gamemode)?;
        assert!(traces.unknown);

        let mut traces = RawTraces::default();
        observe(&mut traces, &CRemovePlayerInfo::new(&[bossbar]))?;
        assert!(!traces.unknown);
        observe(&mut traces, &CRemovePlayerInfo::new(&[OWN_ID]))?;
        assert!(traces.unknown);

        let mut traces = RawTraces::default();
        let part_of_a_uuid = [0; 3];
        traces.observe(OWN_ID, packets::BOSS_EVENT.0, &part_of_a_uuid);
        assert!(traces.unknown);
        Ok(())
    }
}
