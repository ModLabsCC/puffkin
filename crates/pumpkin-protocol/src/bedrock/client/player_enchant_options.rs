use std::io::{Error, Write};

use pumpkin_macros::packet;

use crate::{codec::var_uint::VarUInt, serial::PacketWrite};

/// Sent by the server to show the options of the open enchanting table.
#[packet(146)]
pub struct CPlayerEnchantOptions {
    /// The selectable options. An empty list clears the table.
    pub options: Vec<BedrockEnchantOption>,
}

/// One option of an enchanting table.
pub struct BedrockEnchantOption {
    /// Experience levels needed to select the option.
    pub cost: u8,
    /// Position of the option in the table.
    pub slot: i32,
    /// Bedrock id of the enchantment shown as a hint.
    pub enchantment_id: u8,
    /// Level of the enchantment shown as a hint.
    pub enchantment_level: u8,
    /// Text shown in the enchanting table alphabet.
    pub name: String,
    /// Recipe network id the client sends back when it selects the option.
    pub network_id: u32,
}

impl PacketWrite for BedrockEnchantOption {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.cost.write(writer)?;
        self.slot.write(writer)?;
        // Enchantments that work when equipped, when held and on the item itself.
        VarUInt(1).write(writer)?;
        self.enchantment_id.write(writer)?;
        self.enchantment_level.write(writer)?;
        VarUInt(0).write(writer)?;
        VarUInt(0).write(writer)?;
        self.name.write(writer)?;
        VarUInt(self.network_id).write(writer)
    }
}

impl PacketWrite for CPlayerEnchantOptions {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        VarUInt(self.options.len() as u32).write(writer)?;
        self.options.write(writer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_option_fields_in_order() {
        let packet = CPlayerEnchantOptions {
            options: vec![BedrockEnchantOption {
                cost: 12,
                slot: 1,
                enchantment_id: 2,
                enchantment_level: 3,
                name: "ab".to_string(),
                network_id: 200,
            }],
        };
        let mut bytes = Vec::new();
        packet.write(&mut bytes).unwrap();
        assert_eq!(
            bytes,
            [1, 12, 1, 0, 0, 0, 1, 2, 3, 0, 0, 2, b'a', b'b', 0xC8, 0x01]
        );
    }
}
