use std::sync::Arc;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::Entity;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::entity::projectile::ice_ball::IceBallEntity;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::sound::Sound;
use puffkin_data::statistic::StatisticCategory;

pub struct IceBallItem;

impl ItemMetadata for IceBallItem {
    fn ids() -> Box<[u16]> {
        [Item::ICE_BALL.id].into()
    }
}

const PROJECTILE_SHOOT_POWER: f32 = 1.5;
const THROW_SOUND_VOLUME: f32 = 0.5;

impl ItemBehaviour for IceBallItem {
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
        if stack.is_empty() || !stack.item.works_like(&Item::ICE_BALL) {
            return BlockActionResult::Pass;
        }

        let position = player.position();
        let world = player.world();
        world.play_sound_fine(
            Sound::EntityIceBallThrow,
            puffkin_data::sound::SoundCategory::Players,
            &position,
            THROW_SOUND_VOLUME,
            0.4 / (world.random().next_f32() * 0.4 + 0.8),
        );
        let entity = Entity::new(world.clone(), position, &EntityType::ICE_BALL);
        let ice_ball = IceBallEntity::new_shot(entity, player.get_entity());
        ice_ball.thrown.shoot_from_rotation(
            player.get_entity(),
            pitch,
            yaw,
            0.0,
            PROJECTILE_SHOOT_POWER,
            1.0,
        );
        ice_ball.set_item_stack(stack.copy_with_count(1));
        world.spawn_entity(Arc::new(ice_ball));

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
