use puffkin_nbt::compound::NbtCompound;

use crate::{DataFixType, FixContext};

pub mod util;
mod v3568_mob_effect_ids;
mod v3683_primed_tnt_block_state;
mod v3685_projectile_stored_item;
mod v3692_short_grass;
mod v3800_turtle_scute;
mod v3803_sweeping_edge;
mod v3808_body_armor_item;
mod v3809_chested_horse_slots;
mod v3812_wolf_health;
mod v3813_block_pos_format;
mod v3814_jump_strength;
mod v3818_area_effect_cloud_potion;
mod v3818_banner_patterns;
mod v3818_beehive_fields;
mod v3818_item_components;
mod v3818_particles;
mod v3818_tipped_arrow;
mod v3820_player_head_profile;
mod v3825_item_names;
mod v3828_empty_trade_item;
mod v3833_empty_brushable_item;
mod v3945_attribute_modifier_ids;
mod v4054_ominous_banner_rarity;
mod v4055_attribute_prefixes;
mod v4059_food_to_consumable;
mod v4064_damage_resistant;
mod v4067_boat_split;
mod v4068_lock_predicates;
mod v4081_salmon_size;
mod v4173_tnt_minecart_fuse;
mod v4175_custom_model_data;
mod v4176_invalid_locks;
mod v4181_furnace_burn_time;
mod v4187_follow_range;
mod v4290_text_nbt;
mod v4291_legacy_hover_events;
mod v4292_text_events;
mod v4293_drop_chances;
mod v4294_creaking_heart_state;
mod v4296_area_effect_cloud_duration;
mod v4299_item_variants;
mod v4300_saddle_slot;
mod v4301_equipment;
mod v4303_fall_distance;
mod v4306_thrown_potions;
mod v4307_tooltip_display;
mod v4314_inline_block_pos;
mod v4420_area_effect_cloud_particle;
mod v4541_iron_chain;
mod v4649_trident_animation;
mod v4763_villager_data_finalized;
mod v4766_day_time_to_clock;
mod v4771_level_dat_difficulty;
mod v4885_remove_bed_block_entity;
mod v4888_rename_nameplate_to_name_tag;
mod v4996_pot_decorations;
mod v5002_signs_op_flag;
mod v5006_block_state_field_names;
mod v5007_swing_animation_split;
mod v5008_explorer_map_and_map_color;
mod v5009_blending_data_heights;
mod v5012_rename_explorer_maps;
mod v5013_merge_terrain_status;
mod v5014_remove_block_transformer;
mod v5016_unfilled_buried_treasure_map;
mod v5116_move_noise_biomes;
mod v5122_blending_data;
mod v5123_fluid_rename;
mod v5125_default_component_sound_remainder;
mod v5138_clear_level_chunk_heightmaps;

type Fix = fn(DataFixType, &mut NbtCompound, &FixContext<'_>);

pub struct DataFixEntry {
    pub version: i32,
    pub apply: Fix,
    /// Back to the layout from before the fix, for clients that still use it. Fixes without one
    /// don't change what those clients can read.
    pub revert: Option<Fix>,
}

impl DataFixEntry {
    const fn new(version: i32, apply: Fix) -> Self {
        Self {
            version,
            apply,
            revert: None,
        }
    }

    const fn or_back(mut self, revert: Fix) -> Self {
        self.revert = Some(revert);
        self
    }
}

/// Registered vanilla data fixers in ascending data version order, starting after 1.20. Up to
/// 1.21.11 (data version 4671) only what block entities, entities and items need.
pub const FIXES: &[DataFixEntry] = &[
    DataFixEntry::new(3568, v3568_mob_effect_ids::apply).or_back(v3568_mob_effect_ids::revert),
    DataFixEntry::new(3683, v3683_primed_tnt_block_state::apply)
        .or_back(v3683_primed_tnt_block_state::revert),
    DataFixEntry::new(3685, v3685_projectile_stored_item::apply)
        .or_back(v3685_projectile_stored_item::revert),
    DataFixEntry::new(3692, v3692_short_grass::apply).or_back(v3692_short_grass::revert),
    DataFixEntry::new(3800, v3800_turtle_scute::apply).or_back(v3800_turtle_scute::revert),
    DataFixEntry::new(3803, v3803_sweeping_edge::apply).or_back(v3803_sweeping_edge::revert),
    DataFixEntry::new(3808, v3808_body_armor_item::apply).or_back(v3808_body_armor_item::revert),
    DataFixEntry::new(3809, v3809_chested_horse_slots::apply)
        .or_back(v3809_chested_horse_slots::revert),
    DataFixEntry::new(3812, v3812_wolf_health::apply),
    DataFixEntry::new(3813, v3813_block_pos_format::apply).or_back(v3813_block_pos_format::revert),
    DataFixEntry::new(3814, v3814_jump_strength::apply).or_back(v3814_jump_strength::revert),
    DataFixEntry::new(3818, v3818_beehive_fields::apply).or_back(v3818_beehive_fields::revert),
    DataFixEntry::new(3818, v3818_banner_patterns::apply).or_back(v3818_banner_patterns::revert),
    DataFixEntry::new(3818, v3818_tipped_arrow::apply).or_back(v3818_tipped_arrow::revert),
    DataFixEntry::new(3818, v3818_particles::apply).or_back(v3818_particles::revert),
    DataFixEntry::new(3818, v3818_item_components::apply).or_back(v3818_item_components::revert),
    DataFixEntry::new(3818, v3818_area_effect_cloud_potion::apply)
        .or_back(v3818_area_effect_cloud_potion::revert),
    DataFixEntry::new(3820, v3820_player_head_profile::apply)
        .or_back(v3820_player_head_profile::revert),
    DataFixEntry::new(3825, v3825_item_names::apply).or_back(v3825_item_names::revert),
    DataFixEntry::new(3828, v3828_empty_trade_item::apply),
    DataFixEntry::new(3833, v3833_empty_brushable_item::apply),
    DataFixEntry::new(3945, v3945_attribute_modifier_ids::apply)
        .or_back(v3945_attribute_modifier_ids::revert),
    DataFixEntry::new(4054, v4054_ominous_banner_rarity::apply),
    DataFixEntry::new(4055, v4055_attribute_prefixes::apply)
        .or_back(v4055_attribute_prefixes::revert),
    DataFixEntry::new(4059, v4059_food_to_consumable::apply)
        .or_back(v4059_food_to_consumable::revert),
    DataFixEntry::new(4064, v4064_damage_resistant::apply).or_back(v4064_damage_resistant::revert),
    DataFixEntry::new(4067, v4067_boat_split::apply).or_back(v4067_boat_split::revert),
    DataFixEntry::new(4068, v4068_lock_predicates::apply).or_back(v4068_lock_predicates::revert),
    DataFixEntry::new(4081, v4081_salmon_size::apply),
    DataFixEntry::new(4173, v4173_tnt_minecart_fuse::apply)
        .or_back(v4173_tnt_minecart_fuse::revert),
    DataFixEntry::new(4175, v4175_custom_model_data::apply)
        .or_back(v4175_custom_model_data::revert),
    DataFixEntry::new(4176, v4176_invalid_locks::apply),
    DataFixEntry::new(4181, v4181_furnace_burn_time::apply)
        .or_back(v4181_furnace_burn_time::revert),
    DataFixEntry::new(4187, v4187_follow_range::apply),
    DataFixEntry::new(4290, v4290_text_nbt::apply).or_back(v4290_text_nbt::revert),
    DataFixEntry::new(4291, v4291_legacy_hover_events::apply),
    DataFixEntry::new(4292, v4292_text_events::apply).or_back(v4292_text_events::revert),
    DataFixEntry::new(4293, v4293_drop_chances::apply).or_back(v4293_drop_chances::revert),
    DataFixEntry::new(4294, v4294_creaking_heart_state::apply)
        .or_back(v4294_creaking_heart_state::revert),
    DataFixEntry::new(4296, v4296_area_effect_cloud_duration::apply),
    DataFixEntry::new(4299, v4299_item_variants::apply).or_back(v4299_item_variants::revert),
    DataFixEntry::new(4300, v4300_saddle_slot::apply).or_back(v4300_saddle_slot::revert),
    DataFixEntry::new(4301, v4301_equipment::apply).or_back(v4301_equipment::revert),
    DataFixEntry::new(4303, v4303_fall_distance::apply).or_back(v4303_fall_distance::revert),
    DataFixEntry::new(4306, v4306_thrown_potions::apply).or_back(v4306_thrown_potions::revert),
    DataFixEntry::new(4307, v4307_tooltip_display::apply).or_back(v4307_tooltip_display::revert),
    DataFixEntry::new(4314, v4314_inline_block_pos::apply).or_back(v4314_inline_block_pos::revert),
    DataFixEntry::new(4420, v4420_area_effect_cloud_particle::apply)
        .or_back(v4420_area_effect_cloud_particle::revert),
    DataFixEntry::new(4541, v4541_iron_chain::apply).or_back(v4541_iron_chain::revert),
    DataFixEntry::new(4649, v4649_trident_animation::apply)
        .or_back(v4649_trident_animation::revert),
    DataFixEntry::new(4763, v4763_villager_data_finalized::apply),
    DataFixEntry::new(4766, v4766_day_time_to_clock::apply),
    DataFixEntry::new(4771, v4771_level_dat_difficulty::apply),
    DataFixEntry::new(4885, v4885_remove_bed_block_entity::apply),
    DataFixEntry::new(4888, v4888_rename_nameplate_to_name_tag::apply)
        .or_back(v4888_rename_nameplate_to_name_tag::revert),
    DataFixEntry::new(4996, v4996_pot_decorations::apply).or_back(v4996_pot_decorations::revert),
    DataFixEntry::new(5002, v5002_signs_op_flag::apply),
    DataFixEntry::new(5006, v5006_block_state_field_names::apply)
        .or_back(v5006_block_state_field_names::revert),
    DataFixEntry::new(5007, v5007_swing_animation_split::apply)
        .or_back(v5007_swing_animation_split::revert),
    DataFixEntry::new(5008, v5008_explorer_map_and_map_color::apply)
        .or_back(v5008_explorer_map_and_map_color::revert),
    DataFixEntry::new(5009, v5009_blending_data_heights::apply),
    DataFixEntry::new(5012, v5012_rename_explorer_maps::apply)
        .or_back(v5012_rename_explorer_maps::revert),
    DataFixEntry::new(5013, v5013_merge_terrain_status::apply),
    DataFixEntry::new(5014, v5014_remove_block_transformer::apply),
    DataFixEntry::new(5016, v5016_unfilled_buried_treasure_map::apply),
    DataFixEntry::new(5116, v5116_move_noise_biomes::apply),
    DataFixEntry::new(5122, v5122_blending_data::apply),
    DataFixEntry::new(5123, v5123_fluid_rename::apply),
    DataFixEntry::new(5125, v5125_default_component_sound_remainder::apply),
    DataFixEntry::new(5138, v5138_clear_level_chunk_heightmaps::apply),
];
