//! The functions of the built-in `GameTest`s.

#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![allow(clippy::significant_drop_in_scrutinee)]
// Not warn event sending macros
#![allow(unused_labels, deprecated)]

mod allay_interaction;
mod block_placement_parity;
mod block_tuning_and_invert;
mod brewing_stand;
mod bubble_columns;
mod buttons_levers_plates_variants;
mod commands_and_entities_extended;
mod commands_and_gamemode;
mod comparators_extended;
mod composter_and_cauldron;
mod containers_and_commands;
mod containers_and_hoppers_extended;
mod custom_biomes;
mod custom_containers;
mod custom_items;
mod custom_mobs;
mod dispenser_utilities;
mod dispensers_and_crafters;
mod dispensers_and_droppers_extended;
mod doors_and_gates;
mod doors_trapdoors_gates_variants;
mod enchantments;
mod entities_and_ai;
mod fluids_and_sponge;
mod fox;
mod furnace_smelting;
mod ghast;
mod goat;
mod golems;
mod guardian;
mod lamps_bulbs_and_noteblocks_extended;
mod leashed_bucket;
mod loot_tables;
mod note_and_comparators;
mod piglin;
mod pistons;
mod pistons_extended;
mod plants_and_support_blocks;
mod polar_bear;
mod rails;
mod rails_and_fluids_extended;
mod redstone_computers;
mod redstone_contraptions;
mod redstone_gates;
mod redstone_inputs;
mod redstone_lamps_and_bulbs;
mod redstone_logic_circuits;
mod redstone_observer;
mod redstone_parity;
mod redstone_wire_and_power;
mod scaffolding;
mod sculk_shrieker;
mod sheep_shearing;
mod sign_authorization;
mod silverfish;
mod simulated_player;
mod slime;
mod snow_golem_interaction;
mod target_and_projectiles;
mod tripwire;
mod vindicator;
mod walls_stairs_and_shapes;
mod wolf;
mod world_interaction;
mod zoglin;

use std::{
    fmt::Display,
    sync::{Arc, Once},
};

use puffkin_gametest::{GameTestContext, GameTestError, GameTestResult, register_test_function};

use puffkin_core::{
    plugin::{EventRwHandler, Payload, PluginManager, api::events::EventPriority},
    server::server_test_manager::server_world,
};
use puffkin_data::{item::Item, item_stack::ItemStack};
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, IngredientComponents, OwnedRecipeIngredient, OwnedRecipeResult, StackIngredient,
};
use puffkin_util::math::position::BlockPos;

struct TestEventHandlers {
    manager: Arc<PluginManager>,
    source: String,
}

impl TestEventHandlers {
    /// `test` is something that no other test has, such as the ID of an entity.
    fn new(manager: &Arc<PluginManager>, test: impl Display) -> Self {
        Self {
            manager: manager.clone(),
            source: format!("puffkin:gametest:{test}"),
        }
    }

    /// Handlers for the block at `pos` of `test`.
    fn of(test: &GameTestContext, pos: &BlockPos) -> GameTestResult<Self> {
        let server = server_world(test)?
            .server
            .upgrade()
            .ok_or_else(|| GameTestError::World("Server stopped".to_string()))?;
        Ok(Self::new(&server.plugin_manager, test.absolute_pos(pos)))
    }

    fn register<E: Payload + 'static>(&self, handler: Arc<impl EventRwHandler<E> + 'static>) {
        self.manager
            .register_blocking(handler, EventPriority::Normal, Some(self.source.clone()));
    }
}

impl Drop for TestEventHandlers {
    fn drop(&mut self) {
        self.manager.unregister_handlers(&self.source);
    }
}

/// Adds a recipe that no other test notices, because it needs items with the name "Test".
fn add_test_recipe(test: &GameTestContext, recipe: DynamicRecipe) -> GameTestResult<()> {
    let server = server_world(test)?
        .server
        .upgrade()
        .ok_or_else(|| GameTestError::World("Server stopped".to_string()))?;
    server.recipe_manager.add_recipe(recipe);
    Ok(())
}

fn test_ingredient(item: &'static Item, count: u8) -> OwnedRecipeIngredient {
    let mut named = ItemStack::new(1, item);
    named.set_custom_name("Test".to_owned());
    OwnedRecipeIngredient::Stack(Box::new(StackIngredient {
        items: OwnedRecipeIngredient::Simple(item.full_name().into_owned()),
        count,
        components: Some(IngredientComponents::Of(named)),
    }))
}

fn test_result(item: &str) -> OwnedRecipeResult {
    OwnedRecipeResult {
        item_id: item.to_owned(),
        count: 1,
        stack: None,
    }
}

/// Puts items for [`add_test_recipe`] into a container.
async fn set_test_items(
    test: &GameTestContext,
    pos: &BlockPos,
    slot: usize,
    item: &str,
    count: u8,
) -> GameTestResult<()> {
    let command = format!(
        "item replace block ~ ~ ~ container.{slot} with {item}[minecraft:custom_name=\"Test\"] {count}"
    );
    test.execute_command(pos, &command).await?;
    Ok(())
}

static REGISTER_BUILTIN_TEST_FUNCTIONS: Once = Once::new();

#[expect(
    clippy::too_many_lines,
    reason = "registers all built-in test functions in one call_once table"
)]
pub fn ensure_builtin_test_functions_registered() {
    REGISTER_BUILTIN_TEST_FUNCTIONS.call_once(|| {
        register_test_function("puffkin:shrieker_preserves_placed_state", sculk_shrieker::test_shrieker_preserves_placed_state);
        register_test_function("puffkin:shrieker_vibration_and_duration", sculk_shrieker::test_shrieker_vibration_and_duration);
        register_test_function("puffkin:allay_interaction", allay_interaction::test_allay_interaction);
        register_test_function("puffkin:fox_eating_pickup_and_death_drop", fox::test_fox_eating_pickup_and_death_drop);
        register_test_function("puffkin:fox_berry_harvesting_and_bush_immunity", fox::test_fox_berry_harvesting_and_bush_immunity);
        register_test_function("puffkin:fox_trust_and_breeding_inheritance", fox::test_fox_trust_and_breeding_inheritance);
        register_test_function("puffkin:fox_defends_trusted_player_from_arrow", fox::test_fox_defends_trusted_player_from_arrow);
        register_test_function("puffkin:fox_defends_trusted_player_from_wind_charge", fox::test_fox_defends_trusted_player_from_wind_charge);
        register_test_function("puffkin:ghast_dies_to_reflected_fireball", ghast::test_ghast_dies_to_reflected_fireball);
        register_test_function("puffkin:ghast_does_not_fly_into_the_ground", ghast::test_ghast_does_not_fly_into_the_ground);
        register_test_function("puffkin:goat_milking_adult_and_baby", goat::test_goat_milking_adult_and_baby);
        register_test_function("puffkin:goat_rams_target_with_damage_and_knockback", goat::test_goat_rams_target_with_damage_and_knockback);
        register_test_function("puffkin:goat_snaps_horn_on_block", goat::test_goat_snaps_horn_on_block);
        register_test_function("puffkin:guardian_beam_hurts_squid", guardian::test_guardian_beam_hurts_squid);
        register_test_function("puffkin:guardian_thorns_hurt_a_melee_attacker", guardian::test_guardian_thorns_hurt_a_melee_attacker);
        register_test_function("puffkin:polar_bear_cub_defense_and_target_lifecycle", polar_bear::test_polar_bear_cub_defense_and_target_lifecycle);
        register_test_function("puffkin:magma_cube_leaps_in_lava", slime::test_magma_cube_leaps_in_lava);
        register_test_function("puffkin:slime_hurts_iron_golem_on_contact", slime::test_slime_hurts_iron_golem_on_contact);
        register_test_function("puffkin:slime_scales_in_place", slime::test_slime_scales_in_place);
        register_test_function("puffkin:slime_splits_into_named_halves", slime::test_slime_splits_into_named_halves);
        register_test_function("puffkin:trial_spawner_loads_slime_data", slime::test_trial_spawner_loads_slime_data);
        register_test_function("puffkin:vindicator_johnny_attacks_non_player_mobs", vindicator::test_vindicator_johnny_attacks_non_player_mobs);
        register_test_function("puffkin:vindicator_without_johnny_name_leaves_mobs_alone", vindicator::test_vindicator_without_johnny_name_leaves_mobs_alone);
        register_test_function("puffkin:vindicator_ignores_baby_villager", vindicator::test_vindicator_ignores_baby_villager);
        register_test_function("puffkin:vindicator_ignores_dropped_items", vindicator::test_vindicator_ignores_dropped_items);
        register_test_function("puffkin:wolf_armor", wolf::test_wolf_armor);
        register_test_function("puffkin:data_pack_enchantment", enchantments::test_data_pack_enchantment);
        register_test_function("puffkin:data_pack_biomes", custom_biomes::test_data_pack_biomes);
        register_test_function("puffkin:data_pack_items", custom_items::test_data_pack_items);
        register_test_function("puffkin:data_pack_mobs", custom_mobs::test_data_pack_mobs);
        register_test_function("puffkin:shearing_tool_loot_and_item_events", sheep_shearing::test_shearing_tool_loot_and_item_events);
        register_test_function("puffkin:shears_max_vine_age_and_fire_item_events", sheep_shearing::test_shears_max_vine_age_and_fire_item_events);
        register_test_function("puffkin:sign_authorization_click_commands_and_applicators", sign_authorization::test_sign_authorization_click_commands_and_applicators);
        register_test_function("puffkin:block_tuning_and_invert", block_tuning_and_invert::test_block_tuning_and_invert);
        register_test_function("puffkin:commands_gamemode_give_setblock", commands_and_gamemode::test_commands_gamemode_give_setblock);
        register_test_function("puffkin:team_join_moves_membership", commands_and_gamemode::test_team_join_moves_membership);
        register_test_function("puffkin:spreadplayers_lands_under_height_limit", commands_and_gamemode::test_spreadplayers_lands_under_height_limit);
        register_test_function("puffkin:spreadplayers_respects_teams", commands_and_gamemode::test_spreadplayers_respects_teams);
        register_test_function("puffkin:list_counts_visible_simulated_players", commands_and_gamemode::test_list_counts_visible_simulated_players);
        register_test_function("puffkin:ban_ip_rejects_simulated_players", commands_and_gamemode::test_ban_ip_rejects_simulated_players);
        register_test_function("puffkin:experience_add_negative_levels", commands_and_gamemode::test_experience_add_negative_levels);
        register_test_function("puffkin:nested_execute_cannot_flood_summons", commands_and_gamemode::test_nested_execute_cannot_flood_summons);
        register_test_function("puffkin:loot_entity_context_and_nested_tables", loot_tables::test_loot_entity_context_and_nested_tables);
        register_test_function("puffkin:simulated_player_lifecycle", simulated_player::test_simulated_player_lifecycle);
        register_test_function("puffkin:simulated_player_actions", simulated_player::test_simulated_player_actions);
        register_test_function("puffkin:player_finds_ground_by_itself", simulated_player::test_player_finds_ground_by_itself);
        register_test_function("puffkin:fed_player_heals_nine_ticks_after_hit", simulated_player::test_fed_player_heals_nine_ticks_after_hit);
        register_test_function("puffkin:simulated_player_is_ephemeral", simulated_player::test_simulated_player_is_ephemeral);
        register_test_function("puffkin:simulated_player_slot_change_stops_item_use", simulated_player::test_simulated_player_slot_change_stops_item_use);
        register_test_function("puffkin:world_block_use_and_break", world_interaction::test_world_block_use_and_break);
        register_test_function("puffkin:spawner_egg_and_mining", world_interaction::test_spawner_egg_and_mining);
        register_test_function("puffkin:water_potion_douses_fires", world_interaction::test_water_potion_douses_fires);
        register_test_function("puffkin:respawn_anchor_explosion_leaves_fire", world_interaction::test_respawn_anchor_explosion_leaves_fire);
        register_test_function("puffkin:mining_snow_layers_drops_loot", world_interaction::test_mining_snow_layers_drops_loot);
        register_test_function("puffkin:mining_infested_stone_releases_silverfish", world_interaction::test_mining_infested_stone_releases_silverfish);
        register_test_function("puffkin:silverfish_merges_with_deepslate", silverfish::test_silverfish_merges_with_deepslate);
        register_test_function("puffkin:silverfish_wakes_friends", |test| silverfish::test_silverfish_wakes_friends(test, true));
        register_test_function("puffkin:silverfish_wakes_friends_without_griefing", |test| silverfish::test_silverfish_wakes_friends(test, false));
        register_test_function("puffkin:beacon_payment", world_interaction::test_beacon_payment);
        register_test_function("puffkin:shulker_box_open_blocked", world_interaction::test_shulker_box_open_blocked);
        register_test_function("puffkin:painting_placement_uses_item_variant", world_interaction::test_painting_placement_uses_item_variant);
        register_test_function("puffkin:sleep_skips_daytime_thunderstorm", world_interaction::test_sleep_skips_daytime_thunderstorm);
        register_test_function("puffkin:sleeper_wakes_at_daytime", world_interaction::test_sleeper_wakes_at_daytime);
        register_test_function("puffkin:wake_up_stands_beside_bed", world_interaction::test_wake_up_stands_beside_bed);
        register_test_function("puffkin:sleeping_spectator_wakes_up", world_interaction::test_sleeping_spectator_wakes_up);
        register_test_function("puffkin:sleeper_wakes_when_bed_is_removed", world_interaction::test_sleeper_wakes_when_bed_is_removed);
        register_test_function("puffkin:sleeper_wakes_when_hurt", world_interaction::test_sleeper_wakes_when_hurt);
        register_test_function("puffkin:leashed_bucket_pickup_respects_unleash", leashed_bucket::test_leashed_bucket_pickup_respects_unleash);
        register_test_function("puffkin:leashed_bucket_pickup_cancelled_unleash", leashed_bucket::test_leashed_bucket_pickup_cancelled_unleash);
        register_test_function("puffkin:redstone_torch_inverter", redstone_gates::test_redstone_torch_inverter);
        register_test_function("puffkin:redstone_repeater_delay", redstone_gates::test_redstone_repeater_delay);
        register_test_function("puffkin:redstone_comparator_modes", redstone_gates::test_redstone_comparator_modes);
        register_test_function("puffkin:composter_and_cauldron_comparators", composter_and_cauldron::test_composter_and_cauldron_comparators);
        register_test_function("puffkin:full_composter_gets_ready", composter_and_cauldron::test_full_composter_gets_ready);
        register_test_function("puffkin:end_portal_frame_and_respawn_anchor_comparators", note_and_comparators::test_end_portal_frame_and_respawn_anchor_comparators);
        register_test_function("puffkin:note_block_instrument_and_power", note_and_comparators::test_note_block_instrument_and_power);
        register_test_function("puffkin:redstone_observer_pulse", redstone_inputs::test_redstone_observer_pulse);
        register_test_function("puffkin:redstone_observer_pulse_length", redstone_observer::test_redstone_observer_pulse_length);
        register_test_function("puffkin:redstone_observer_sees_piston", redstone_observer::test_redstone_observer_sees_piston);
        register_test_function("puffkin:redstone_observer_chain", redstone_observer::test_redstone_observer_chain);
        register_test_function("puffkin:redstone_observer_clock", redstone_observer::test_redstone_observer_clock);
        register_test_function("puffkin:redstone_observer_indirect_changes", redstone_observer::test_redstone_observer_indirect_changes);
        register_test_function("puffkin:redstone_observer_chunk_border", redstone_observer::test_redstone_observer_chunk_border);
        register_test_function("puffkin:redstone_observer_ignores_other_sides", redstone_observer::test_redstone_observer_ignores_other_sides);
        register_test_function("puffkin:redstone_observer_rapid_changes", redstone_observer::test_redstone_observer_rapid_changes);
        register_test_function("puffkin:redstone_observer_output_through_block", redstone_observer::test_redstone_observer_output_through_block);
        register_test_function("puffkin:redstone_observer_output_source", redstone_observer::test_redstone_observer_output_source);
        register_test_function("puffkin:redstone_observer_clock_bench", redstone_observer::test_redstone_observer_clock_bench);
        register_test_function("puffkin:stone_button_pulse", redstone_inputs::test_stone_button_pulse);
        register_test_function("puffkin:lever_toggles_power", redstone_inputs::test_lever_toggles_power);
        register_test_function("puffkin:pressure_plate_entity_activation", redstone_inputs::test_pressure_plate_entity_activation);
        register_test_function("puffkin:shulker_bullet_damage_and_levitation", target_and_projectiles::test_shulker_bullet_damage_and_levitation);
        register_test_function("puffkin:target_block_projectile_hit", target_and_projectiles::test_target_block_projectile_hit);
        register_test_function("puffkin:arrow_falls_onto_block_below", target_and_projectiles::test_arrow_falls_onto_block_below);
        register_test_function("puffkin:plain_rocket_stays_below_a_ceiling", target_and_projectiles::test_plain_rocket_stays_below_a_ceiling);
        register_test_function("puffkin:wall_blocks_a_firework_explosion", target_and_projectiles::test_wall_blocks_a_firework_explosion);
        register_test_function("puffkin:copper_bulb_toggles_and_comparator", redstone_lamps_and_bulbs::test_copper_bulb_toggles_and_comparator);
        register_test_function("puffkin:redstone_lamp_delayed_off", redstone_lamps_and_bulbs::test_redstone_lamp_delayed_off);
        register_test_function("puffkin:piston_and_sticky_piston", pistons::test_piston_and_sticky_piston);
        register_test_function("puffkin:piston_retracts_in_the_tick_its_repeater_turns_off", pistons::test_piston_retracts_in_the_tick_its_repeater_turns_off);
        register_test_function("puffkin:dispenser_and_dropper", dispensers_and_crafters::test_dispenser_and_dropper);
        register_test_function("puffkin:dispenser_honeycomb_beehive_and_shulker", dispenser_utilities::test_dispenser_honeycomb_beehive_and_shulker);
        register_test_function("puffkin:crafter_crafts_into_chest", dispensers_and_crafters::test_crafter_crafts_into_chest);
        register_test_function("puffkin:crafter_dispenses_crafting_remainders", dispensers_and_crafters::test_crafter_dispenses_crafting_remainders);
        register_test_function("puffkin:doors_trapdoors_fence_gates_redstone", doors_and_gates::test_doors_trapdoors_fence_gates_redstone);
        register_test_function("puffkin:water_lava_interactions", fluids_and_sponge::test_water_lava_interactions);
        register_test_function("puffkin:waterlogged_leaves_hold_their_water", fluids_and_sponge::test_waterlogged_leaves_hold_their_water);
        register_test_function("puffkin:water_source_spreads_over_still_water", fluids_and_sponge::test_water_source_spreads_over_still_water);
        register_test_function("puffkin:slab_between_water_sources_is_waterlogged", fluids_and_sponge::test_slab_between_water_sources_is_waterlogged);
        register_test_function("puffkin:sponge_absorbs_water", fluids_and_sponge::test_sponge_absorbs_water);
        register_test_function("puffkin:water_drains_in_order", fluids_and_sponge::test_water_drains_in_order);
        register_test_function("puffkin:waterlogged_block_flows_after_an_update", fluids_and_sponge::test_waterlogged_block_flows_after_an_update);
        register_test_function("puffkin:sponge_absorbs_plants_and_waterlogged_blocks", fluids_and_sponge::test_sponge_absorbs_plants_and_waterlogged_blocks);
        register_test_function("puffkin:concrete_powder_hardens_at_the_water_surface", fluids_and_sponge::test_concrete_powder_hardens_at_the_water_surface);
        register_test_function("puffkin:bubble_column_upward_and_downward", bubble_columns::test_bubble_column_upward_and_downward);
        register_test_function("puffkin:bubble_column_forms_under_existing_water", bubble_columns::test_bubble_column_forms_under_existing_water);
        register_test_function("puffkin:falling_sand_lands", containers_and_commands::test_falling_sand_lands);
        register_test_function("puffkin:scaffolding_distance_and_collapse", scaffolding::test_scaffolding_distance_and_collapse);
        register_test_function("puffkin:command_block_chain_execution", containers_and_commands::test_command_block_chain_execution);
        register_test_function("puffkin:hopper_transfers_to_chest", containers_and_commands::test_hopper_transfers_to_chest);
        register_test_function("puffkin:tnt_redstone_ignites", containers_and_commands::test_tnt_redstone_ignites);
        register_test_function("puffkin:furnace_ignites_and_smelts", furnace_smelting::test_furnace_ignites_and_smelts);
        register_test_function("puffkin:furnace_returns_empty_bucket_from_lava_bucket_fuel", furnace_smelting::test_furnace_returns_empty_bucket_from_lava_bucket_fuel);
        register_test_function("puffkin:brewing_returns_glass_bottle_from_dragon_breath", brewing_stand::test_brewing_returns_glass_bottle_from_dragon_breath);
        register_test_function("puffkin:blast_furnace_makes_what_a_plugin_says", furnace_smelting::test_blast_furnace_makes_what_a_plugin_says);
        register_test_function("puffkin:brewing_stand_makes_what_a_plugin_says", brewing_stand::test_brewing_stand_makes_what_a_plugin_says);
        register_test_function("puffkin:smoker_takes_what_a_recipe_asks_for", furnace_smelting::test_smoker_takes_what_a_recipe_asks_for);
        register_test_function("puffkin:brewing_stand_takes_what_a_recipe_asks_for", brewing_stand::test_brewing_stand_takes_what_a_recipe_asks_for);
        register_test_function("puffkin:crafter_takes_what_a_recipe_asks_for", dispensers_and_crafters::test_crafter_takes_what_a_recipe_asks_for);
        register_test_function("puffkin:powered_rail_propagation", rails::test_powered_rail_propagation);
        register_test_function("puffkin:activator_rail_propagation", rails::test_activator_rail_propagation);
        register_test_function("puffkin:detector_rail_minecart", rails::test_detector_rail_minecart);
        register_test_function("puffkin:tnt_minecart_explodes_after_fall", rails::test_tnt_minecart_explodes_after_fall);
        register_test_function("puffkin:minecart_dismounts_beside_its_motion", rails::test_minecart_dismounts_beside_its_motion);
        register_test_function("puffkin:minecart_carries_chest_boat_to_hopper", rails::test_minecart_carries_chest_boat_to_hopper);
        register_test_function("puffkin:tripwire_entity_collision", tripwire::test_tripwire_entity_collision);
        register_test_function("puffkin:tripwire_notices_a_fast_entity", tripwire::test_tripwire_notices_a_fast_entity);
        register_test_function("puffkin:tripwire_cut_with_shears", tripwire::test_tripwire_cut_with_shears);
        register_test_function("puffkin:tripwire_hook_removal", tripwire::test_tripwire_hook_removal);
        register_test_function("puffkin:snow_golem_pattern_spawns", golems::test_snow_golem_pattern_spawns);
        register_test_function("puffkin:snow_golem_snow_trail_support", golems::test_snow_golem_snow_trail_support);
        register_test_function("puffkin:snow_golem_shearing_leash_and_snow_formation", snow_golem_interaction::test_snow_golem_shearing_leash_and_snow_formation);
        register_test_function("puffkin:iron_golem_pattern_spawns", golems::test_iron_golem_pattern_spawns);
        register_test_function("puffkin:wither_pattern_spawns", golems::test_wither_pattern_spawns);
        register_test_function("puffkin:item_entities_merge", entities_and_ai::test_item_entities_merge);
        register_test_function("puffkin:boat_takes_in_mobs", entities_and_ai::test_boat_takes_in_mobs);
        register_test_function("puffkin:zombie_pathfinds_to_villager", entities_and_ai::test_zombie_pathfinds_to_villager);
        register_test_function("puffkin:wither_summoning", entities_and_ai::test_wither_summoning);
        register_test_function("puffkin:creaking_accepts_protected_hits", entities_and_ai::test_creaking_accepts_protected_hits);
        register_test_function("puffkin:villager_stays_when_player_is_far", entities_and_ai::test_villager_stays_when_player_is_far);
        register_test_function("puffkin:wandering_trader_stays_when_player_is_far", entities_and_ai::test_wandering_trader_stays_when_player_is_far);

        // redstone_wire_and_power
        register_test_function("puffkin:redstone_wire_attenuation_1_to_4", redstone_wire_and_power::test_redstone_wire_attenuation_1_to_4);
        register_test_function("puffkin:redstone_wire_attenuation_5_to_8", redstone_wire_and_power::test_redstone_wire_attenuation_5_to_8);
        register_test_function("puffkin:redstone_wire_attenuation_9_to_12", redstone_wire_and_power::test_redstone_wire_attenuation_9_to_12);
        register_test_function("puffkin:redstone_wire_attenuation_13_to_15", redstone_wire_and_power::test_redstone_wire_attenuation_13_to_15);
        register_test_function("puffkin:redstone_wire_corner_north_east", redstone_wire_and_power::test_redstone_wire_corner_north_east);
        register_test_function("puffkin:redstone_wire_t_junction", redstone_wire_and_power::test_redstone_wire_t_junction_split);
        register_test_function("puffkin:redstone_wire_cross_4_way", redstone_wire_and_power::test_redstone_wire_cross_junction_four_way);
        register_test_function("puffkin:redstone_wire_step_up_climb", redstone_wire_and_power::test_redstone_wire_step_up_climb);
        register_test_function("puffkin:redstone_wire_step_down_drop", redstone_wire_and_power::test_redstone_wire_step_down_drop);
        register_test_function("puffkin:redstone_wire_dual_sources_max", redstone_wire_and_power::test_redstone_wire_dual_sources_max_power);
        register_test_function("puffkin:redstone_wire_source_removal_deenergizes", redstone_wire_and_power::test_redstone_wire_source_removal_deenergizes);
        register_test_function("puffkin:redstone_wire_repeater_reboosts_to_15", redstone_wire_and_power::test_redstone_wire_repeater_reboosts_signal);
        register_test_function("puffkin:redstone_wire_strong_power_through_stone", redstone_wire_and_power::test_redstone_wire_strong_power_through_stone);
        register_test_function("puffkin:redstone_wire_corner_south_west", redstone_wire_and_power::test_redstone_wire_corner_south_west);

        // redstone_logic_circuits
        register_test_function("puffkin:redstone_double_inverter_buffer", redstone_logic_circuits::test_redstone_double_inverter_buffer);
        register_test_function("puffkin:redstone_wall_torch_inverter", redstone_logic_circuits::test_redstone_wall_torch_inverter);
        register_test_function("puffkin:redstone_or_gate", redstone_logic_circuits::test_redstone_or_gate_two_inputs);
        register_test_function("puffkin:redstone_nor_gate", redstone_logic_circuits::test_redstone_nor_gate_two_inputs);
        register_test_function("puffkin:redstone_and_gate_three_torches", redstone_logic_circuits::test_redstone_and_gate_three_torches);
        register_test_function("puffkin:redstone_nand_gate_two_torches", redstone_logic_circuits::test_redstone_nand_gate_two_torches);
        register_test_function("puffkin:redstone_rs_nor_latch", redstone_logic_circuits::test_redstone_rs_nor_latch_memory);
        register_test_function("puffkin:redstone_repeater_delay_2_ticks", redstone_logic_circuits::test_redstone_repeater_delay_2_ticks);
        register_test_function("puffkin:redstone_repeater_delay_3_ticks", redstone_logic_circuits::test_redstone_repeater_delay_3_ticks);
        register_test_function("puffkin:redstone_repeater_delay_4_ticks", redstone_logic_circuits::test_redstone_repeater_delay_4_ticks);
        register_test_function("puffkin:redstone_repeater_locking_holds_off", redstone_logic_circuits::test_redstone_repeater_locking_holds_off);
        register_test_function("puffkin:redstone_repeater_locking_holds_on", redstone_logic_circuits::test_redstone_repeater_locking_holds_on);

        // comparators_extended
        register_test_function("puffkin:comparator_composter_levels_1_to_4", comparators_extended::test_comparator_composter_levels_1_to_4);
        register_test_function("puffkin:comparator_composter_levels_5_to_8", comparators_extended::test_comparator_composter_levels_5_to_8);
        register_test_function("puffkin:comparator_water_cauldron_levels_1_to_3", comparators_extended::test_comparator_water_cauldron_levels_1_2_3);
        register_test_function("puffkin:comparator_powder_snow_cauldron_levels_1_to_3", comparators_extended::test_comparator_powder_snow_cauldron_levels_1_2_3);
        register_test_function("puffkin:comparator_respawn_anchor_charges_0_to_4", comparators_extended::test_comparator_respawn_anchor_charges_0_1_3_4);
        register_test_function("puffkin:comparator_cake_bites_0_2_4_6", comparators_extended::test_comparator_cake_bites_0_2_4_6);
        register_test_function("puffkin:comparator_candle_cake_and_lit_candle_cake", comparators_extended::test_comparator_candle_cake_full_signal);
        register_test_function("puffkin:comparator_chest_single_item_signal_1", comparators_extended::test_comparator_chest_single_item_signal_1);
        register_test_function("puffkin:comparator_chest_nonstackable_items_signal", comparators_extended::test_comparator_chest_nine_swords_signal_5);
        register_test_function("puffkin:comparator_hopper_partial_and_full", comparators_extended::test_comparator_hopper_fill_levels_1_and_5);
        register_test_function("puffkin:comparator_dispenser_and_dropper_signal", comparators_extended::test_comparator_dispenser_and_dropper_three_swords);
        register_test_function("puffkin:comparator_furnace_slots_signal", comparators_extended::test_comparator_furnace_slot_signal);
        register_test_function("puffkin:comparator_copper_bulb_oxidized_variants", comparators_extended::test_comparator_copper_bulbs_oxidation_variants);
        register_test_function("puffkin:comparator_subtract_clamps_to_zero", comparators_extended::test_comparator_subtract_mode_clamps_to_zero);

        // buttons_levers_plates_variants
        register_test_function("puffkin:oak_button_30_tick_pulse", buttons_levers_plates_variants::test_oak_button_30_tick_pulse);
        register_test_function("puffkin:arrow_beside_a_button_does_not_press_it", buttons_levers_plates_variants::test_arrow_beside_a_button_does_not_press_it);
        register_test_function("puffkin:polished_blackstone_button_20_tick_pulse", buttons_levers_plates_variants::test_polished_blackstone_button_20_tick_pulse);
        register_test_function("puffkin:button_floor_and_ceiling_power", buttons_levers_plates_variants::test_stone_button_floor_mount_strong_power);
        register_test_function("puffkin:button_wall_strong_powers_behind_block", buttons_levers_plates_variants::test_stone_button_wall_mount_strong_power);
        register_test_function("puffkin:button_breaks_when_support_removed", buttons_levers_plates_variants::test_button_breaks_when_support_removed);
        register_test_function("puffkin:lever_wall_and_ceiling_orientations", buttons_levers_plates_variants::test_lever_ceiling_mount_strong_power);
        register_test_function("puffkin:lever_strong_powers_supporting_block", buttons_levers_plates_variants::test_lever_wall_mount_strong_power);
        register_test_function("puffkin:lever_breaks_when_support_removed", buttons_levers_plates_variants::test_lever_breaks_when_support_removed);
        register_test_function("puffkin:stone_button_ceiling_mount_strong_power", buttons_levers_plates_variants::test_stone_button_ceiling_mount_strong_power);
        register_test_function("puffkin:wooden_pressure_plate_activates_on_item_and_clears", buttons_levers_plates_variants::test_wooden_pressure_plate_item_activation);
        register_test_function("puffkin:light_weighted_pressure_plate_counts_entities", buttons_levers_plates_variants::test_weighted_pressure_plate_light_scaling);
        register_test_function("puffkin:heavy_weighted_pressure_plate_signal_1", buttons_levers_plates_variants::test_weighted_pressure_plate_heavy_scaling);

        // doors_trapdoors_gates_variants
        register_test_function("puffkin:oak_and_spruce_doors_redstone", doors_trapdoors_gates_variants::test_oak_and_spruce_doors_redstone);
        register_test_function("puffkin:birch_and_jungle_doors_redstone", doors_trapdoors_gates_variants::test_birch_and_jungle_doors_redstone);
        register_test_function("puffkin:acacia_dark_oak_mangrove_cherry_doors_redstone", doors_trapdoors_gates_variants::test_acacia_dark_oak_mangrove_cherry_doors);
        register_test_function("puffkin:bamboo_crimson_warped_doors_redstone", doors_trapdoors_gates_variants::test_bamboo_crimson_warped_doors);
        register_test_function("puffkin:copper_doors_oxidation_variants_redstone", doors_trapdoors_gates_variants::test_copper_doors_oxidation_variants);
        register_test_function("puffkin:door_breaking_lower_removes_upper", doors_trapdoors_gates_variants::test_door_breaks_when_lower_half_removed);
        register_test_function("puffkin:door_half_follows_a_weathered_half", doors_trapdoors_gates_variants::test_door_half_follows_a_weathered_half);
        register_test_function("puffkin:trapdoor_wooden_variants_redstone", doors_trapdoors_gates_variants::test_wooden_trapdoors_variants_redstone);
        register_test_function("puffkin:copper_trapdoors_oxidation_variants_redstone", doors_trapdoors_gates_variants::test_copper_trapdoors_oxidation_variants);
        register_test_function("puffkin:fence_gate_wooden_variants_redstone", doors_trapdoors_gates_variants::test_fence_gates_wood_variants_redstone);
        register_test_function("puffkin:fence_gate_in_wall_neighbor_update", doors_trapdoors_gates_variants::test_fence_gate_in_wall_neighbor_update);
        register_test_function("puffkin:fence_horizontal_connections", doors_trapdoors_gates_variants::test_fence_horizontal_connections_update);
        register_test_function("puffkin:iron_bars_and_glass_pane_connections", doors_trapdoors_gates_variants::test_iron_bars_and_glass_pane_connections);

        // pistons_extended
        register_test_function("puffkin:piston_pushes_upward_and_retracts", pistons_extended::test_piston_pushes_upward_and_retracts);
        register_test_function("puffkin:piston_pushes_downward_and_retracts", pistons_extended::test_piston_pushes_downward_and_retracts);
        register_test_function("puffkin:piston_pushes_north_and_south", pistons_extended::test_piston_pushes_north_and_south);
        register_test_function("puffkin:piston_pushes_west_and_east", pistons_extended::test_piston_pushes_west_and_east);
        register_test_function("puffkin:sticky_piston_pulls_upward_and_downward", pistons_extended::test_sticky_piston_pulls_upward_and_downward);
        register_test_function("puffkin:piston_pushes_multi_block_row", pistons_extended::test_piston_pushes_multi_block_row);
        register_test_function("puffkin:piston_blocked_by_obsidian", pistons_extended::test_piston_blocked_by_obsidian);
        register_test_function("puffkin:piston_blocked_by_bedrock", pistons_extended::test_piston_blocked_by_bedrock);
        register_test_function("puffkin:piston_destroys_torch_and_moss_carpet", pistons_extended::test_piston_destroys_fragile_torch_and_moss);
        register_test_function("puffkin:sticky_piston_leaves_obsidian_behind", pistons_extended::test_sticky_piston_leaves_obsidian_unmoved);
        register_test_function("puffkin:sticky_piston_redstone_block_powers_lamp", pistons_extended::test_piston_pushes_redstone_block_powers_lamp);
        register_test_function("puffkin:sticky_piston_pulls_redstone_block_cuts_power", pistons_extended::test_sticky_piston_pulls_redstone_block_cuts_power);
        register_test_function("puffkin:moving_blocks_support_rails_and_wires", pistons_extended::test_moving_blocks_support_rails_and_wires);

        // dispensers_and_droppers_extended
        register_test_function("puffkin:dispenser_lava_bucket_places_and_picks_up", dispensers_and_droppers_extended::test_dispenser_lava_bucket_place_and_pickup);
        register_test_function("puffkin:dispenser_powder_snow_bucket_places_and_picks_up", dispensers_and_droppers_extended::test_dispenser_powder_snow_bucket_place_and_pickup);
        register_test_function("puffkin:dispenser_shears_harvest_full_beehive", dispensers_and_droppers_extended::test_dispenser_shears_full_beehive_drops_honeycomb);
        register_test_function("puffkin:dispenser_glass_bottle_fills_from_water", dispensers_and_droppers_extended::test_dispenser_glass_bottle_fills_water_from_source);
        register_test_function("puffkin:dispenser_flint_and_steel_primes_tnt", dispensers_and_droppers_extended::test_dispenser_flint_and_steel_primes_tnt);
        register_test_function("puffkin:dispenser_flint_and_steel_lights_campfire", dispensers_and_droppers_extended::test_dispenser_flint_and_steel_lights_campfire);
        register_test_function("puffkin:dispenser_armor_stand_spawns_entity", dispensers_and_droppers_extended::test_dispenser_armor_stand_spawns_entity);
        register_test_function("puffkin:dispenser_tnt_spawns_primed_tnt", dispensers_and_droppers_extended::test_dispenser_tnt_spawns_primed_tnt);
        register_test_function("puffkin:dispenser_minecart_places_on_rail", dispensers_and_droppers_extended::test_dispenser_minecart_places_on_rail);
        register_test_function("puffkin:dispenser_boat_places_on_water", dispensers_and_droppers_extended::test_dispenser_boat_places_on_water);
        register_test_function("puffkin:dropper_drops_bucket_as_item_entity", dispensers_and_droppers_extended::test_dropper_drops_item_entity_into_air);
        register_test_function("puffkin:dropper_transfers_into_hopper_and_barrel", dispensers_and_droppers_extended::test_dropper_transfers_into_hopper_and_barrel);

        // custom_containers
        register_test_function("puffkin:custom_container_works_with_hoppers", custom_containers::test_custom_container_works_with_hoppers);
        register_test_function("puffkin:custom_container_is_shared_by_players", custom_containers::test_custom_container_is_shared_by_players);
        register_test_function("puffkin:custom_container_waits_for_its_plugin", custom_containers::test_custom_container_waits_for_its_plugin);
        register_test_function("puffkin:custom_container_stays_with_its_block", custom_containers::test_custom_container_stays_with_its_block);
        register_test_function("puffkin:custom_container_works_on_an_entity", custom_containers::test_custom_container_works_on_an_entity);

        // containers_and_hoppers_extended
        register_test_function("puffkin:hopper_pulls_item_entity_from_above", containers_and_hoppers_extended::test_hopper_pulls_item_entity_from_above);
        register_test_function("puffkin:hopper_takes_an_item_from_its_bowl", containers_and_hoppers_extended::test_hopper_takes_an_item_from_its_bowl);
        register_test_function("puffkin:hopper_pulls_from_chest_above", containers_and_hoppers_extended::test_hopper_pulls_from_chest_above);
        register_test_function("puffkin:hopper_pushes_sideways_into_barrel", containers_and_hoppers_extended::test_hopper_pushes_sideways_into_barrel);
        register_test_function("puffkin:hopper_chain_three_hoppers_to_chest", containers_and_hoppers_extended::test_hopper_chain_three_hoppers_to_chest);
        register_test_function("puffkin:hopper_locked_by_redstone_stops_transfer", containers_and_hoppers_extended::test_hopper_locked_by_redstone_stops_transfer);
        register_test_function("puffkin:hopper_unlocks_when_redstone_removed", containers_and_hoppers_extended::test_hopper_unlocked_resumes_transfer);
        register_test_function("puffkin:hopper_feeds_furnace_top_and_side", containers_and_hoppers_extended::test_hopper_feeds_furnace_top_and_side);
        register_test_function("puffkin:hoppers_follow_the_rules_of_a_furnace", containers_and_hoppers_extended::test_hoppers_follow_the_rules_of_a_furnace);
        register_test_function("puffkin:droppers_keep_what_their_rules_hold", containers_and_hoppers_extended::test_droppers_keep_what_their_rules_hold);
        register_test_function("puffkin:hopper_with_rules_filters_items", containers_and_hoppers_extended::test_hopper_with_rules_filters_items);
        register_test_function("puffkin:hopper_follows_the_rules_of_a_double_chest", containers_and_hoppers_extended::test_hopper_follows_the_rules_of_a_double_chest);
        register_test_function("puffkin:blast_furnace_smelts_raw_iron", containers_and_hoppers_extended::test_blast_furnace_smelts_raw_iron);
        register_test_function("puffkin:smoker_cooks_raw_beef", containers_and_hoppers_extended::test_smoker_cooks_raw_beef);
        register_test_function("puffkin:crafter_crafts_iron_ingot_from_nuggets", containers_and_hoppers_extended::test_crafter_crafts_iron_ingot_from_nuggets);
        register_test_function("puffkin:crafter_crafts_sticks_from_two_planks", containers_and_hoppers_extended::test_crafter_disabled_slots_skip_items);
        register_test_function("puffkin:block_entity_replacement", containers_and_hoppers_extended::test_block_entity_replacement);

        // block_placement_parity
        register_test_function("puffkin:banner_placement_and_drops", block_placement_parity::test_banner_placement_and_drops);
        register_test_function("puffkin:end_portal_frame_ring", block_placement_parity::test_end_portal_frame_ring);
        register_test_function("puffkin:skull_placement_and_power", block_placement_parity::test_skull_placement_and_power);
        register_test_function("puffkin:slab_placement_follows_the_click", block_placement_parity::test_slab_placement_follows_the_click);
        register_test_function("puffkin:trapdoor_placement_follows_the_click", block_placement_parity::test_trapdoor_placement_follows_the_click);
        register_test_function("puffkin:placement_replaces_like_vanilla", block_placement_parity::test_placement_replaces_like_vanilla);
        register_test_function("puffkin:placement_obstruction_and_game_modes", block_placement_parity::test_placement_obstruction_and_game_modes);
        register_test_function("puffkin:block_entity_replacement_side_effects", block_placement_parity::test_block_entity_replacement_side_effects);
        register_test_function("puffkin:suspicious_blocks_break_when_they_land", block_placement_parity::test_suspicious_blocks_break_when_they_land);
        register_test_function("puffkin:barrel_and_trapped_chest_store_items", containers_and_hoppers_extended::test_barrel_and_trapped_chest_inventories);
        register_test_function("puffkin:locked_half_locks_a_double_chest", containers_and_hoppers_extended::test_locked_half_locks_a_double_chest);
        register_test_function("puffkin:trapped_double_chest_reacts_at_once", containers_and_hoppers_extended::test_trapped_double_chest_reacts_at_once);

        // walls_stairs_and_shapes
        register_test_function("puffkin:wall_straight_line_has_no_center_post", walls_stairs_and_shapes::test_cobblestone_wall_connects_north_south_straight);
        register_test_function("puffkin:fence_updates_only_the_changed_side", walls_stairs_and_shapes::test_fence_updates_only_the_changed_side);
        register_test_function("puffkin:wall_corner_raises_center_post", walls_stairs_and_shapes::test_cobblestone_wall_corner_raises_center_post);
        register_test_function("puffkin:wall_under_full_block_turns_tall", walls_stairs_and_shapes::test_cobblestone_wall_tall_side_under_full_block);
        register_test_function("puffkin:wall_under_honey_block_turns_tall", walls_stairs_and_shapes::test_wall_under_honey_block_turns_tall);
        register_test_function("puffkin:wall_connects_to_iron_bars_and_glass_pane", walls_stairs_and_shapes::test_wall_connects_to_iron_bars_and_glass_pane);
        register_test_function("puffkin:wall_connects_to_fence_gate", walls_stairs_and_shapes::test_wall_connects_to_fence_gate);
        register_test_function("puffkin:stairs_inner_left_and_inner_right_shapes", walls_stairs_and_shapes::test_stairs_inner_left_and_right_corner_shapes);
        register_test_function("puffkin:stairs_outer_left_and_outer_right_shapes", walls_stairs_and_shapes::test_stairs_outer_left_and_right_corner_shapes);
        register_test_function("puffkin:stairs_revert_to_straight_when_neighbor_removed", walls_stairs_and_shapes::test_stairs_revert_to_straight_when_neighbor_removed);
        register_test_function("puffkin:dirt_path_turns_to_dirt_under_solid_block", walls_stairs_and_shapes::test_dirt_path_turns_to_dirt_under_solid_block);
        register_test_function("puffkin:farmland_turns_to_dirt_under_solid_block", walls_stairs_and_shapes::test_farmland_turns_to_dirt_under_solid_block);
        register_test_function("puffkin:campfire_signal_fire_over_hay_block", walls_stairs_and_shapes::test_campfire_signal_fire_over_hay_block);
        register_test_function("puffkin:campfire_waterlogged_extinguishes_lit", walls_stairs_and_shapes::test_campfire_waterlogged_extinguishes_lit);
        register_test_function("puffkin:structure_connects_to_its_surroundings", walls_stairs_and_shapes::test_structure_connects_to_its_surroundings);

        // plants_and_support_blocks
        register_test_function("puffkin:cactus_breaks_when_solid_block_placed_adjacent", plants_and_support_blocks::test_cactus_breaks_when_solid_block_placed_adjacent);
        register_test_function("puffkin:cactus_breaks_when_sand_below_removed", plants_and_support_blocks::test_cactus_breaks_when_sand_support_removed);
        register_test_function("puffkin:sugar_cane_breaks_when_water_removed", plants_and_support_blocks::test_sugar_cane_breaks_when_water_removed);
        register_test_function("puffkin:sugar_cane_tall_column_cascades_break", plants_and_support_blocks::test_sugar_cane_column_cascades_break);
        register_test_function("puffkin:torch_and_soul_torch_break_without_support", plants_and_support_blocks::test_torch_and_soul_torch_break_without_support);
        register_test_function("puffkin:wall_torch_breaks_when_wall_removed", plants_and_support_blocks::test_wall_torch_breaks_when_wall_removed);
        register_test_function("puffkin:standing_lantern_breaks_when_floor_removed", plants_and_support_blocks::test_lantern_standing_breaks_when_floor_removed);
        register_test_function("puffkin:hanging_lantern_breaks_when_ceiling_removed", plants_and_support_blocks::test_lantern_hanging_breaks_when_ceiling_removed);
        register_test_function("puffkin:lantern_on_fence_gate_breaks_when_gate_opens", plants_and_support_blocks::test_lantern_on_fence_gate_breaks_when_gate_opens);
        register_test_function("puffkin:cake_and_candle_cake_break_without_support", plants_and_support_blocks::test_cake_and_candle_cake_break_when_floor_removed);
        register_test_function("puffkin:carpet_and_moss_carpet_break_without_support", plants_and_support_blocks::test_carpet_and_moss_carpet_break_when_floor_removed);
        register_test_function("puffkin:pressure_plate_and_redstone_wire_break_without_support", plants_and_support_blocks::test_pressure_plate_breaks_when_floor_removed);
        register_test_function("puffkin:honey_block_supports_attached_blocks", plants_and_support_blocks::test_honey_block_supports_attached_blocks);

        // lamps_bulbs_and_noteblocks_extended
        register_test_function("puffkin:copper_bulb_variants_toggle_and_remember_lit", lamps_bulbs_and_noteblocks_extended::test_copper_bulb_oxidation_variants_toggle);
        register_test_function("puffkin:waxed_copper_bulb_variants_toggle_and_remember_lit", lamps_bulbs_and_noteblocks_extended::test_waxed_copper_bulb_variants_toggle);
        register_test_function("puffkin:redstone_lamp_stays_lit_while_powered", lamps_bulbs_and_noteblocks_extended::test_redstone_lamp_stays_lit_while_powered);
        register_test_function("puffkin:note_block_instruments_rock_sand_glass_wood", lamps_bulbs_and_noteblocks_extended::test_note_block_instruments_basedrum_snare_hat_bass);
        register_test_function("puffkin:note_block_instruments_clay_gold_wool_ice", lamps_bulbs_and_noteblocks_extended::test_note_block_instruments_flute_bell_guitar_chime);
        register_test_function("puffkin:note_block_instruments_bone_iron_soul_pumpkin", lamps_bulbs_and_noteblocks_extended::test_note_block_instruments_xylophone_iron_cowbell_didgeridoo);
        register_test_function("puffkin:note_block_instruments_emerald_hay_glowstone_default", lamps_bulbs_and_noteblocks_extended::test_note_block_instruments_bit_banjo_pling_harp);
        register_test_function("puffkin:note_block_mob_head_above_sets_instrument", lamps_bulbs_and_noteblocks_extended::test_note_block_top_mob_head_instruments);
        register_test_function("puffkin:daylight_detector_normal_and_inverted_signal", lamps_bulbs_and_noteblocks_extended::test_daylight_detector_signal_calculation);
        register_test_function("puffkin:observer_detects_redstone_lamp_state_change", lamps_bulbs_and_noteblocks_extended::test_observer_detects_repeater_and_lamp_changes);
        register_test_function("puffkin:observer_chain_propagates_pulse", lamps_bulbs_and_noteblocks_extended::test_observer_chain_propagates_pulse);
        register_test_function("puffkin:target_block_egg_hit_emits_pulse_and_clears", lamps_bulbs_and_noteblocks_extended::test_target_block_arrow_hit_20_tick_pulse);

        // rails_and_fluids_extended
        register_test_function("puffkin:powered_rail_deenergizes_beyond_8_blocks", rails_and_fluids_extended::test_powered_rail_deenergizes_beyond_8_blocks);
        register_test_function("puffkin:activator_rail_deenergizes_beyond_8_blocks", rails_and_fluids_extended::test_activator_rail_deenergizes_beyond_8_blocks);
        register_test_function("puffkin:powered_rail_bidirectional_boost_from_center", rails_and_fluids_extended::test_powered_rail_bidirectional_boost_from_center);
        register_test_function("puffkin:detector_rail_powers_adjacent_powered_rail", rails_and_fluids_extended::test_detector_rail_powers_adjacent_powered_rail);
        register_test_function("puffkin:detector_rail_activates_on_chest_minecart", rails_and_fluids_extended::test_detector_rail_comparator_reads_chest_minecart);
        register_test_function("puffkin:rail_breaks_when_supporting_block_removed", rails_and_fluids_extended::test_rail_breaks_when_support_block_removed);
        register_test_function("puffkin:water_flows_horizontally_to_neighbors", rails_and_fluids_extended::test_water_flows_horizontally_and_decreases_level);
        register_test_function("puffkin:water_flows_downward_into_hole", rails_and_fluids_extended::test_water_falls_downward_into_basin);
        register_test_function("puffkin:lava_source_turned_to_obsidian_by_water", rails_and_fluids_extended::test_lava_meets_flowing_water_forms_cobblestone);
        register_test_function("puffkin:water_flow_breaks_redstone_torch", rails_and_fluids_extended::test_water_breaks_torch_and_carpet_in_path);
        register_test_function("puffkin:water_flow_keeps_structure_void", rails_and_fluids_extended::test_water_flow_keeps_structure_void);
        register_test_function("puffkin:sponge_absorbs_multi_block_water_pool", rails_and_fluids_extended::test_water_meets_lava_source_forms_obsidian);
        register_test_function("puffkin:sponge_does_not_absorb_lava", rails_and_fluids_extended::test_sponge_ignores_lava_and_stays_dry);

        // commands_and_entities_extended
        register_test_function("puffkin:impulse_command_block_setblock_on_power", commands_and_entities_extended::test_command_block_impulse_setblock);
        register_test_function("puffkin:chain_command_block_three_stage_pipeline", commands_and_entities_extended::test_command_block_chain_three_stages);
        register_test_function("puffkin:conditional_chain_command_block_skips_on_failure", commands_and_entities_extended::test_command_block_unconditional_vs_conditional);
        register_test_function("puffkin:auto_command_block_executes_without_redstone", commands_and_entities_extended::test_command_block_auto_executes_on_placement);
        register_test_function("puffkin:falling_gravel_and_red_sand_land", commands_and_entities_extended::test_falling_gravel_and_red_sand_land);
        register_test_function("puffkin:falling_concrete_powder_and_anvil_land", commands_and_entities_extended::test_falling_concrete_powder_solidifies_in_water);
        register_test_function("puffkin:tnt_primed_by_redstone_torch", commands_and_entities_extended::test_tnt_primed_by_redstone_torch_and_wire);
        register_test_function("puffkin:snow_golem_horizontal_pattern_spawns", commands_and_entities_extended::test_snow_golem_horizontal_pattern_spawns);
        register_test_function("puffkin:iron_golem_pattern_clears_all_four_blocks", commands_and_entities_extended::test_iron_golem_clears_all_four_pattern_blocks);
        register_test_function("puffkin:different_item_entities_do_not_merge", commands_and_entities_extended::test_item_entities_different_types_do_not_merge);
        register_test_function("puffkin:item_entities_stack_up_to_combined_count", commands_and_entities_extended::test_falling_anvil_lands_and_preserves_block);
        register_test_function("puffkin:piglin_parity", piglin::test_piglin_parity);
        register_test_function("puffkin:piglin_brute_attacks_wither_skeleton", piglin::test_piglin_brute_attacks_wither_skeleton);
        register_test_function("puffkin:zoglin_parity", zoglin::test_zoglin_parity);

        // redstone_parity
        register_test_function("puffkin:shelf_reconnects_on_waterlogging", redstone_parity::test_shelf_reconnects_on_waterlogging);
        register_test_function("puffkin:redstone_parity_qc_piston_bud_extend_and_retract", redstone_parity::test_redstone_qc_piston_bud_extend_and_retract);
        register_test_function("puffkin:redstone_parity_qc_dropper_and_dispenser_bud", redstone_parity::test_redstone_qc_dropper_and_dispenser_bud);
        register_test_function("puffkin:redstone_parity_transparent_block_one_way_dust_diode", redstone_parity::test_redstone_transparent_block_one_way_dust_diode);
        register_test_function("puffkin:redstone_parity_non_conductor_blocks_do_not_transmit_power", redstone_parity::test_redstone_non_conductor_blocks_do_not_transmit_power);
        register_test_function("puffkin:redstone_parity_dust_dot_and_cross_toggle", redstone_parity::test_redstone_dust_dot_and_cross_toggle);
        register_test_function("puffkin:redstone_parity_sticky_piston_1_tick_pulse_spits_block", redstone_parity::test_redstone_sticky_piston_1_tick_pulse_spits_block);
        register_test_function("puffkin:redstone_parity_piston_12_block_push_limit", redstone_parity::test_redstone_piston_12_block_push_limit);
        register_test_function("puffkin:redstone_parity_piston_slime_and_honey_separation", redstone_parity::test_redstone_piston_slime_and_honey_separation);
        register_test_function("puffkin:redstone_parity_piston_glazed_terracotta_push_only", redstone_parity::test_redstone_piston_glazed_terracotta_push_only);
        register_test_function("puffkin:redstone_parity_double_piston_extender", redstone_parity::test_redstone_double_piston_extender);
        register_test_function("puffkin:redstone_parity_torch_burnout", redstone_parity::test_redstone_torch_burnout);
        register_test_function("puffkin:redstone_parity_comparator_reads_through_solid_block", redstone_parity::test_redstone_comparator_reads_through_solid_block);
        register_test_function("puffkin:redstone_parity_observer_pulses_when_moved_by_piston", redstone_parity::test_redstone_observer_pulses_when_moved_by_piston);
        register_test_function("puffkin:redstone_parity_sculk_sensor_vibration_and_wool_occlusion", redstone_parity::test_redstone_sculk_sensor_vibration_and_wool_occlusion);
        register_test_function("puffkin:redstone_parity_calibrated_sculk_sensor_frequency_filter", redstone_parity::test_redstone_calibrated_sculk_sensor_frequency_filter);

        // redstone_contraptions
        register_test_function("puffkin:redstone_parity_repeater_extends_short_pulse", redstone_contraptions::test_redstone_repeater_extends_short_pulse);
        register_test_function("puffkin:redstone_parity_analog_comparator_memory_loop", redstone_contraptions::test_redstone_analog_comparator_memory_loop);
        register_test_function("puffkin:redstone_parity_t_flip_flop_dropper_hopper", redstone_contraptions::test_redstone_t_flip_flop_dropper_hopper);
        register_test_function("puffkin:redstone_parity_impulse_sv_item_sorter", redstone_contraptions::test_redstone_impulse_sv_item_sorter);
        register_test_function("puffkin:redstone_parity_flying_machine", redstone_contraptions::test_redstone_flying_machine);
        register_test_function("puffkin:redstone_parity_droppervator_item_elevator", redstone_contraptions::test_redstone_droppervator_item_elevator);
        register_test_function("puffkin:redstone_parity_observer_sugarcane_harvester", redstone_contraptions::test_redstone_observer_sugarcane_harvester);
        register_test_function("puffkin:redstone_parity_conductor_matrix", redstone_contraptions::test_redstone_conductor_matrix);
        register_test_function("puffkin:redstone_parity_half_adder_truth_table", redstone_contraptions::test_redstone_full_adder_truth_table);
        register_test_function("puffkin:redstone_parity_copper_bulb_binary_counter", redstone_contraptions::test_redstone_copper_bulb_binary_counter);

        // redstone_computers
        register_test_function("puffkin:redstone_parity_comparator_rejects_observer_pulse", redstone_computers::test_redstone_comparator_rejects_observer_pulse);
        register_test_function("puffkin:redstone_parity_diode_priority_lock_beats_data", redstone_computers::test_redstone_diode_priority_lock_beats_data);
        register_test_function("puffkin:redstone_parity_d_flip_flop_repeater_lock", redstone_computers::test_redstone_d_flip_flop_repeater_lock);
        register_test_function("puffkin:redstone_parity_4bit_shift_register", redstone_computers::test_redstone_4bit_shift_register);
        register_test_function("puffkin:redstone_parity_hex_analog_adder", redstone_computers::test_redstone_hex_analog_adder);
        register_test_function("puffkin:redstone_parity_2to4_binary_decoder", redstone_computers::test_redstone_2to4_binary_decoder);
        register_test_function("puffkin:redstone_parity_zero_tick_piston_pulse", redstone_computers::test_redstone_zero_tick_piston_pulse);
    });
}
