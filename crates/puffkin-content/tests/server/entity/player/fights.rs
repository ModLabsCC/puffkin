use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use crate::test_support::{java_sound_recipient, server};
use puffkin_core::entity::player::Player;
use puffkin_core::entity::projectile::abstract_arrow;
use puffkin_core::entity::projectile::arrow::{ArrowEntity, ArrowPickup};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::damage::DamageType;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::game_rules::{GameRule, GameRuleValue};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn players_only_hurt_each_other_if_the_game_rule_allows_it()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let place = Vector3::new(3.5, 64.0, 3.5);
    let chunk = puffkin_util::math::position::BlockPos::floored_v(place).chunk_position();
    (world.level.loaded_chunks).insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    let (attacker, _peer) = java_sound_recipient(&server, &world, "attacker")?;
    let (victim, _other_peer) = java_sound_recipient(&server, &world, "victim")?;
    for player in [&attacker, &victim] {
        player.set_client_loaded(true);
        player.get_entity().set_pos(place);
    }

    let heal = |player: &Player| {
        player.living_entity.hurt_cooldown.store(0, Relaxed);
        player.living_entity.set_health(20.0);
    };
    let is_hurt = |does: &dyn Fn()| {
        heal(&victim);
        does();
        victim.living_entity.health.load() < 20.0
    };
    let target: Arc<dyn EntityBase> = victim.clone();
    let hits = || attacker.attack(&target);
    // What a player causes counts as well, such as the explosion of their TNT
    let causes = || {
        victim.damage_with_context(
            victim.as_ref(),
            5.0,
            DamageType::PLAYER_EXPLOSION,
            None,
            None,
            Some(attacker.as_ref()),
        );
    };
    let falls = || {
        victim.damage(victim.as_ref(), 5.0, DamageType::GENERIC);
    };
    let arrow = ArrowEntity::new_shot_with_weapon(
        Entity::new(world.clone(), place, &EntityType::ARROW),
        attacker.get_entity(),
        &ItemStack::new(1, &Item::ARROW),
        &ItemStack::new(1, &Item::BOW),
        ArrowPickup::Allowed,
    );
    let is_shot = || abstract_arrow::can_hit_entity(&arrow, victim.as_ref());

    assert!(is_hurt(&hits) && is_hurt(&causes) && is_hurt(&falls) && is_shot());
    assert!(world.set_game_rule(&GameRule::Pvp, GameRuleValue::Bool(false)));
    assert!(!is_hurt(&hits) && !is_hurt(&causes) && !is_shot());
    assert!(is_hurt(&falls), "only what other players do is off");
    assert!(world.set_game_rule(&GameRule::Pvp, GameRuleValue::Bool(true)));
    assert!(is_hurt(&hits) && is_shot());

    server.shutdown().await;
    Ok(())
}
