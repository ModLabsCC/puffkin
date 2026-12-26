//! Vanilla `AttributeModifierIdFix` and `JukeboxTicksSinceSongStartedFix` (data version 3945).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext,
    fixes::util::{
        Node, compound_mut, compounds_mut, has_namespaced_id, rename_and_fix, rename_field, walk,
    },
};

/// Vanilla's modifiers by their UUID.
const IDS: [(u128, &str); 39] = [
    (
        0x7365_65d2_e1a7_403d_a3f8_1aeb_3e30_2542,
        "creative_mode_block_range",
    ),
    (
        0x9849_1ef6_97b1_4584_ae82_71a8_cc85_cf73,
        "creative_mode_entity_range",
    ),
    (0x91ae_aa56_376b_4498_935b_2f7f_6807_0635, "effect.speed"),
    (0x7107_de5e_7ce8_4030_940e_514c_1f16_0890, "effect.slowness"),
    (0xaf8b_6e3f_3328_4c0a_aa36_5ba2_bb9d_bef3, "effect.haste"),
    (
        0x55fc_ed67_e92a_486e_9800_b47f_202c_4386,
        "effect.mining_fatigue",
    ),
    (0x648d_7064_6a60_4f59_8abe_c2c2_3a6d_d7a9, "effect.strength"),
    (
        0xc010_5bf3_aef8_46b0_9ebc_9294_3757_ccbe,
        "effect.jump_boost",
    ),
    (0x2265_3b89_116e_49dc_9b6b_9971_489b_5be5, "effect.weakness"),
    (
        0x5d6f_0ba2_1186_46ac_b896_c61c_5cee_99cc,
        "effect.health_boost",
    ),
    (
        0xeae2_9cf0_701e_4ed6_883a_96f7_98f3_dab5,
        "effect.absorption",
    ),
    (0x03c3_c89d_7037_4b42_869f_b146_bcb6_4d2e, "effect.luck"),
    (0xcc5a_f142_2bd2_4215_b636_2605_aed1_1727, "effect.unluck"),
    (0x6555_be74_63b3_41f1_a245_7783_3b3c_2562, "evil"),
    (0x1eaf_83ff_7207_4596_b37a_d7a0_7b3e_c4ce, "powder_snow"),
    (0x662a_6b8d_da3e_4c1c_8813_96ea_6097_278d, "sprinting"),
    (0x020e_0dfb_87ae_4653_9556_8310_10e2_91a0, "attacking"),
    (0x766b_fa64_11f3_11ea_8d71_362b_9e15_5667, "baby"),
    (0x7e02_92f2_9434_48d5_a29f_9583_af7d_f27f, "covered"),
    (0x9e36_2924_01de_4ddd_a2b2_d0f7_a405_a174, "suffocating"),
    (0x5cd1_7e52_a79a_43d3_a529_90fd_e04b_181e, "drinking"),
    (0xb976_6b59_9566_4402_bc1f_2ee2_a276_d836, "baby"),
    (0x4945_5a49_7ec5_45ba_b886_3b90_b23a_1718, "attacking"),
    (0x845d_b27c_c624_495f_8c9f_6020_a9a5_8b6b, "armor.boots"),
    (0xd849_9b04_0e66_4726_ab29_6446_9d73_4e0d, "armor.leggings"),
    (
        0x9f3d_476d_c118_4544_8365_6484_6904_b48e,
        "armor.chestplate",
    ),
    (0x2ad3_f246_fee1_4e67_b886_69fd_380b_b150, "armor.helmet"),
    (0xc1c7_2771_8b8e_ba4a_ace0_81a9_3c89_28b2, "armor.body"),
    (
        0xb572_ecd2_ac0c_4071_abde_9594_af07_2a37,
        "enchantment.fire_protection",
    ),
    (
        0x40a9_968f_5c66_4e2f_b7f4_2ec2_f4b3_e450,
        "enchantment.blast_protection",
    ),
    (
        0x07a6_5791_f64d_4e79_86c7_f839_32f0_07ec,
        "enchantment.respiration",
    ),
    (
        0x60b1_b7db_fffd_4ad0_817c_d6c6_a93d_8a45,
        "enchantment.aqua_affinity",
    ),
    (
        0x11dc_269a_4476_46c0_aff3_9e17_d7eb_6801,
        "enchantment.depth_strider",
    ),
    (
        0x87f4_6a96_686f_4796_b035_22e1_6ee9_e038,
        "enchantment.soul_speed",
    ),
    (
        0xb971_6dbd_50df_4080_850e_7034_7d24_e687,
        "enchantment.soul_speed",
    ),
    (
        0x9243_7d00_c3a7_4f2e_8f6c_1f21_585d_5dd0,
        "enchantment.swift_sneak",
    ),
    (
        0x5d3d_087b_debe_4037_b53e_d84f_3ff5_1f17,
        "enchantment.sweeping_edge",
    ),
    (
        0x3ceb_37c0_db62_46b5_bd02_7854_57b0_1d96,
        "enchantment.efficiency",
    ),
    (
        0xcb3f_55d3_645c_4f38_a497_9c13_a33d_b5cf,
        "base_attack_damage",
    ),
];
const BASE_ATTACK_SPEED: (u128, &str) = (
    0xfa23_3e1c_4180_4865_b01b_bcce_9785_aca3,
    "base_attack_speed",
);

/// Modifiers with random UUIDs by their name.
const NAMES: [(&str, &str); 5] = [
    ("Random spawn bonus", "random_spawn_bonus"),
    ("Random zombie-spawn bonus", "zombie_random_spawn_bonus"),
    ("Leader zombie bonus", "leader_zombie_bonus"),
    (
        "Zombie reinforcement callee charge",
        "reinforcement_callee_charge",
    ),
    (
        "Zombie reinforcement caller charge",
        "reinforcement_caller_charge",
    ),
];

const OPERATIONS: [&str; 3] = ["add_value", "add_multiplied_base", "add_multiplied_total"];

const MODIFIER_FIELDS: [(&str, &str); 3] =
    [("UUID", "uuid"), ("Name", "name"), ("Amount", "amount")];

fn ids() -> impl Iterator<Item = (u128, &'static str)> {
    IDS.into_iter().chain([BASE_ATTACK_SPEED])
}

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::Components(components) => {
            if let Some(modifiers) = compound_mut(components, "minecraft:attribute_modifiers") {
                rename_and_fix(modifiers, "modifiers", "modifiers", name_modifiers);
            }
        }
        Node::Entity(entity) => {
            rename_field(entity, "Attributes", "attributes");
            for attribute in compounds_mut(entity, "attributes") {
                rename_field(attribute, "Name", "id");
                rename_field(attribute, "Base", "base");
                rename_field(attribute, "Modifiers", "modifiers");
                for modifier in compounds_mut(attribute, "modifiers") {
                    for (old, new) in MODIFIER_FIELDS {
                        rename_field(modifier, old, new);
                    }
                    rename_and_fix(modifier, "Operation", "operation", |operation| {
                        let operation = operation
                            .as_numeric_int()
                            .and_then(|operation| usize::try_from(operation).ok())
                            .and_then(|operation| OPERATIONS.get(operation));
                        NbtTag::String((*operation.unwrap_or(&"invalid")).into())
                    });
                }
                rename_and_fix(attribute, "modifiers", "modifiers", name_modifiers);
            }
        }
        Node::BlockEntity(data) if has_namespaced_id(data, "minecraft:jukebox") => {
            let ticks = data.get_numeric_long("TickCount").unwrap_or(0)
                - data.get_numeric_long("RecordStartTick").unwrap_or(0);
            for key in ["IsPlaying", "TickCount", "RecordStartTick"] {
                data.child_tags.remove(key);
            }
            if ticks > 0 {
                data.put_long("ticks_since_song_started", ticks);
            }
        }
        _ => {}
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::Components(components) => {
            if let Some(modifiers) = compound_mut(components, "minecraft:attribute_modifiers") {
                for modifier in compounds_mut(modifiers, "modifiers") {
                    number_modifier(modifier);
                }
            }
        }
        Node::Entity(entity) => {
            rename_field(entity, "attributes", "Attributes");
            for attribute in compounds_mut(entity, "Attributes") {
                rename_field(attribute, "id", "Name");
                rename_field(attribute, "base", "Base");
                rename_field(attribute, "modifiers", "Modifiers");
                for modifier in compounds_mut(attribute, "Modifiers") {
                    number_modifier(modifier);
                    for (old, new) in MODIFIER_FIELDS {
                        rename_field(modifier, new, old);
                    }
                    rename_and_fix(modifier, "operation", "Operation", |operation| {
                        let operation = OPERATIONS
                            .iter()
                            .position(|name| Some(*name) == operation.extract_string());
                        NbtTag::Int(operation.unwrap_or(0) as i32)
                    });
                }
            }
        }
        Node::BlockEntity(data) if has_namespaced_id(data, "minecraft:jukebox") => {
            if let Some(ticks) = data.child_tags.remove("ticks_since_song_started") {
                data.put("TickCount", ticks);
                data.put_long("RecordStartTick", 0);
                data.put_bool("IsPlaying", true);
            }
        }
        _ => {}
    });
}

/// Gives modifiers an id instead of a UUID and name. Ones with the same id become one.
fn name_modifiers(modifiers: NbtTag) -> NbtTag {
    let NbtTag::List(modifiers) = modifiers else {
        return modifiers;
    };
    let mut converted: Vec<(String, NbtCompound)> = Vec::new();
    for modifier in modifiers {
        let NbtTag::Compound(mut modifier) = modifier else {
            continue;
        };
        let uuid = modifier.get_uuid("uuid");
        let name = modifier.get_string("name").unwrap_or_default();
        let by_uuid = uuid.and_then(|uuid| ids().find(|(known, _)| *known == uuid.as_u128()));
        let by_name = NAMES.into_iter().find(|(known, _)| *known == name);
        let id = match (by_uuid, by_name, uuid) {
            (Some((_, id)), _, _) | (None, Some((_, id)), _) => format!("minecraft:{id}"),
            (None, None, Some(uuid)) => format!("minecraft:{uuid}"),
            (None, None, None) => "minecraft:unknown".to_string(),
        };
        let existing = converted.iter_mut().find(|(known, _)| *known == id);
        if by_uuid.is_none()
            && by_name.is_some()
            && let Some((_, existing)) = existing
        {
            let amount =
                |modifier: &NbtCompound| modifier.get_numeric_double("amount").unwrap_or(0.0);
            existing.put_double("amount", amount(existing) + amount(&modifier));
            continue;
        }
        modifier.put_string("id", id.clone());
        modifier.child_tags.remove("uuid");
        modifier.child_tags.remove("name");
        match converted.iter_mut().find(|(known, _)| *known == id) {
            Some((_, existing)) => *existing = modifier,
            None => converted.push((id, modifier)),
        }
    }
    let modifiers = converted.into_iter();
    NbtTag::List(
        modifiers
            .map(|(_, modifier)| NbtTag::Compound(modifier))
            .collect(),
    )
}

/// The UUID and name for an id. Other ids get a UUID made from their name.
fn number_modifier(modifier: &mut NbtCompound) {
    let Some(NbtTag::String(id)) = modifier.child_tags.remove("id") else {
        return;
    };
    let path = id.strip_prefix("minecraft:").unwrap_or(&id);
    let known = ids().find(|(_, known)| *known == path);
    let name = NAMES.iter().find(|(_, known)| *known == path);
    let uuid = known.map_or_else(
        || path.parse().unwrap_or_else(|_| uuid_of(path)),
        |(uuid, _)| uuid::Uuid::from_u128(uuid),
    );
    modifier.put_uuid("uuid", uuid);
    modifier.put_string("name", name.map_or(path, |(name, _)| *name).to_string());
}

/// Always the same UUID for a name, from two rounds of FNV-1a.
fn uuid_of(name: &str) -> uuid::Uuid {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    let hash = name.bytes().fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u128::from(byte)).wrapping_mul(PRIME)
    });
    uuid::Uuid::from_u128(hash)
}
