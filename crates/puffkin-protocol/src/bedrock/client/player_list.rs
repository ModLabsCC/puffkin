use crate::{
    codec::{var_long::VarLong, var_uint::VarUInt},
    serial::{PacketRead, PacketWrite},
};
use puffkin_macros::packet;
use std::{
    borrow::Cow,
    io::{Error, ErrorKind, Read, Write},
};
use uuid::Uuid;

use super::common::BuildPlatform;

const WIDE_SKIN_RESOURCE_PATCH: &[u8] = br#"{"geometry":{"default":"geometry.humanoid.custom"}}"#;
const SLIM_SKIN_RESOURCE_PATCH: &[u8] =
    br#"{"geometry":{"default":"geometry.humanoid.customSlim"}}"#;
const DEFAULT_SKIN_GEOMETRY: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/bedrock/player_geometry.json"
));

/// The most pixels of a skin or a cape on each side.
pub const MAX_SKIN_SIDE: u32 = 512;
/// An animation has all of its frames below each other in one image.
pub const MAX_SKIN_ANIMATION_HEIGHT: u32 = 8192;
pub const MAX_SKIN_ANIMATION_BYTES: usize = 4 * 1024 * 1024;
/// The most animations, persona pieces or tints of a skin.
pub const MAX_SKIN_PARTS: usize = 128;
/// The most bytes of a skin's geometry, which is JSON.
pub const MAX_SKIN_GEOMETRY_BYTES: usize = 8_000_000;
const MAX_SKIN_TEXT_BYTES: usize = 32767;

/// `persona::PieceType`, with the names that skins have on the wire.
const PERSONA_PIECE_TYPES: [&str; 30] = [
    "unknown",
    "skeleton",
    "body",
    "skin",
    "bottom",
    "feet",
    "dress",
    "top",
    "high_pants",
    "hands",
    "outerwear",
    "facialhair",
    "mouth",
    "eyes",
    "hair",
    "hood",
    "back",
    "faceaccessory",
    "head",
    "legs",
    "leftleg",
    "rightleg",
    "arms",
    "leftarm",
    "rightarm",
    "capes",
    "classicskin",
    "emote",
    "coco",
    "unsupported",
];

/// Sent by the server to add or remove players from the in-game pause screen player list.
#[packet(63)]
pub struct CPlayerList {
    /// Action type (`ACTION_ADD` = 0 to add, `ACTION_REMOVE` = 1 to remove).
    pub action: u8,
    /// Player entries being added or removed.
    pub entries: Vec<PlayerListEntry>,
}

impl PacketWrite for CPlayerList {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        VarUInt(self.entries.len() as u32).write(writer)?;
        for entry in &self.entries {
            match self.action {
                Self::ACTION_ADD => {
                    VarUInt(1).write(writer)?;
                    Self::ACTION_ADD.write(writer)?;
                    entry.write(writer)?;
                }
                Self::ACTION_REMOVE => {
                    VarUInt(0).write(writer)?;
                    Self::ACTION_REMOVE.write(writer)?;
                    entry.uuid.write(writer)?;
                }
                _ => return Err(Error::other("Invalid PlayerList action")),
            }
        }
        Ok(())
    }
}

impl CPlayerList {
    pub const ACTION_ADD: u8 = 0;
    pub const ACTION_REMOVE: u8 = 1;

    /// Advances over one encoded list entry without allocating its skin or strings.
    pub fn read_entry_key(data: &mut &[u8]) -> Option<(u8, Uuid)> {
        let kind = VarUInt::read(data).ok()?.0;
        let action = u8::read(data).ok()?;
        let uuid = Uuid::read(data).ok()?;
        match (kind, action) {
            (0, Self::ACTION_REMOVE) => {}
            (1, Self::ACTION_ADD) => {
                VarLong::read(data).ok()?;
                for _ in 0..4 {
                    skip_bytes(data)?; // username, xuid, PlayFab ID, platform chat ID
                }
                i32::read(data).ok()?; // BuildPlatform
                Skin::skip(data)?;
                <[bool; 3]>::read(data).ok()?;
                u32::read(data).ok()?; // player color
            }
            _ => return None,
        }
        Some((action, uuid))
    }
}

pub struct PlayerListEntry {
    pub uuid: Uuid,
    pub entity_unique_id: VarLong,
    pub username: String,
    pub xuid: String,
    pub platform_chat_id: String,
    pub build_platform: BuildPlatform,
    pub skin: Skin,
    pub is_teacher: bool,
    pub is_host: bool,
    pub is_sub_client: bool,
    pub player_color: [u8; 4], // ARGB
}

impl PacketWrite for PlayerListEntry {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.uuid.write(writer)?;
        self.entity_unique_id.write(writer)?;
        self.username.write(writer)?;
        self.xuid.write(writer)?;
        self.skin.play_fab_id.write(writer)?;
        self.platform_chat_id.write(writer)?;
        self.build_platform.write(writer)?;
        self.skin.write(writer)?;
        self.is_teacher.write(writer)?;
        self.is_host.write(writer)?;
        self.is_sub_client.write(writer)?;
        u32::from_be_bytes(self.player_color).write(writer)
    }
}

#[derive(Clone, PartialEq)]
pub struct Skin {
    pub skin_id: String,
    pub play_fab_id: String,
    pub resource_patch: Vec<u8>,
    pub image_width: u32,
    pub image_height: u32,
    pub skin_data: Vec<u8>,
    pub animations: Vec<SkinAnimation>,
    pub cape_width: u32,
    pub cape_height: u32,
    pub cape_data: Vec<u8>,
    pub geometry_data: Vec<u8>,
    pub animation_data: Vec<u8>,
    pub geometry_data_engine_version: Vec<u8>,
    pub cape_id: String,
    pub full_id: String,
    pub arm_size: String,
    pub skin_color: String,
    pub persona_pieces: Vec<PersonaPiece>,
    pub piece_tint_colors: Vec<PieceTintColor>,
    pub is_premium: bool,
    pub is_persona: bool,
    pub persona_cape_on_classic: bool,
    pub is_primary_user: bool,
    pub override_appearance: bool,
    pub is_trusted: bool,
    pub profile_hash: String,
}

impl Skin {
    #[must_use]
    pub fn steve() -> Self {
        Self {
            skin_id: "Standard_Custom".to_string(),
            play_fab_id: String::new(),
            resource_patch: WIDE_SKIN_RESOURCE_PATCH.to_vec(),
            image_width: 64,
            image_height: 64,
            // 64 * 64 * 4 = 16384 bytes of raw RGBA data
            // Fill with 255 so the skin is visible (solid white) instead of invisible (transparent)
            skin_data: vec![255; 16384],
            animations: Vec::new(),
            cape_width: 0,
            cape_height: 0,
            cape_data: Vec::new(),
            geometry_data: DEFAULT_SKIN_GEOMETRY.to_vec(),
            animation_data: Vec::new(),
            geometry_data_engine_version: b"1.26.40".to_vec(),
            cape_id: String::new(),
            full_id: "Standard_Custom".to_string(),
            arm_size: "wide".to_string(),
            skin_color: "#0".to_string(),
            persona_pieces: Vec::new(),
            piece_tint_colors: Vec::new(),
            is_premium: true,
            is_persona: false,
            persona_cape_on_classic: false,
            is_primary_user: false,
            override_appearance: true,
            is_trusted: true,
            profile_hash: String::new(),
        }
    }

    /// Selects the standard wide or slim player geometry while preserving the
    /// rest of the serialized skin.
    pub fn set_slim(&mut self, slim: bool) {
        self.arm_size = if slim { "slim" } else { "wide" }.to_string();
        self.resource_patch = if slim {
            SLIM_SKIN_RESOURCE_PATCH
        } else {
            WIDE_SKIN_RESOURCE_PATCH
        }
        .to_vec();
    }

    /// Whether all images have the size they claim and stay within what a client may send.
    #[must_use]
    pub fn has_valid_images(&self) -> bool {
        let fits = |width: u32, height: u32, bytes: &[u8]| {
            width <= MAX_SKIN_SIDE
                && height <= MAX_SKIN_SIDE
                && bytes.len() == (width * height * 4) as usize
        };
        self.image_width > 0
            && self.image_height > 0
            && fits(self.image_width, self.image_height, &self.skin_data)
            && fits(self.cape_width, self.cape_height, &self.cape_data)
            && self.animations.iter().all(|animation| {
                animation.image_width <= MAX_SKIN_SIDE
                    && animation.image_height <= MAX_SKIN_ANIMATION_HEIGHT
                    && animation.image_data.len() <= MAX_SKIN_ANIMATION_BYTES
                    && animation.image_data.len()
                        == (animation.image_width * animation.image_height * 4) as usize
                    && animation.frames.is_finite()
                    && animation.frames >= 0.0
            })
    }

    fn skip(data: &mut &[u8]) -> Option<()> {
        skip_bytes(data)?; // skin ID
        skip_bytes(data)?; // resource patch
        <[u32; 2]>::read(data).ok()?; // image dimensions
        skip_bytes(data)?;
        for _ in 0..VarUInt::read(data).ok()?.0 {
            <[u32; 2]>::read(data).ok()?;
            skip_bytes(data)?;
            VarUInt::read(data).ok()?;
            f32::read(data).ok()?;
            VarUInt::read(data).ok()?;
        }
        <[u32; 2]>::read(data).ok()?; // cape dimensions
        for _ in 0..6 {
            skip_bytes(data)?; // cape, geometry, engine version, animation, cape ID, full ID
        }
        u8::read(data).ok()?; // arm size
        i32::read(data).ok()?; // skin color
        for _ in 0..VarUInt::read(data).ok()?.0 {
            skip_bytes(data)?;
            i32::read(data).ok()?;
            Uuid::read(data).ok()?;
            bool::read(data).ok()?;
            skip_bytes(data)?;
        }
        for _ in 0..VarUInt::read(data).ok()?.0 {
            skip_bytes(data)?;
            <[i32; 4]>::read(data).ok()?; // colors
        }
        <[bool; 5]>::read(data).ok()?; // skin flags
        skip_bytes(data)?; // trusted
        skip_bytes(data) // profile hash
    }
}

fn skip_bytes(data: &mut &[u8]) -> Option<()> {
    let len = VarUInt::read(data).ok()?.0 as usize;
    data.split_off(..len)?;
    Some(())
}

impl PacketWrite for Skin {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.skin_id.write(writer)?;
        VarUInt(self.resource_patch.len() as u32).write(writer)?;
        writer.write_all(&self.resource_patch)?;
        self.image_width.write(writer)?;
        self.image_height.write(writer)?;
        VarUInt(self.skin_data.len() as u32).write(writer)?;
        writer.write_all(&self.skin_data)?;
        VarUInt(self.animations.len() as u32).write(writer)?;
        for anim in &self.animations {
            anim.write(writer)?;
        }
        self.cape_width.write(writer)?;
        self.cape_height.write(writer)?;
        VarUInt(self.cape_data.len() as u32).write(writer)?;
        writer.write_all(&self.cape_data)?;
        VarUInt(self.geometry_data.len() as u32).write(writer)?;
        writer.write_all(&self.geometry_data)?;
        VarUInt(self.geometry_data_engine_version.len() as u32).write(writer)?;
        writer.write_all(&self.geometry_data_engine_version)?;
        VarUInt(self.animation_data.len() as u32).write(writer)?;
        writer.write_all(&self.animation_data)?;
        self.cape_id.write(writer)?;
        self.full_id.write(writer)?;
        u8::from(!self.arm_size.eq_ignore_ascii_case("slim")).write(writer)?;
        parse_color(&self.skin_color).write(writer)?;
        VarUInt(self.persona_pieces.len() as u32).write(writer)?;
        for piece in &self.persona_pieces {
            piece.write(writer)?;
        }
        VarUInt(self.piece_tint_colors.len() as u32).write(writer)?;
        for color in &self.piece_tint_colors {
            color.write(writer)?;
        }
        self.is_premium.write(writer)?;
        self.is_persona.write(writer)?;
        self.persona_cape_on_classic.write(writer)?;
        self.is_primary_user.write(writer)?;
        self.override_appearance.write(writer)?;
        self.is_trusted.to_string().write(writer)?;
        self.profile_hash.write(writer)
    }
}

impl PacketRead for Skin {
    fn read<R: Read>(reader: &mut R) -> Result<Self, Error> {
        const MAX_IMAGE_BYTES: usize = (MAX_SKIN_SIDE * MAX_SKIN_SIDE * 4) as usize;

        let skin = Self {
            skin_id: String::read(reader)?,
            play_fab_id: String::new(),
            resource_patch: read_bytes(reader, MAX_SKIN_TEXT_BYTES)?,
            image_width: u32::read(reader)?,
            image_height: u32::read(reader)?,
            skin_data: read_bytes(reader, MAX_IMAGE_BYTES)?,
            animations: read_parts(reader)?,
            cape_width: u32::read(reader)?,
            cape_height: u32::read(reader)?,
            cape_data: read_bytes(reader, MAX_IMAGE_BYTES)?,
            geometry_data: read_bytes(reader, MAX_SKIN_GEOMETRY_BYTES)?,
            geometry_data_engine_version: read_bytes(reader, MAX_SKIN_TEXT_BYTES)?,
            animation_data: read_bytes(reader, MAX_SKIN_GEOMETRY_BYTES)?,
            cape_id: String::read(reader)?,
            full_id: String::read(reader)?,
            arm_size: if u8::read(reader)? == 0 {
                "slim"
            } else {
                "wide"
            }
            .to_string(),
            skin_color: format!("#{:x}", i32::read(reader)?),
            persona_pieces: read_parts(reader)?,
            piece_tint_colors: read_parts(reader)?,
            is_premium: bool::read(reader)?,
            is_persona: bool::read(reader)?,
            persona_cape_on_classic: bool::read(reader)?,
            is_primary_user: bool::read(reader)?,
            override_appearance: bool::read(reader)?,
            is_trusted: String::read(reader)?.eq_ignore_ascii_case("true"),
            profile_hash: String::read(reader)?,
        };
        if skin.has_valid_images() {
            Ok(skin)
        } else {
            Err(Error::new(ErrorKind::InvalidData, "Invalid skin image"))
        }
    }
}

/// Reads a byte array without trusting its length.
fn read_bytes<R: Read>(reader: &mut R, limit: usize) -> Result<Vec<u8>, Error> {
    let len = VarUInt::read(reader)?.0 as usize;
    if len > limit {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("Skin data of {len} bytes exceeds limit of {limit}"),
        ));
    }
    let mut bytes = Vec::new();
    if reader.take(len as u64).read_to_end(&mut bytes)? == len {
        Ok(bytes)
    } else {
        Err(ErrorKind::UnexpectedEof.into())
    }
}

fn read_parts<R: Read, T: PacketRead>(reader: &mut R) -> Result<Vec<T>, Error> {
    let count = VarUInt::read(reader)?.0 as usize;
    if count > MAX_SKIN_PARTS {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("Skin with {count} parts exceeds limit of {MAX_SKIN_PARTS}"),
        ));
    }
    (0..count).map(|_| T::read(reader)).collect()
}

#[derive(Clone, PartialEq)]
pub struct SkinAnimation {
    pub image_width: u32,
    pub image_height: u32,
    pub image_data: Vec<u8>,
    pub animation_type: u32,
    pub frames: f32,
    pub expression_type: u32,
}

impl PacketWrite for SkinAnimation {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.image_width.write(writer)?;
        self.image_height.write(writer)?;
        VarUInt(self.image_data.len() as u32).write(writer)?;
        writer.write_all(&self.image_data)?;
        VarUInt(self.animation_type).write(writer)?;
        self.frames.write(writer)?;
        VarUInt(self.expression_type).write(writer)
    }
}

impl PacketRead for SkinAnimation {
    fn read<R: Read>(reader: &mut R) -> Result<Self, Error> {
        Ok(Self {
            image_width: u32::read(reader)?,
            image_height: u32::read(reader)?,
            image_data: read_bytes(reader, MAX_SKIN_ANIMATION_BYTES)?,
            animation_type: VarUInt::read(reader)?.0,
            frames: f32::read(reader)?,
            expression_type: VarUInt::read(reader)?.0,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct PersonaPiece {
    pub piece_id: String,
    pub piece_type: i32,
    pub pack_id: Uuid,
    pub is_default: bool,
    pub product_id: String,
}

impl PacketRead for PersonaPiece {
    fn read<R: Read>(reader: &mut R) -> Result<Self, Error> {
        Ok(Self {
            piece_id: String::read(reader)?,
            piece_type: i32::read(reader)?,
            // The client looks the pack up by it, so unlike the IDs of players it has to be in
            // the byte order of the client.
            pack_id: Uuid::from_u64_pair(u64::read(reader)?, u64::read(reader)?),
            is_default: bool::read(reader)?,
            product_id: String::read(reader)?,
        })
    }
}

impl PacketWrite for PersonaPiece {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.piece_id.write(writer)?;
        self.piece_type.write(writer)?;
        let (most, least) = self.pack_id.as_u64_pair();
        most.write(writer)?;
        least.write(writer)?;
        self.is_default.write(writer)?;
        self.product_id.write(writer)
    }
}

impl PersonaPiece {
    /// The number of a type that the login names like `persona_hair`.
    #[must_use]
    pub fn type_from_login(name: &str) -> i32 {
        let name = persona_piece_wire_name(name);
        PERSONA_PIECE_TYPES
            .iter()
            .position(|known| *known == name)
            .unwrap_or(PERSONA_PIECE_TYPES.len() - 1) as i32
    }
}

/// The login has names like `persona_facial_hair`, where packets have `facialhair`.
fn persona_piece_wire_name(name: &str) -> Cow<'_, str> {
    match name.strip_prefix("persona_") {
        Some("hand") => "hands".into(),
        Some("high_pants") => "high_pants".into(),
        Some(name) => name.replace('_', "").into(),
        None => name.into(),
    }
}

#[derive(Clone, PartialEq, Eq, PacketRead)]
pub struct PieceTintColor {
    pub piece_type: String,
    pub colors: [i32; 4],
}

impl PacketWrite for PieceTintColor {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        persona_piece_wire_name(&self.piece_type).write(writer)?;
        for color in self.colors {
            color.write(writer)?;
        }
        Ok(())
    }
}

/// Reads an ARGB color like `#ff12ab34`.
#[must_use]
pub fn parse_color(color: &str) -> i32 {
    let value = color.trim_start_matches('#');
    u32::from_str_radix(value, 16).unwrap_or_default() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_skin_respects_nested_lengths_and_rejects_truncation() -> std::io::Result<()> {
        let mut skin = Skin::steve();
        skin.animations.push(SkinAnimation {
            image_width: 1,
            image_height: 1,
            image_data: vec![0; 4],
            animation_type: 1,
            frames: 2.0,
            expression_type: 0,
        });
        skin.persona_pieces.push(PersonaPiece {
            piece_id: "hat".into(),
            piece_type: 1,
            pack_id: Uuid::nil(),
            is_default: false,
            product_id: "sample".into(),
        });
        skin.piece_tint_colors.push(PieceTintColor {
            piece_type: "persona_hand".into(),
            colors: [1, 2, 3, 4],
        });
        let mut bytes = Vec::new();
        skin.write(&mut bytes)?;
        assert!(Skin::skip(&mut &bytes[..bytes.len() - 1]).is_none());
        let next = Uuid::from_u128(42);
        next.write(&mut bytes)?;
        let mut data = bytes.as_slice();
        assert!(Skin::skip(&mut data).is_some());
        assert_eq!(data, next.as_bytes());
        Ok(())
    }

    fn read_back(skin: &Skin) -> std::io::Result<Skin> {
        let mut bytes = Vec::new();
        skin.write(&mut bytes)?;
        Skin::read(&mut bytes.as_slice())
    }

    #[test]
    fn persona_piece_types_have_the_numbers_and_names_of_the_client() -> std::io::Result<()> {
        // Taken from gophertunnel, minecraft/protocol/skin.go for 1.26.70.
        for (login, number, wire) in [
            ("persona_skeleton", 1, "skeleton"),
            ("persona_high_pants", 8, "high_pants"),
            ("persona_hand", 9, "hands"),
            ("persona_facial_hair", 11, "facialhair"),
            ("persona_face_accessory", 17, "faceaccessory"),
            ("persona_left_leg", 20, "leftleg"),
            ("persona_right_arm", 24, "rightarm"),
            ("persona_capes", 25, "capes"),
        ] {
            assert_eq!(PersonaPiece::type_from_login(login), number, "{login}");
            let mut bytes = Vec::new();
            PieceTintColor {
                piece_type: login.into(),
                colors: [0; 4],
            }
            .write(&mut bytes)?;
            assert_eq!(&bytes[1..=wire.len()], wire.as_bytes(), "{login}");
        }
        assert_eq!(PersonaPiece::type_from_login("persona_new_thing"), 29);
        Ok(())
    }

    #[test]
    fn persona_piece_has_its_pack_id_in_the_byte_order_of_the_client() -> std::io::Result<()> {
        let mut bytes = Vec::new();
        PersonaPiece {
            piece_id: "a".into(),
            piece_type: 14,
            pack_id: Uuid::from_u128(0x0011_2233_4455_6677_8899_aabb_ccdd_eeff),
            is_default: true,
            product_id: String::new(),
        }
        .write(&mut bytes)?;
        assert_eq!(
            bytes,
            [
                1, b'a', 14, 0, 0, 0, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0x00, 0xff, 0xee,
                0xdd, 0xcc, 0xbb, 0xaa, 0x99, 0x88, 1, 0
            ]
        );
        Ok(())
    }

    #[test]
    fn a_skin_read_from_a_client_is_sent_on_unchanged() -> std::io::Result<()> {
        let mut skin = Skin::steve();
        skin.set_slim(true);
        skin.skin_color = "#ff8855aa".into();
        skin.cape_width = 1;
        skin.cape_height = 1;
        skin.cape_data = vec![1, 2, 3, 4];
        skin.animations.push(SkinAnimation {
            image_width: 1,
            image_height: 2,
            image_data: vec![7; 8],
            animation_type: 1,
            frames: 2.0,
            expression_type: 1,
        });
        skin.persona_pieces.push(PersonaPiece {
            piece_id: "hat".into(),
            piece_type: 14,
            pack_id: Uuid::from_u128(42),
            is_default: false,
            product_id: "sample".into(),
        });
        skin.piece_tint_colors.push(PieceTintColor {
            piece_type: "persona_facial_hair".into(),
            colors: [1, 2, 3, 4],
        });
        let mut sent = Vec::new();
        skin.write(&mut sent)?;
        let mut sent_on = Vec::new();
        read_back(&skin)?.write(&mut sent_on)?;
        assert!(sent == sent_on);
        Ok(())
    }

    #[test]
    fn skins_with_images_of_another_size_are_rejected() {
        let animation = |width, height| SkinAnimation {
            image_width: width,
            image_height: height,
            image_data: vec![0; 16],
            animation_type: 1,
            frames: 1.0,
            expression_type: 0,
        };
        let changes: [fn(&mut Skin); 4] = [
            |skin| skin.image_width = 32,
            |skin| (skin.cape_width, skin.cape_height) = (1, 1),
            // The product of the sides overflows to the size of the empty cape.
            |skin| (skin.cape_width, skin.cape_height) = (1 << 16, 1 << 16),
            |skin| skin.skin_data.clear(),
        ];
        for change in changes {
            let mut skin = Skin::steve();
            change(&mut skin);
            assert!(read_back(&skin).is_err());
        }
        for (animation, valid) in [(animation(2, 2), true), (animation(2, 3), false)] {
            let mut skin = Skin::steve();
            skin.animations.push(animation);
            assert_eq!(read_back(&skin).is_ok(), valid);
        }
    }

    #[test]
    fn fallback_skin_contains_the_geometry_it_references() {
        let skin = Skin::steve();

        assert_eq!(skin.resource_patch, WIDE_SKIN_RESOURCE_PATCH);
        assert_eq!(skin.geometry_data, DEFAULT_SKIN_GEOMETRY);
        assert!(
            String::from_utf8_lossy(&skin.geometry_data)
                .contains(r#""identifier":"geometry.humanoid.custom""#)
        );
        assert!(skin.override_appearance);
        assert!(skin.is_trusted);
    }

    #[test]
    fn slim_fallback_skin_references_the_slim_geometry() {
        let mut skin = Skin::steve();
        skin.set_slim(true);

        assert_eq!(skin.arm_size, "slim");
        assert_eq!(skin.resource_patch, SLIM_SKIN_RESOURCE_PATCH);
        assert!(
            String::from_utf8_lossy(&skin.geometry_data)
                .contains(r#""identifier":"geometry.humanoid.customSlim""#)
        );
    }
}
