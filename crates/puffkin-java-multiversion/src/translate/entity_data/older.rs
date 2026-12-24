//! Fields only older clients have. Kinds of one entity became entities of their own, and other
//! fields became equipment or part of another value.

use puffkin_data::{entity::EntityType, item::Item, particle::Particle, tracked_data as t};
use puffkin_protocol::{
    VarInt,
    codec::var_long::VarLong,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use super::{
    EntityDataFormat, OLDER_1_7, OLDER_1_8, entity_block_state, legacy_profession,
    remap_registry_id, tables_for, watcher, write_entity_id,
};
use crate::remap::item_id_remap::remap_item_id_for_version;
use crate::translate::{known_entities::KnownEntities, particle::read_numbered_particle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OlderField {
    /// Whether a pig or strider has one, until 1.21.4.
    Saddle,
    /// Its color on a llama or -1, until 1.20.4.
    Carpet,
    /// The type of horse armor or 0, until 1.13.
    HorseArmor,
    /// The wood, until 1.21.1.
    BoatType,
    /// Moving and elder guardians, until 1.10.
    GuardianFlags,
    /// Horses, donkeys, mules and undead horses, until 1.10.
    HorseType,
    /// Wither skeletons and strays, until 1.10.
    SkeletonType,
    /// Zombie villagers and husks, until 1.10.
    ZombieType,
    /// How many ticks bees and wolves stay angry, until 1.21.10.
    Anger,
    /// Raised arms, until 1.13.
    Aggressive,
    /// The color of a potion cloud, until 1.20.4.
    CloudColor,
    /// The particle of a cloud, until 1.12.
    CloudParticle,
    CloudParticleArgument1,
    CloudParticleArgument2,
    /// A name, until 1.21.4.
    MooshroomType,
    /// A name, only in 1.21.2.
    SalmonSize,
    /// The block in a minecart, until 1.21.4.
    DisplayedBlock,
    /// Whether that is another block than the usual one.
    DisplaysBlock,
    /// The health for the angle of the tail, until 1.14.
    WolfHealth,
    /// The cat a tamed ocelot is, until 1.13.
    OcelotType,
}

pub enum Value {
    Number(i32),
    Float(f32),
    Name(&'static str),
}

/// Entity by its 26.4 name, its field, and the client's id and serializer of it. Before 1.9 the
/// type of the watcher object instead of a serializer.
pub type OlderFields = &'static [(&'static str, OlderField, u8, u8)];

/// The older fields of one entity.
pub fn older_fields(entity: &str, version: JavaMinecraftVersion) -> OlderFields {
    let fields = match EntityDataFormat::of(version) {
        EntityDataFormat::V1_7 => OLDER_1_7,
        EntityDataFormat::V1_8 => OLDER_1_8,
        _ => tables_for(version).map_or(&[][..], |tables| tables.older),
    };
    let start = fields.partition_point(|(name, ..)| *name < entity);
    let fields = &fields[start..];
    &fields[..fields.partition_point(|(name, ..)| *name == entity)]
}

pub fn write_older_field(
    id: u8,
    kind: u8,
    value: &Value,
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    let watched = version < JavaMinecraftVersion::V_1_9;
    let header = kind << 5 | id;
    if let (true, Value::Number(number)) = (watched, value) {
        return watcher::write_number(header, *number, out);
    }
    if watched {
        out.push(header);
    } else {
        out.push(id);
        out.write_var_int(&VarInt(kind.into())).ok()?;
    }
    match value {
        // Bytes and booleans never have a second byte here
        Value::Number(number) => out.write_var_int(&VarInt(*number)),
        Value::Float(number) => out.write_f32_be(*number),
        Value::Name(name) => out.write_string(name),
    }
    .ok()
}

/// `SET_ENTITY_DATA` for what older clients do not know from the type of a spawned entity.
pub fn entity_data_from_type(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &KnownEntities,
) -> Option<Vec<u8>> {
    let entity_id = payload.get_var_int().ok()?;
    let entity = entities.get(entity_id.0)?.resource_name;

    let mut out = Vec::new();
    write_entity_id(&entity_id, version, &mut out)?;
    let id_len = out.len();
    for &(_, field, id, kind) in older_fields(entity, version) {
        if let Some(number) = field.of_type(entity, version) {
            write_older_field(id, kind, &Value::Number(number), version, &mut out)?;
        }
    }
    if out.len() == id_len {
        return None;
    }
    out.push(end(version));
    Some(out)
}

/// Ends the list of fields.
pub fn end(version: JavaMinecraftVersion) -> u8 {
    if version < JavaMinecraftVersion::V_1_9 {
        watcher::END
    } else {
        u8::MAX
    }
}

impl OlderField {
    /// The value every entity of the type has.
    fn of_type(self, entity: &str, version: JavaMinecraftVersion) -> Option<i32> {
        const HUSK: i32 = 6;

        let v1_10 = version >= JavaMinecraftVersion::V_1_10;
        Some(match self {
            Self::BoatType => boat_type(entity, version),
            Self::GuardianFlags if entity == "elder_guardian" => ELDER,
            Self::HorseType => match entity {
                "donkey" => 1,
                "mule" => 2,
                "zombie_horse" => 3,
                "skeleton_horse" => 4,
                _ => return None,
            },
            Self::SkeletonType => match entity {
                "wither_skeleton" => 1,
                "stray" if v1_10 => 2,
                _ => return None,
            },
            Self::ZombieType => match entity {
                "zombie_villager" => 1,
                "husk" if v1_10 => HUSK,
                _ => return None,
            },
            _ => return None,
        })
    }

    /// The value of this field if it is part of the one at `index`, which is `value` in 26.4.
    pub fn of_data(
        self,
        entity: &EntityType,
        index: u8,
        mut value: &[u8],
        version: JavaMinecraftVersion,
        game_time: i64,
    ) -> Option<Value> {
        const AGGRESSIVE: i8 = 0x04;
        const RGB: i32 = 0xFF_FFFF;

        let entity = entity.resource_name;
        let source = match self {
            Self::GuardianFlags => t::guardian::DATA_ID_MOVING,
            Self::ZombieType => t::zombie_villager::DATA_VILLAGER_DATA,
            Self::Anger if entity == "bee" => t::bee::DATA_ANGER_END_TIME,
            Self::Anger => t::wolf::DATA_ANGER_END_TIME,
            Self::Aggressive => t::zombie::DATA_MOB_FLAGS_ID,
            Self::CloudColor
            | Self::CloudParticle
            | Self::CloudParticleArgument1
            | Self::CloudParticleArgument2 => t::area_effect_cloud::DATA_PARTICLE,
            Self::MooshroomType => t::mooshroom::DATA_TYPE,
            Self::SalmonSize => t::salmon::DATA_TYPE,
            Self::DisplayedBlock | Self::DisplaysBlock => t::minecart::DATA_ID_CUSTOM_DISPLAY_BLOCK,
            Self::WolfHealth => t::wolf::DATA_HEALTH_ID,
            Self::OcelotType => t::cat::DATA_VARIANT_ID,
            Self::Saddle
            | Self::Carpet
            | Self::HorseArmor
            | Self::BoatType
            | Self::HorseType
            | Self::SkeletonType => return None,
        };
        if index != source.id.0 {
            return None;
        }

        let read = &mut value;
        Some(Value::Number(match self {
            Self::GuardianFlags => {
                let elder = if entity == "elder_guardian" { ELDER } else { 0 };
                elder | if read.get_bool().ok()? { MOVING } else { 0 }
            }
            Self::ZombieType if entity == "zombie_villager" => zombie_villager_type(read, version)?,
            Self::Anger => {
                let VarLong(end_time) = read.get_var_long().ok()?;
                remaining_anger(end_time, game_time)
            }
            Self::Aggressive => i32::from(read.get_i8().ok()? & AGGRESSIVE != 0),
            Self::CloudColor => {
                let particle = read.get_var_int().ok()?.0;
                if particle != i32::from(Particle::EntityEffect.to_id()) {
                    return None;
                }
                read.get_i32_be().ok()? & RGB
            }
            Self::CloudParticle => read_numbered_particle(read, version)?.id.into(),
            Self::CloudParticleArgument1 => read_numbered_particle(read, version)?.arguments[0],
            Self::CloudParticleArgument2 => read_numbered_particle(read, version)?.arguments[1],
            Self::MooshroomType => {
                let brown = read.get_var_int().ok()?.0 == 1;
                return Some(Value::Name(if brown { "brown" } else { "red" }));
            }
            Self::SalmonSize => {
                let size = usize::try_from(read.get_var_int().ok()?.0).ok()?;
                return Some(Value::Name(["small", "medium", "large"].get(size)?));
            }
            Self::DisplayedBlock => {
                let state = read.get_var_int().ok()?.0 as u32;
                minecart_block(entity_block_state(state, version), version)
            }
            Self::DisplaysBlock => i32::from(read.get_var_int().ok()?.0 != 0),
            Self::WolfHealth => return Some(Value::Float(read.get_f32_be().ok()?)),
            Self::OcelotType => {
                let variant = remap_registry_id("cat_variant", read.get_var_int().ok()?.0, version);
                *OCELOT_TYPES.get(usize::try_from(variant).ok()?)?
            }
            _ => return None,
        }))
    }
}

const MOVING: i32 = 0x02;
const ELDER: i32 = 0x04;

/// Tamed ocelots by the built-in cat variant: wild, tuxedo, red and siamese ones, as in
/// `ViaBackwards` 1.14 -> 1.13.2.
const OCELOT_TYPES: [i32; 11] = [0, 1, 2, 3, 3, 2, 2, 3, 3, 3, 1];

/// The ticks an entity stays angry, 0 for a calm one.
pub fn remaining_anger(end_time: i64, game_time: i64) -> i32 {
    if end_time <= 0 {
        return 0;
    }
    (end_time - game_time).clamp(0, i32::MAX.into()) as i32
}

/// 1.8 only knows whether a zombie was a villager, 1.9 and 1.10 also which one.
fn zombie_villager_type(read: &mut &[u8], version: JavaMinecraftVersion) -> Option<i32> {
    const BUTCHER: i32 = 4;

    read.get_var_int().ok()?; // type
    let profession = legacy_profession(read.get_var_int().ok()?.0);
    if version < JavaMinecraftVersion::V_1_9 || profession > BUTCHER {
        return Some(1);
    }
    Some(profession + 1)
}

/// Block id and metadata; 1.7 has the metadata further up.
fn minecart_block(state: u32, version: JavaMinecraftVersion) -> i32 {
    if version < JavaMinecraftVersion::V_1_8 {
        (state & 0xFFF | state >> 12 << 16) as i32
    } else {
        state as i32
    }
}

/// The wood of the boat item the client sees instead of this one.
fn boat_type(entity: &str, version: JavaMinecraftVersion) -> i32 {
    let boats = [
        &Item::OAK_BOAT,
        &Item::SPRUCE_BOAT,
        &Item::BIRCH_BOAT,
        &Item::JUNGLE_BOAT,
        &Item::ACACIA_BOAT,
        &Item::CHERRY_BOAT,
        &Item::DARK_OAK_BOAT,
        &Item::MANGROVE_BOAT,
        &Item::BAMBOO_RAFT,
    ];
    let shown = |item: &Item| remap_item_id_for_version(item.id, version);
    Item::from_registry_key(&entity.replace("_chest", ""))
        .and_then(|boat| {
            boats
                .iter()
                // Cherry came later, but in the middle
                .filter(|boat| {
                    version >= JavaMinecraftVersion::V_1_19_4 || boat.id != Item::CHERRY_BOAT.id
                })
                .position(|item| shown(item) == shown(boat))
        })
        .unwrap_or(0) as i32
}

#[cfg(test)]
mod tests {
    use puffkin_data::{Block, meta_data_type::MetaDataType, tracked_data::TrackedData};

    use super::*;
    use crate::translate::{entity_data::set_entity_data_from_current, registry::current_names};

    type V = JavaMinecraftVersion;

    const ID: i32 = 7;
    const GAME_TIME: i64 = 1000;
    /// The kind of an int before 1.9, above the field's id.
    const INT: u8 = 2 << 5;

    fn known(entity: &EntityType) -> KnownEntities {
        let mut entities = KnownEntities::default();
        entities.game_time = GAME_TIME;
        entities.insert(ID, entity.id);
        entities
    }

    /// What a client gets for one field of 26.4, without the entity id.
    fn data(entity: &EntityType, field: TrackedData, value: &[u8], version: V) -> Vec<u8> {
        let mut current = vec![ID as u8, field.id.0];
        current.write_var_int(&VarInt(field.r#type.id)).unwrap();
        current.extend_from_slice(value);
        current.push(u8::MAX);
        let data = set_entity_data_from_current(&current, version, &mut known(entity)).unwrap();
        data[if version < V::V_1_8 { 4 } else { 1 }..].to_vec()
    }

    /// What a client gets after the spawn, without the entity id.
    fn spawned(entity: &EntityType, version: V) -> Option<Vec<u8>> {
        let data = entity_data_from_type(&[ID as u8], version, &known(entity))?;
        Some(data[if version < V::V_1_8 { 4 } else { 1 }..].to_vec())
    }

    fn var_int(value: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.write_var_int(&VarInt(value as i32)).unwrap();
        out
    }

    #[test]
    fn boats_have_their_wood_before_1_21_2() {
        for (boat, version, expected) in [
            (&EntityType::SPRUCE_BOAT, V::V_1_9, vec![8, 1, 1, 0xFF]),
            (&EntityType::DARK_OAK_BOAT, V::V_1_18, vec![11, 1, 5, 0xFF]),
            (&EntityType::DARK_OAK_BOAT, V::V_1_21, vec![11, 1, 6, 0xFF]),
            (
                &EntityType::BAMBOO_CHEST_RAFT,
                V::V_1_21,
                vec![11, 1, 8, 0xFF],
            ),
        ] {
            assert_eq!(spawned(boat, version), Some(expected), "{version}");
        }
        assert_eq!(spawned(&EntityType::SPRUCE_BOAT, V::V_1_21_2), None);
        // 1.8 has only one
        assert_eq!(spawned(&EntityType::SPRUCE_BOAT, V::V_1_8), None);
    }

    #[test]
    fn kinds_of_one_entity_differ_by_their_data_before_1_11() {
        for (entity, version, expected) in [
            (&EntityType::DONKEY, V::V_1_7_6, vec![19, 1, 0x7F]),
            (&EntityType::MULE, V::V_1_10, vec![14, 1, 2, 0xFF]),
            (&EntityType::WITHER_SKELETON, V::V_1_8, vec![13, 1, 0x7F]),
            (&EntityType::STRAY, V::V_1_10, vec![12, 1, 2, 0xFF]),
            (&EntityType::HUSK, V::V_1_10, vec![13, 1, 6, 0xFF]),
            (&EntityType::ZOMBIE_VILLAGER, V::V_1_8, vec![13, 1, 0x7F]),
            (
                &EntityType::ELDER_GUARDIAN,
                V::V_1_8,
                vec![INT + 16, 0, 0, 0, 4, 0x7F],
            ),
        ] {
            assert_eq!(spawned(entity, version), Some(expected), "{version}");
            assert_eq!(spawned(entity, V::V_1_12_2), None);
        }
        // Not known yet
        assert_eq!(spawned(&EntityType::STRAY, V::V_1_9), None);
        assert_eq!(spawned(&EntityType::HUSK, V::V_1_9), None);

        let moving = t::guardian::DATA_ID_MOVING;
        assert_eq!(
            data(&EntityType::ELDER_GUARDIAN, moving, &[1], V::V_1_9),
            [11, 0, 6, 0xFF]
        );
    }

    #[test]
    fn anger_is_a_duration_before_1_21_11_and_a_flag_before_1_16() {
        let field = t::wolf::DATA_ANGER_END_TIME;
        let angry = |end_time: i64, version| {
            let mut value = Vec::new();
            value.write_var_long(&VarLong(end_time)).unwrap();
            data(&EntityType::WOLF, field, &value, version)
        };
        assert_eq!(angry(GAME_TIME + 20, V::V_1_21_9), [21, 1, 20, 0xFF]);
        assert_eq!(angry(GAME_TIME - 20, V::V_1_21_9), [21, 1, 0, 0xFF]);
        assert_eq!(angry(-1, V::V_1_16), [20, 1, 0, 0xFF]);
        assert_eq!(angry(GAME_TIME + 20, V::V_1_12_2), [13, 0, 2, 0xFF]);
        assert_eq!(angry(GAME_TIME + 20, V::V_1_8), [16, 2, 0x7F]);
        assert_eq!(angry(-1, V::V_1_8), [16, 0, 0x7F]);
    }

    #[test]
    fn an_angry_wolf_stays_angry_when_other_flags_change() {
        const TAMED: u8 = 0x04;
        let mut wolf = known(&EntityType::WOLF);
        let mut send = |field: TrackedData, value: &[u8]| {
            let id = field.r#type.id as u8;
            let current = [&[ID as u8, field.id.0, id], value, &[u8::MAX]].concat();
            set_entity_data_from_current(&current, V::V_1_12_2, &mut wolf).unwrap()[1..].to_vec()
        };
        // 1100 as a var long
        send(t::wolf::DATA_ANGER_END_TIME, &[0xCC, 0x08]);
        let flags = t::wolf::DATA_FLAGS_ID;
        assert_eq!(send(flags, &[TAMED]), [13, 0, TAMED | 2, 0xFF]);
        assert_eq!(
            send(t::wolf::DATA_ANGER_END_TIME, &[0]),
            [13, 0, TAMED, 0xFF]
        );
    }

    #[test]
    fn aggressive_mobs_raise_their_arms_before_1_14() {
        let flags = t::zombie::DATA_MOB_FLAGS_ID;
        let aggressive = |entity, version| data(entity, flags, &[4], version);
        assert_eq!(
            aggressive(&EntityType::ZOMBIE, V::V_1_12_2),
            [14, 6, 1, 11, 0, 4, 0xFF]
        );
        assert_eq!(
            aggressive(&EntityType::VINDICATOR, V::V_1_13_2),
            [12, 0, 1, 11, 0, 4, 0xFF]
        );
        assert_eq!(aggressive(&EntityType::ZOMBIE, V::V_1_14), [13, 0, 4, 0xFF]);
    }

    #[test]
    fn clouds_have_a_color_and_a_numbered_particle() {
        let cloud = |particle: Particle, options: &[u8], version| {
            let value = [&var_int(particle.to_id().into())[..], options].concat();
            let field = t::area_effect_cloud::DATA_PARTICLE;
            data(&EntityType::AREA_EFFECT_CLOUD, field, &value, version)
        };
        let color = [0xFF, 0, 0, 0x7F];
        assert_eq!(
            cloud(Particle::EntityEffect, &color, V::V_1_12_2),
            [7, 1, 0x7F, 9, 1, 15, 10, 1, 0, 11, 1, 0, 0xFF]
        );
        assert_eq!(
            cloud(Particle::EntityEffect, &color, V::V_1_20_3)[..3],
            [9, 1, 0x7F]
        );
        // Gravel is block 13
        let gravel = var_int(Block::GRAVEL.default_state.id.as_u16().into());
        assert_eq!(
            cloud(Particle::Block, &gravel, V::V_1_12_2),
            [9, 1, 37, 10, 1, 13, 11, 1, 0, 0xFF]
        );
    }

    #[test]
    fn animals_have_the_older_type() {
        let brown = |version| {
            data(
                &EntityType::MOOSHROOM,
                t::mooshroom::DATA_TYPE,
                &[1],
                version,
            )
        };
        assert_eq!(brown(V::V_1_14), b"\x0F\x03\x05brown\xFF");
        assert_eq!(brown(V::V_1_21_4), b"\x11\x04\x05brown\xFF");
        assert_eq!(brown(V::V_1_21_5), [17, 1, 1, 0xFF]);

        let siamese = current_names("cat_variant").unwrap();
        let siamese = siamese.iter().position(|name| *name == "siamese").unwrap();
        let cat = |version| {
            data(
                &EntityType::CAT,
                t::cat::DATA_VARIANT_ID,
                &[siamese as u8],
                version,
            )
        };
        assert_eq!(cat(V::V_1_13_2), [15, 1, 3, 0xFF]);
        assert_eq!(cat(V::V_1_8), [18, 3, 0x7F]);

        let health = 8.0f32.to_be_bytes();
        let wolf = data(
            &EntityType::WOLF,
            t::wolf::DATA_HEALTH_ID,
            &health,
            V::V_1_14,
        );
        assert_eq!(
            wolf,
            [&[17, 2][..], &health, &[8, 2], &health, &[0xFF]].concat()
        );
    }

    #[test]
    fn minecarts_have_two_fields_for_a_block_before_1_21_5() {
        let field = t::minecart::DATA_ID_CUSTOM_DISPLAY_BLOCK;
        assert_eq!(field.r#type.id, MetaDataType::OPTIONAL_BLOCK_STATE.id);
        let red_sand = var_int(Block::RED_SAND.default_state.id.as_u16().into());
        let cart = |value: &[u8], version| data(&EntityType::MINECART, field, value, version);
        // Block 12 with metadata 1
        let packed = var_int((1 << 12) + 12);
        assert_eq!(
            cart(&red_sand, V::V_1_12_2),
            [&[9, 1][..], &packed, &[11, 6, 1, 0xFF]].concat()
        );
        assert_eq!(
            cart(&red_sand, V::V_1_7_6),
            [INT + 20, 0, 1, 0, 12, 22, 1, 0x7F]
        );
        assert_eq!(cart(&[0], V::V_1_21_4), [11, 1, 0, 13, 8, 0, 0xFF]);
    }
}
