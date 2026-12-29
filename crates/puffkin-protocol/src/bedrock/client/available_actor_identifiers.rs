use std::io::{Error, Write};

use puffkin_macros::packet;
use puffkin_nbt::Nbt;

use crate::serial::PacketWrite;

/// Tells the client which actors there are (protocol 2259).
#[packet(119)]
pub struct CAvailableActorIdentifiers {
    /// A list `idlist` with the `id`, `rid`, `bid`, `hasspawnegg` and `summonable` of each.
    pub identifiers: Nbt,
}

impl PacketWrite for CAvailableActorIdentifiers {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.identifiers.clone().write_to_writer_bedrock(writer)
    }
}
