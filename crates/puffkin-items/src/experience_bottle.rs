use std::any::Any;
use std::sync::Arc;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::entity::projectile::experience_bottle::ExperienceBottleEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::statistic::StatisticCategory;
use puffkin_util::Hand;

const ROLL: f32 = -20.0;
const POWER: f32 = 0.7;
const DIVERGENCE: f32 = 1.0;

pub struct ExperienceBottleItem;

impl ItemMetadata for ExperienceBottleItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::EXPERIENCE_BOTTLE.id])
    }
}

impl ItemBehaviour for ExperienceBottleItem {
    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let world = player.world();
        let pos = player.position();
        world.play_sound_fine(
            Sound::EntityExperienceBottleThrow,
            SoundCategory::Neutral,
            &pos,
            0.5,
            0.4 / (world.random().next_f32() * 0.4 + 0.8),
        );

        let inventory = player.inventory();
        let mut stack = inventory.get_stack_in_hand(hand);
        let entity = Entity::new(world.clone(), pos, &EntityType::EXPERIENCE_BOTTLE);
        let bottle = ExperienceBottleEntity::new_shot(entity, player.get_entity());
        bottle.set_item_stack(stack.copy_with_count(1));

        bottle
            .thrown
            .shoot_from_rotation(player.get_entity(), pitch, yaw, ROLL, POWER, DIVERGENCE);
        world.spawn_entity(Arc::new(bottle));

        stack.decrement_unless_creative(player.gamemode.load(), 1);
        inventory.set_stack_in_hand(hand, stack);
        player.increment_stat(StatisticCategory::Used, i32::from(item.id), 1);
        BlockActionResult::Success
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
