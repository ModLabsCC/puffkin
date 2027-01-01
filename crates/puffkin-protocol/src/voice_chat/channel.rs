//! Messages exchanged over Java plugin channels.

use uuid::Uuid;

use super::{GroupType, datagram::Secret};
use crate::{
    ReadingError,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, WritingError},
};

const REQUEST_SECRET: &str = "voicechat:request_secret";
const UPDATE_STATE: &str = "voicechat:update_state";
const CREATE_GROUP: &str = "voicechat:create_group";
const JOIN_GROUP: &str = "voicechat:set_group";
const LEAVE_GROUP: &str = "voicechat:leave_group";

/// Channels the server listens on.
pub const SERVERBOUND_CHANNELS: [&str; 5] = [
    REQUEST_SECRET,
    UPDATE_STATE,
    CREATE_GROUP,
    JOIN_GROUP,
    LEAVE_GROUP,
];

/// Longest group name, and longest password of a new group.
const MAX_GROUP_TEXT_LENGTH: usize = 24;
const MAX_JOIN_PASSWORD_LENGTH: usize = 512;

#[derive(Debug, PartialEq, Eq)]
pub enum ServerboundMessage {
    RequestSecret {
        compatibility_version: i32,
    },
    UpdateState {
        disabled: bool,
    },
    CreateGroup {
        name: String,
        password: Option<String>,
        group_type: GroupType,
    },
    JoinGroup {
        group: Uuid,
        password: Option<String>,
    },
    LeaveGroup,
}

impl ServerboundMessage {
    /// Reads a message, or returns `None` for a channel that is not used by voice chat.
    #[must_use]
    pub fn read(channel: &str, data: &[u8]) -> Option<Result<Self, ReadingError>> {
        let read = match channel {
            REQUEST_SECRET => Self::read_request_secret,
            UPDATE_STATE => Self::read_update_state,
            CREATE_GROUP => Self::read_create_group,
            JOIN_GROUP => Self::read_join_group,
            LEAVE_GROUP => |_: &[u8]| Ok(Self::LeaveGroup),
            _ => return None,
        };
        Some(read(data))
    }

    fn read_request_secret(mut data: &[u8]) -> Result<Self, ReadingError> {
        Ok(Self::RequestSecret {
            compatibility_version: data.get_i32()?,
        })
    }

    fn read_update_state(mut data: &[u8]) -> Result<Self, ReadingError> {
        Ok(Self::UpdateState {
            disabled: data.get_bool()?,
        })
    }

    fn read_create_group(mut data: &[u8]) -> Result<Self, ReadingError> {
        Ok(Self::CreateGroup {
            name: data
                .get_str_bounded_borrowed(MAX_GROUP_TEXT_LENGTH)?
                .to_string(),
            password: read_password(&mut data, MAX_GROUP_TEXT_LENGTH)?,
            group_type: GroupType::from_id(data.get_i16()?),
        })
    }

    fn read_join_group(mut data: &[u8]) -> Result<Self, ReadingError> {
        Ok(Self::JoinGroup {
            group: data.get_uuid()?,
            password: read_password(&mut data, MAX_JOIN_PASSWORD_LENGTH)?,
        })
    }
}

fn read_password(data: &mut &[u8], bound: usize) -> Result<Option<String>, ReadingError> {
    data.get_option(|data| data.get_str_bounded_borrowed(bound).map(str::to_string))
}

/// What other players see about a player's voice chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerState {
    pub id: Uuid,
    pub name: String,
    /// Whether the player turned voice chat off.
    pub disabled: bool,
    /// Whether the player has no voice connection.
    pub disconnected: bool,
    pub group: Option<Uuid>,
}

impl PlayerState {
    fn write(&self, buffer: &mut Vec<u8>) -> Result<(), WritingError> {
        buffer.write_bool(self.disabled)?;
        buffer.write_bool(self.disconnected)?;
        buffer.write_uuid(&self.id)?;
        buffer.write_string(&self.name)?;
        buffer.write_option(&self.group, NetworkWriteExt::write_uuid)
    }
}

/// Everything a client needs to open its voice connection.
pub struct SecretMessage<'a> {
    pub secret: &'a Secret,
    pub port: u16,
    pub player: Uuid,
    /// Opus encoder preset: 0 for voice, 1 for audio, 2 for low delay.
    pub codec: u8,
    /// Largest audio packet the client sends, in bytes.
    pub mtu_size: u16,
    pub max_distance: f64,
    pub keep_alive_ms: i32,
    pub groups: bool,
    /// Empty to use the address the client joined with.
    pub public_address: &'a str,
    pub allow_recording: bool,
}

pub enum ClientboundMessage<'a> {
    Secret(SecretMessage<'a>),
    State(&'a PlayerState),
    States(&'a [PlayerState]),
    RemoveState(Uuid),
    AddGroup {
        id: Uuid,
        name: &'a str,
        has_password: bool,
        /// Whether the mod leaves it out of the groups that a player can join.
        is_hidden: bool,
        group_type: GroupType,
    },
    RemoveGroup(Uuid),
    JoinedGroup {
        group: Option<Uuid>,
        wrong_password: bool,
    },
}

impl ClientboundMessage<'_> {
    #[must_use]
    pub const fn channel(&self) -> &'static str {
        match self {
            Self::Secret(_) => "voicechat:secret",
            Self::State(_) => "voicechat:state",
            Self::States(_) => "voicechat:states",
            Self::RemoveState(_) => "voicechat:remove_state",
            Self::AddGroup { .. } => "voicechat:add_group",
            Self::RemoveGroup(_) => "voicechat:remove_group",
            Self::JoinedGroup { .. } => "voicechat:joined_group",
        }
    }

    pub fn write(&self) -> Result<Vec<u8>, WritingError> {
        let mut data = Vec::new();
        let buffer = &mut data;
        match self {
            Self::Secret(message) => {
                buffer.write_slice(message.secret.as_bytes())?;
                buffer.write_i32(i32::from(message.port))?;
                buffer.write_uuid(&message.player)?;
                buffer.write_u8(message.codec)?;
                buffer.write_i32(i32::from(message.mtu_size))?;
                buffer.write_f64(message.max_distance)?;
                buffer.write_i32(message.keep_alive_ms)?;
                buffer.write_bool(message.groups)?;
                buffer.write_string(message.public_address)?;
                buffer.write_bool(message.allow_recording)?;
            }
            Self::State(state) => state.write(buffer)?,
            Self::States(states) => {
                buffer.write_i32(states.len() as i32)?;
                for state in *states {
                    state.write(buffer)?;
                }
            }
            Self::RemoveState(id) | Self::RemoveGroup(id) => buffer.write_uuid(id)?,
            Self::AddGroup {
                id,
                name,
                has_password,
                is_hidden,
                group_type,
            } => {
                buffer.write_uuid(id)?;
                buffer.write_string(name)?;
                buffer.write_bool(*has_password)?;
                // Not persistent, which only the mod's Java API can create.
                buffer.write_bool(false)?;
                buffer.write_bool(*is_hidden)?;
                buffer.write_i16(group_type.id())?;
            }
            Self::JoinedGroup {
                group,
                wrong_password,
            } => {
                buffer.write_option(group, NetworkWriteExt::write_uuid)?;
                buffer.write_bool(*wrong_password)?;
            }
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: Uuid = Uuid::from_bytes([0x11; 16]);
    const GROUP: Uuid = Uuid::from_bytes([0x22; 16]);

    #[test]
    fn secret_message_has_the_2_6_layout() {
        let secret = Secret::from_bytes([0x33; 16]).unwrap();
        let bytes = ClientboundMessage::Secret(SecretMessage {
            secret: &secret,
            port: 25565,
            player: PLAYER,
            codec: 2,
            mtu_size: 1000,
            max_distance: 48.0,
            keep_alive_ms: 1000,
            groups: true,
            public_address: "",
            allow_recording: true,
        })
        .write()
        .unwrap();

        let mut expected = vec![0x33; 16];
        expected.extend([0x00, 0x00, 0x63, 0xDD]);
        expected.extend([0x11; 16]);
        expected.push(2);
        expected.extend([0x00, 0x00, 0x03, 0xE8]);
        expected.extend([0x40, 0x48, 0, 0, 0, 0, 0, 0]);
        expected.extend([0x00, 0x00, 0x03, 0xE8]);
        expected.extend([1, 0, 1]);
        assert_eq!(bytes, expected);
    }

    #[test]
    fn states_and_groups_match_known_bytes() {
        let states = [PlayerState {
            id: PLAYER,
            name: "Bo".to_string(),
            disabled: false,
            disconnected: true,
            group: None,
        }];
        let mut expected = vec![0, 0, 0, 1, 0, 1];
        expected.extend([0x11; 16]);
        expected.extend([2, b'B', b'o', 0]);
        assert_eq!(
            ClientboundMessage::States(&states).write().unwrap(),
            expected
        );

        let group = ClientboundMessage::AddGroup {
            id: GROUP,
            name: "Hi",
            has_password: true,
            is_hidden: true,
            group_type: GroupType::Open,
        };
        let mut expected = vec![0x22; 16];
        expected.extend([2, b'H', b'i', 1, 0, 1, 0, 1]);
        assert_eq!(group.write().unwrap(), expected);
    }

    fn read(channel: &str, data: &[u8]) -> Result<ServerboundMessage, ReadingError> {
        ServerboundMessage::read(channel, data).unwrap()
    }

    #[test]
    fn reads_every_serverbound_channel() {
        assert_eq!(
            read("voicechat:request_secret", &[0, 0, 0, 20]).unwrap(),
            ServerboundMessage::RequestSecret {
                compatibility_version: 20
            }
        );
        assert_eq!(
            read("voicechat:update_state", &[1]).unwrap(),
            ServerboundMessage::UpdateState { disabled: true }
        );
        assert_eq!(
            read(
                "voicechat:create_group",
                &[2, b'H', b'i', 1, 2, b'p', b'w', 0, 2]
            )
            .unwrap(),
            ServerboundMessage::CreateGroup {
                name: "Hi".to_string(),
                password: Some("pw".to_string()),
                group_type: GroupType::Isolated,
            }
        );
        let mut join = vec![0x22; 16];
        join.push(0);
        assert_eq!(
            read("voicechat:set_group", &join).unwrap(),
            ServerboundMessage::JoinGroup {
                group: GROUP,
                password: None
            }
        );
        assert_eq!(
            read("voicechat:leave_group", &[]).unwrap(),
            ServerboundMessage::LeaveGroup
        );
        assert!(ServerboundMessage::read("minecraft:brand", &[]).is_none());
    }

    #[test]
    fn rejects_truncated_and_oversized_groups() {
        let valid = [2, b'H', b'i', 1, 2, b'p', b'w', 0, 2];
        for length in 0..valid.len() {
            assert!(
                read("voicechat:create_group", &valid[..length]).is_err(),
                "{length} bytes"
            );
        }

        let mut long_name = vec![25];
        long_name.extend([b'a'; 25]);
        long_name.extend([0, 0, 0]);
        assert!(read("voicechat:create_group", &long_name).is_err());
    }
}
