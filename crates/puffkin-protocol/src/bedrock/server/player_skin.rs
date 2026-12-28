use std::io::{Error, Read};

use puffkin_macros::packet;
use uuid::Uuid;

use crate::{bedrock::client::player_list::Skin, serial::PacketRead};

/// Sent when a player picks another skin in the dressing room while playing.
#[packet(93)]
pub struct SPlayerSkin {
    pub uuid: Uuid,
    /// Without its `PlayFab` ID, which only the login has.
    pub skin: Skin,
    pub new_skin_name: String,
    pub old_skin_name: String,
}

impl PacketRead for SPlayerSkin {
    fn read<R: Read>(reader: &mut R) -> Result<Self, Error> {
        Ok(Self {
            uuid: Uuid::read(reader)?,
            skin: Skin::read(reader)?,
            new_skin_name: String::read(reader)?,
            old_skin_name: String::read(reader)?,
        })
    }
}
