//! The versions of Axiom's protocol and how they turn the mod on.

use puffkin_data::{Block, BlockStateId, packet::CURRENT_MC_VERSION};
use puffkin_datafix::{
    CURRENT_DATA_VERSION, DataFixType,
    client::{MINIMUM_CLIENT_DATA_VERSION, from_client, to_client},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::{
    VarInt,
    ser::{NetworkWriteExt, WritingError},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::{blueprint, tunnel::PART_SIZE};

/// `AxiomConstants.API_VERSION` in the plugin. Only packets that changed are listed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protocol {
    /// Axiom 1.2.4 to 1.3.2
    V5 = 5,
    /// Axiom 1.4, which places several blocks at once.
    V6,
    /// Axiom 1.5 to 3.2, with chunk requests, restrictions, blueprints and entities.
    V7,
    /// Axiom 4, with annotations.
    V8,
    /// Axiom 5, with permissions and a budget of chunk sections.
    V9,
    /// Axiom 6. The server starts the handshake, and large packets arrive in parts.
    V10,
}

/// `SharedConstants.WORLD_VERSION` of 1.20.2.
const DATA_VERSION_1_20_2: i32 = 3578;

/// The versions that decide what the packets of a client look like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientVersion {
    pub protocol: Protocol,
    pub minecraft: JavaMinecraftVersion,
    /// How the client stores block entities, entities and items.
    data: i32,
    pub blueprints: blueprint::Layout,
}

impl ClientVersion {
    /// Clients before protocol 7 don't send a data version. `knows_entity_data` is false for
    /// Axiom 4.0 and 4.1, which have the protocol version of 4.2.
    pub fn new(
        protocol: Protocol,
        minecraft: JavaMinecraftVersion,
        data: Option<i32>,
        knows_entity_data: bool,
    ) -> Self {
        let data = data.unwrap_or_else(|| {
            if minecraft >= CURRENT_MC_VERSION {
                CURRENT_DATA_VERSION
            } else if minecraft >= JavaMinecraftVersion::V_1_20_2 {
                DATA_VERSION_1_20_2 // No later version has a protocol before 7
            } else {
                MINIMUM_CLIENT_DATA_VERSION
            }
        });
        Self {
            protocol,
            minecraft,
            data: data.clamp(MINIMUM_CLIENT_DATA_VERSION, CURRENT_DATA_VERSION),
            blueprints: match protocol {
                Protocol::V9 | Protocol::V10 => blueprint::Layout::Versioned,
                Protocol::V8 if knows_entity_data => blueprint::Layout::Entities,
                _ => blueprint::Layout::Blocks,
            },
        }
    }

    /// Whether the client stores data like the server.
    pub const fn has_current_data(self) -> bool {
        self.data == CURRENT_DATA_VERSION
    }

    /// Changes data of the server to how the client stores it.
    pub fn downgrade(self, fix_type: DataFixType, nbt: &mut NbtCompound) {
        to_client(fix_type, nbt, self.data);
    }

    /// Changes data of the client to how the server stores it.
    pub fn upgrade(self, fix_type: DataFixType, nbt: &mut NbtCompound) {
        from_client(fix_type, nbt, self.data);
    }

    /// What turns the mod on. Blocks with custom data and blocks that ignore rotation are always
    /// empty lists, because only plugins can add them.
    pub fn write_enable(
        self,
        data: &mut Vec<u8>,
        max_packet_size: u32,
        channels: &[&str],
    ) -> Result<(), WritingError> {
        let protocol = self.protocol;
        data.write_bool(true)?;
        if protocol == Protocol::V10 {
            data.write_u8(SERVER_CONFIG_VERSION)?;
            data.write_var_int(&VarInt(blueprint::VERSION))?;
            data.write_i32_be(PART_SIZE as i32)?;
            data.write_i32_be(max_packet_size as i32)?;
            data.write_var_int(&VarInt(0))?;
            data.write_var_int(&VarInt(0))?;
            data.write_var_int(&VarInt(channels.len() as i32))?;
            return channels
                .iter()
                .try_for_each(|channel| data.write_string(channel));
        }
        if protocol == Protocol::V5 {
            data.write_u8(SERVER_CONFIG_VERSION)?;
        }
        data.write_i32_be(max_packet_size.min(MAX_WHOLE_PACKET_SIZE) as i32)?;
        if protocol == Protocol::V9 {
            data.write_var_int(&VarInt(blueprint::VERSION))?;
        } else {
            data.write_bool(false)?; // Where the blocks of an edit come from
            data.write_bool(false)?; // The settings of that
            data.write_var_int(&VarInt(MAX_REACH))?;
            data.write_var_int(&VarInt(MAX_VIEWS))?;
            data.write_bool(true)?; // Views can be changed
        }
        // Axiom 4.0 reads one of these and 4.1 two, but both do without. More would disconnect them.
        if self.blueprints != blueprint::Layout::Blocks {
            data.write_var_int(&VarInt(0))?;
            data.write_var_int(&VarInt(0))?;
        }
        if self.blueprints == blueprint::Layout::Entities {
            data.write_var_int(&VarInt(OLDER_BLUEPRINT_VERSION))?;
        }
        Ok(())
    }
}

/// The client compares it with its own.
const SERVER_CONFIG_VERSION: u8 = 0;

/// The longest packet that clients without parts are told to send.
const MAX_WHOLE_PACKET_SIZE: u32 = 0x10_0000;

/// `HelloPacketListener`: how far players reach and how many views they can have.
const MAX_REACH: i32 = 5;
const MAX_VIEWS: i32 = 16;

/// The blueprints of Axiom 4.2 to 4.9, see [`blueprint::VERSION`].
const OLDER_BLUEPRINT_VERSION: i32 = 1;

impl Protocol {
    const EVERY: [Self; 6] = [Self::V5, Self::V6, Self::V7, Self::V8, Self::V9, Self::V10];
    pub const OLDEST: Self = Self::V5;
    pub const CURRENT: Self = Self::V10;

    pub fn from_api_version(version: i32) -> Option<Self> {
        Self::EVERY
            .into_iter()
            .find(|protocol| *protocol as i32 == version)
    }

    /// The block that stands for one that is left alone.
    pub const fn empty_block(self) -> BlockStateId {
        match self {
            Self::V5 | Self::V6 | Self::V7 | Self::V8 => Block::STRUCTURE_VOID.default_state.id,
            Self::V9 | Self::V10 => Block::VOID_AIR.default_state.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes of the plugin's `HelloPacketListener` for each version.
    #[test]
    fn every_version_gets_its_own_enable_packet() {
        let size = [0, 0x10, 0, 0];
        let views = [0, 0, 5, 16, 1];
        let expected: [(Protocol, bool, Vec<u8>); 7] = [
            (Protocol::V5, false, [&[1, 0], &size[..], &views].concat()),
            (Protocol::V6, false, [&[1], &size[..], &views].concat()),
            (Protocol::V7, false, [&[1], &size[..], &views].concat()),
            (Protocol::V8, false, [&[1], &size[..], &views].concat()),
            (
                Protocol::V8,
                true,
                [&[1], &size[..], &views, &[0, 0, 1]].concat(),
            ),
            (Protocol::V9, true, [&[1], &size[..], &[2, 0, 0]].concat()),
            (
                Protocol::V10,
                true,
                [
                    &[1, 0, 2],
                    &(PART_SIZE as i32).to_be_bytes()[..],
                    &[0, 0x20, 0, 0, 0, 0, 1, 1, b'a'],
                ]
                .concat(),
            ),
        ];
        for (protocol, knows_entity_data, expected) in expected {
            let client = ClientVersion::new(protocol, CURRENT_MC_VERSION, None, knows_entity_data);
            let mut data = Vec::new();
            client.write_enable(&mut data, 0x20_0000, &["a"]).unwrap();
            assert_eq!(data, expected, "{protocol:?}");
        }
    }

    #[test]
    fn unknown_versions_are_not_guessed() {
        assert_eq!(Protocol::from_api_version(4), None);
        assert_eq!(Protocol::from_api_version(5), Some(Protocol::V5));
        assert_eq!(Protocol::from_api_version(10), Some(Protocol::V10));
        assert_eq!(Protocol::from_api_version(11), None);
    }
}
