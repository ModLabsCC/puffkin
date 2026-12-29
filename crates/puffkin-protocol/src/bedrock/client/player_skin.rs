use std::io::{Error, Write};

use puffkin_macros::packet;
use uuid::Uuid;

use super::player_list::Skin;
use crate::serial::PacketWrite;

/// Changes the skin of a player who is in the player list of the client.
#[packet(93)]
pub struct CPlayerSkin<'a> {
    pub uuid: Uuid,
    pub skin: &'a Skin,
}

impl PacketWrite for CPlayerSkin<'_> {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.uuid.write(writer)?;
        self.skin.write(writer)?;
        // The localized names of the new and the old skin, which clients ignore.
        "".write(writer)?;
        "".write(writer)
    }
}
