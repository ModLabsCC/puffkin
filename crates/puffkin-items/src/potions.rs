use std::sync::Arc;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::Entity;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::entity::projectile::{
    lingering_potion::LingeringPotionEntity, splash_potion::SplashPotionEntity,
};
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::server::Server;
use puffkin_data::data_component_impl::PotionContentsImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::potion::Potion;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::statistic::StatisticCategory;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockDirection, tag};
use puffkin_util::GameMode;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

pub struct PotionItem;
pub struct SplashPotionItem;
pub struct LingeringPotionItem;

impl ItemMetadata for PotionItem {
    fn ids() -> Box<[u16]> {
        [Item::POTION.id].into()
    }
}

impl ItemMetadata for SplashPotionItem {
    fn ids() -> Box<[u16]> {
        [Item::SPLASH_POTION.id].into()
    }
}

impl ItemMetadata for LingeringPotionItem {
    fn ids() -> Box<[u16]> {
        [Item::LINGERING_POTION.id].into()
    }
}

const ROLL: f32 = -20.0;
const POWER: f32 = 0.5;
const DIVERGENCE: f32 = 1.0;
const THROW_SOUND_VOLUME: f32 = 0.5;

fn try_convert_to_mud(
    item: &mut ItemStack,
    player: &Player,
    location: BlockPos,
    face: BlockDirection,
    block: &Block,
) -> BlockActionResult {
    if face == BlockDirection::Down || !block.has_tag(&tag::Block::MINECRAFT_CONVERTIBLE_TO_MUD) {
        return BlockActionResult::Pass;
    }

    let is_water = item
        .get_data_component::<PotionContentsImpl>()
        .is_some_and(|pc| {
            pc.potion_id == Some(i32::from(Potion::WATER.id)) && pc.custom_effects.is_empty()
        });
    if !is_water {
        return BlockActionResult::Pass;
    }

    let world = player.world();
    world.play_sound(
        Sound::EntityGenericSplash,
        SoundCategory::Blocks,
        &location.to_f64(),
    );
    // Vanilla places five splash particles, two `nextDouble` each.
    world.random().skip(20);
    world.play_sound(
        Sound::ItemBottleEmpty,
        SoundCategory::Blocks,
        &location.to_f64(),
    );
    world.emit_game_event(GameEvent::FluidPlace.name(), location.to_f64());
    world.set_block_state(
        &location,
        Block::MUD.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );

    player.increment_stat(StatisticCategory::Used, i32::from(item.item.id), 1);

    let mut glass_bottle = ItemStack::new(1, &Item::GLASS_BOTTLE);
    if item.item_count == 1 && player.gamemode.load() != GameMode::Creative {
        *item = glass_bottle;
    } else if player.gamemode.load() != GameMode::Creative {
        item.decrement(1);
        let was_added = player.inventory.insert_stack_anywhere(&mut glass_bottle);
        if !was_added && !glass_bottle.is_empty() {
            world.drop_stack(&player.position().to_block_pos(), glass_bottle);
        }
    }

    BlockActionResult::Success
}

impl ItemBehaviour for PotionItem {
    fn normal_use(&self, _item: &Item, _player: &Player) -> BlockActionResult {
        // Drinking is handled by the consumable flow in the server (active hand + consumption tick).
        BlockActionResult::Pass
    }

    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        try_convert_to_mud(item, player, location, face, block)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl ItemBehaviour for SplashPotionItem {
    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        try_convert_to_mud(item, player, location, face, block)
    }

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
        if stack.is_empty() || !stack.item.works_like(&Item::SPLASH_POTION) {
            return BlockActionResult::Pass;
        }

        let position = player.position();
        let world = player.world();
        world.play_sound_fine(
            Sound::EntitySplashPotionThrow,
            SoundCategory::Players,
            &position,
            THROW_SOUND_VOLUME,
            0.4 / (world.random().next_f32() * 0.4 + 0.8),
        );
        let entity = Entity::new(world.clone(), position, &EntityType::SPLASH_POTION);
        let splash = SplashPotionEntity::new_shot(entity, player.get_entity());
        splash.set_item_stack(stack.copy_with_count(1));

        splash
            .thrown
            .shoot_from_rotation(player.get_entity(), pitch, yaw, ROLL, POWER, DIVERGENCE);

        world.spawn_entity(Arc::new(splash));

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

impl ItemBehaviour for LingeringPotionItem {
    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        try_convert_to_mud(item, player, location, face, block)
    }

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
        if stack.is_empty() || !stack.item.works_like(&Item::LINGERING_POTION) {
            return BlockActionResult::Pass;
        }

        let position = player.position();
        let world = player.world();
        world.play_sound_fine(
            Sound::EntityLingeringPotionThrow,
            SoundCategory::Neutral,
            &position,
            THROW_SOUND_VOLUME,
            0.4 / (world.random().next_f32() * 0.4 + 0.8),
        );
        let entity = Entity::new(world.clone(), position, &EntityType::LINGERING_POTION);
        let ling = LingeringPotionEntity::new_shot(entity, player.get_entity());
        ling.set_item_stack(stack.copy_with_count(1));

        ling.thrown
            .shoot_from_rotation(player.get_entity(), pitch, yaw, ROLL, POWER, DIVERGENCE);

        world.spawn_entity(Arc::new(ling));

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
