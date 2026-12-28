use std::sync::Arc;
use std::sync::atomic::Ordering;

use puffkin_core::entity::EntityBase;
use puffkin_core::server::server_test_manager::server_world;
use puffkin_data::attributes::Attributes;
use puffkin_data::effect::StatusEffect;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{Block, Enchantment, PropertyKey};
use puffkin_gametest::{GameTestContext, GameTestError, GameTestResult};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_util::{GameMode, Hand};

use super::vindicator::{health, spawn_passive};

/// Venom of the pack `puffkin-enchantments`, on level 2.
pub async fn test_data_pack_enchantment(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(7, 5, 7).await?;
    test.build_floor(7, 7, &Block::STONE).await?;
    let venom = Enchantment::from_name("puffkin_test:venom").ok_or_else(|| {
        GameTestError::World("Run with --packs assets/tests/worldgen-datapacks".into())
    })?;
    let attacker = test
        .spawn_simulated_player("Venom", Vector3::new(3.5, 1.0, 3.5), GameMode::Survival)
        .await?;
    let pig = spawn_passive(&test, "minecraft:pig", Vector3::new(5.5, 1.0, 3.5)).await?;
    let cow = spawn_passive(&test, "minecraft:cow", Vector3::new(1.5, 1.0, 3.5)).await?;

    attacker.set_held_item(Hand::Right, ItemStack::new(1, &Item::STICK))?;
    let feet = BlockPos::new(3, 1, 3);
    test.execute_command(&feet, "enchant @p puffkin_test:venom 2")
        .await?;
    test.assert_true(
        attacker.held_item(Hand::Right).get_enchantment_level(venom) == 2,
        "/enchant did not put the enchantment on the item its tag supports",
    )?;

    let world = server_world(&test)?;
    let player = world
        .get_player_by_id(attacker.entity_id())
        .ok_or_else(|| GameTestError::World("Missing attacker".into()))?;
    let lost_health = |victim: &Arc<dyn EntityBase>| {
        let full = health(victim);
        player.attack_strength_ticker.store(100, Ordering::Relaxed);
        player.attack(victim);
        full - health(victim)
    };
    let is_poisoned = |victim: &Arc<dyn EntityBase>| {
        victim
            .get_living_entity()
            .is_some_and(|living| living.has_effect(&StatusEffect::POISON))
    };
    test.assert_true(
        lost_health(&cow) == 1.0 && !is_poisoned(&cow),
        "The enchantment hurt what its requirements rule out",
    )?;
    // The hit of 1 + 2, and what the venom damage of 5 has on top of it.
    let lost = lost_health(&pig);
    test.assert_true(
        lost == 5.0,
        format!("The pig lost {lost} health instead of 5"),
    )?;
    test.assert_true(is_poisoned(&pig), "The pig was not poisoned")?;

    test.succeed_when(move |test| {
        let (player, world) = (player.clone(), world.clone());
        async move {
            test.assert_true(
                player.living_entity.get_attribute_value(&Attributes::ARMOR) == 4.0,
                "The enchantment gave no armor",
            )?;
            let below = test.absolute_pos(&BlockPos::new(3, 0, 3));
            let (block, state) = world.get_block_and_state_id(&below);
            let axis = block.get_property(state, PropertyKey::Axis);
            test.assert_true(
                block == &Block::OAK_LOG && axis.is_some_and(|axis| axis.value_str() == "x"),
                "The enchantment did not replace the block below and turn it",
            )
        }
    })
}
