use std::sync::Arc;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::Entity;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::entity::projectile::egg::EggEntity;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::sound::Sound;
use puffkin_data::statistic::StatisticCategory;

pub struct EggItem;

impl ItemMetadata for EggItem {
    fn ids() -> Box<[u16]> {
        [Item::EGG.id, Item::BLUE_EGG.id, Item::BROWN_EGG.id].into()
    }
}

const POWER: f32 = 1.5;
const THROW_SOUND_VOLUME: f32 = 0.5;

impl ItemBehaviour for EggItem {
    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, puffkin_util::Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        _item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: puffkin_util::Hand,
    ) -> BlockActionResult {
        let mut stack = match hand {
            puffkin_util::Hand::Right => player.inventory.held_item(),
            puffkin_util::Hand::Left => player.inventory.off_hand_item(),
        };
        if stack.is_empty() || !Self::ids().contains(&stack.item.base().id) {
            return BlockActionResult::Pass;
        }

        let position = player.position();
        let world = player.world();
        world.play_sound_fine(
            Sound::EntityEggThrow,
            puffkin_data::sound::SoundCategory::Players,
            &position,
            THROW_SOUND_VOLUME,
            0.4 / (world.random().next_f32() * 0.4 + 0.8),
        );

        let entity = Entity::new(world.clone(), position, &EntityType::EGG);
        let egg = EggEntity::new_shot(entity, player.get_entity());

        // Propagate the item stack so clients show correct variant
        egg.set_item_stack(stack.copy_with_count(1));

        egg.thrown
            .shoot_from_rotation(player.get_entity(), pitch, yaw, 0.0, POWER, 1.0);
        world.spawn_entity(Arc::new(egg));

        let item_id = stack.item.id;
        stack.decrement_unless_creative(player.gamemode.load(), 1);
        match hand {
            puffkin_util::Hand::Right => player.inventory.set_held_item(stack),
            puffkin_util::Hand::Left => player
                .inventory
                .set_stack_in_hand(puffkin_util::Hand::Left, stack),
        }
        player.increment_stat(StatisticCategory::Used, i32::from(item_id), 1);
        BlockActionResult::Success
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
