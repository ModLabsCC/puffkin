use std::io::{Error, ErrorKind, Read, Write};

use crate::{
    codec::{var_int::VarInt, var_long::VarLong, var_uint::VarUInt},
    serial::{PacketRead, PacketWrite},
};
use puffkin_macros::packet;

/// Updates or removes scoreboard entries displayed to the client.
#[packet(108)]
pub struct CSetScore {
    /// Action type determining whether scores are modified (0) or removed (1).
    pub action: VarInt, // 0 = change, 1 = remove
    /// Score entries affected by this update.
    pub entries: Vec<ScoreEntry>,
}

impl PacketWrite for CSetScore {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        VarUInt(self.entries.len() as u32).write(writer)?;
        for entry in &self.entries {
            let entry_type = if self.action.0 == 1 {
                0
            } else {
                entry.entry_type.0
            };
            VarUInt(entry_type as u32).write(writer)?;
            match entry_type {
                0 => "remove".write(writer)?,
                1 => "changeplayer".write(writer)?,
                2 => "changeentity".write(writer)?,
                3 => "changefakeplayer".write(writer)?,
                _ => return Err(Error::other("Invalid scoreboard entry type")),
            }
            entry.write_for_type(writer, entry_type)?;
        }
        Ok(())
    }
}

impl PacketRead for CSetScore {
    fn read<R: Read>(reader: &mut R) -> Result<Self, Error> {
        let mut action = VarInt(0);
        let mut entries = Vec::new();
        for _ in 0..VarUInt::read(reader)?.0 {
            let entry_type = VarInt(VarUInt::read(reader)?.0 as i32);
            let _type_name = String::read(reader)?;
            action.0 = i32::from(entry_type.0 == 0);
            entries.push(ScoreEntry::read_for_type(reader, entry_type)?);
        }
        Ok(Self { action, entries })
    }
}

/// A single score line or entry on a scoreboard.
#[derive(Clone)]
pub struct ScoreEntry {
    /// Unique scoreboard identifier for this entry.
    pub scoreboard_id: i64,
    /// Associated objective identifier.
    pub objective_name: String,
    /// Score value displayed alongside the entry.
    pub score: VarInt,
    /// Target type (1: player, 2: entity, 3: fake player).
    pub entry_type: VarInt, // 1 = player, 2 = entity, 3 = fake player
    /// Unique entity identifier when entry type is player or entity.
    pub entity_unique_id: i64,
    /// Custom label when entry type is a fake player.
    pub custom_name: String,
}

impl PacketWrite for ScoreEntry {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.write_for_type(writer, self.entry_type.0)
    }
}

impl ScoreEntry {
    fn read_for_type<R: Read>(reader: &mut R, entry_type: VarInt) -> Result<Self, Error> {
        let mut entry = Self {
            scoreboard_id: VarLong::read(reader)?.0,
            objective_name: String::new(),
            score: VarInt(0),
            entry_type,
            entity_unique_id: 0,
            custom_name: String::new(),
        };
        if entry_type.0 == 0 {
            entry.objective_name = Option::read(reader)?.unwrap_or_default();
            return Ok(entry);
        }
        entry.objective_name = String::read(reader)?;
        entry.score.0 = i32::read(reader)?;
        match entry_type.0 {
            1 | 2 => entry.entity_unique_id = VarLong::read(reader)?.0,
            3 => entry.custom_name = String::read(reader)?,
            _ => return Err(Error::new(ErrorKind::InvalidData, "Unknown score type")),
        }
        Ok(entry)
    }

    fn write_for_type<W: Write>(&self, writer: &mut W, entry_type: i32) -> Result<(), Error> {
        VarLong(self.scoreboard_id).write(writer)?;
        if entry_type == 0 {
            (!self.objective_name.is_empty()).write(writer)?;
            if !self.objective_name.is_empty() {
                self.objective_name.write(writer)?;
            }
            return Ok(());
        }
        if self.objective_name.is_empty() {
            " ".write(writer)?;
        } else {
            self.objective_name.write(writer)?;
        }
        self.score.0.write(writer)?;
        match entry_type {
            1 | 2 => {
                VarLong(self.entity_unique_id).write(writer)?;
            }
            3 => {
                if self.custom_name.is_empty() {
                    " ".write(writer)?;
                } else {
                    self.custom_name.write(writer)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
