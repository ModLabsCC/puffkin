use puffkin_data::packet::clientbound::play::SET_SCORE;
use puffkin_util::text::TextComponent;

use puffkin_macros::java_packet;

use crate::{
    ClientPacket, NumberFormat, VarInt,
    ser::{NetworkWriteExt, WritingError},
};

/// Sent by the server to create or update a score for an entity on a specific objective.
///
/// This packet is the primary way to manage scoreboard data. In the latest protocol,
/// it also supports optional custom formatting for how the numeric score is displayed.
#[java_packet(SET_SCORE)]
pub struct CUpdateScore {
    /// The name of the entity whose score is being updated (e.g., a player's username
    /// or a non-player entry like "Kills").
    pub entity_name: String,
    /// The internal name of the objective this score belongs to.
    pub objective_name: String,
    /// The actual integer value of the score.
    pub value: VarInt,
    /// An optional custom name for the entity to be displayed in the scoreboard.
    /// If `None`, the `entity_name` is used by default.
    pub display_name: Option<TextComponent>,
    /// Optional formatting for the number (e.g., blank, fixed text, or styled).
    /// This allows for scores to appear as something other than raw numbers.
    pub number_format: Option<NumberFormat>,
}

impl CUpdateScore {
    #[must_use]
    pub const fn new(
        entity_name: String,
        objective_name: String,
        value: VarInt,
        display_name: Option<TextComponent>,
        number_format: Option<NumberFormat>,
    ) -> Self {
        Self {
            entity_name,
            objective_name,
            value,
            display_name,
            number_format,
        }
    }

    #[must_use]
    pub const fn new_remove(entity_name: String, objective_name: String) -> Self {
        Self {
            entity_name,
            objective_name,
            value: VarInt(0),
            display_name: None,
            number_format: None,
        }
    }
}

impl ClientPacket for CUpdateScore {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        version: &puffkin_util::version::JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        write.write_string(&self.entity_name)?;
        if *version >= puffkin_util::version::JavaMinecraftVersion::V_1_20_3 {
            write.write_string(&self.objective_name)?;
            write.write_var_int(&self.value)?;
            write.write_option(&self.display_name, |w, t| w.write_component(t, version))?;
            write.write_option(&self.number_format, |w, n| n.write(w, version))
        } else if *version <= puffkin_util::version::JavaMinecraftVersion::V_1_7_6 {
            write.write_u8(0)?;
            write.write_string(&self.objective_name)?;
            write.write_i32_be(self.value.0)
        } else {
            write.write_u8(0)?;
            write.write_string(&self.objective_name)?;
            write.write_var_int(&self.value)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_util::{
        text::{color::NamedColor, style::Style},
        version::JavaMinecraftVersion,
    };

    #[test]
    fn update_score_serialization() {
        let packet = CUpdateScore::new("Alex".into(), "kills".into(), VarInt(42), None, None);

        // Modern 1.20.3+
        let mut buf_modern = Vec::new();
        packet
            .write_packet_data(&mut buf_modern, &JavaMinecraftVersion::V_1_20_3)
            .unwrap();

        // 1.8 - 1.20.2
        let mut buf_legacy = Vec::new();
        packet
            .write_packet_data(&mut buf_legacy, &JavaMinecraftVersion::V_1_8)
            .unwrap();

        // 1.7.6
        let mut buf_v1_7 = Vec::new();
        packet
            .write_packet_data(&mut buf_v1_7, &JavaMinecraftVersion::V_1_7_6)
            .unwrap();

        assert!(!buf_modern.is_empty());
        assert!(!buf_legacy.is_empty());
        assert!(!buf_v1_7.is_empty());
    }

    /// Vanilla sends the style of a number format as an unnamed compound.
    #[test]
    fn styled_number_format_includes_its_style() -> Result<(), WritingError> {
        let style = Style::default().color_named(NamedColor::Red);
        let format = Some(NumberFormat::Styled(style));
        let packet = CUpdateScore::new("a".into(), "b".into(), VarInt(42), None, format);

        let mut bytes = Vec::new();
        packet.write_packet_data(&mut bytes, &JavaMinecraftVersion::V_26_4)?;

        let mut expected = b"\x01a\x01b\x2a\x00\x01\x01".to_vec();
        expected.extend(b"\x0a\x08\x00\x05color\x00\x03red\x00");
        assert_eq!(bytes, expected);
        Ok(())
    }
}
