use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use puffkin_core::block::entities::brushable_block::BrushableBlockBlockEntity;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::entity::projectile::{ProjectileHit, get_hit_result_on_view_vector};
use puffkin_core::entity::{EntityBase, hand_equipment_slot};
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::plugin::api::events::block::block_brush::BlockBrushEvent;
use puffkin_core::server::Server;
use puffkin_core::world::{World, areas::rule};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::{Block, BlockDirection, BlockId};
use puffkin_util::Hand;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

pub struct BrushItem;

impl ItemMetadata for BrushItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::BRUSH.id])
    }
}

impl BrushItem {
    pub const USE_DURATION: i32 = 200;
    const ANIMATION_CYCLE_TICKS: i32 = 10;

    fn calculate_hit_result(&self, player: &Player) -> Option<(BlockPos, BlockDirection)> {
        let (from, to) = self.get_start_and_end_pos(player);
        match get_hit_result_on_view_vector(player.get_entity(), from, to)? {
            ProjectileHit::Block { pos, face, .. } => Some((pos, face)),
            ProjectileHit::Entity { .. } => None,
        }
    }

    /// The draws of `BrushItem.spawnDustParticles`, which only clients see.
    fn skip_dust_particles(world: &World, block: &Block) {
        // Blocks without terrain particles or with `RenderShape.INVISIBLE`.
        if matches!(
            block.base_id(),
            BlockId::FIRE
                | BlockId::SOUL_FIRE
                | BlockId::BARRIER
                | BlockId::STRUCTURE_VOID
                | BlockId::LIGHT
                | BlockId::END_PORTAL
                | BlockId::END_GATEWAY
                | BlockId::MOVING_PISTON
        ) {
            return;
        }
        let particles = world.random().next_inbetween_i32_exclusive(7, 12);
        world.random().skip(particles * 4);
    }

    fn stroke(player: &Player, hand: Hand, stack: &ItemStack, pos: BlockPos, face: BlockDirection) {
        let world = player.world();
        let block = world.get_block(&pos);
        Self::skip_dust_particles(&world, block);
        if !world.may_change_block(rule::BREAK, player, &pos) {
            return;
        }
        let sound = match block.base_id() {
            BlockId::SUSPICIOUS_SAND => Sound::ItemBrushBrushingSand,
            BlockId::SUSPICIOUS_GRAVEL => Sound::ItemBrushBrushingGravel,
            _ => Sound::ItemBrushBrushingGeneric,
        };
        let play_sound = || {
            world.play_sound_expect(player, sound, SoundCategory::Blocks, &pos.to_centered_f64());
        };
        let entity = world.get_block_entity(&pos);
        let Some((entity, brushable)) = entity.as_ref().and_then(|entity| {
            entity
                .as_any()
                .downcast_ref::<BrushableBlockBlockEntity>()
                .map(|brushable| (entity, brushable))
        }) else {
            play_sound();
            return;
        };
        let Some(user) = world.get_player_by_uuid(player.gameprofile.id) else {
            return;
        };
        let event = BlockBrushEvent::new(pos, world.clone(), user, stack.clone());
        if world.fire_block_event(&pos, block, event).is_none()
            || player.is_spectator()
            || !Arc::ptr_eq(&player.world(), &world)
            || !world
                .get_block_entity(&pos)
                .is_some_and(|current| Arc::ptr_eq(entity, &current))
            || !player
                .inventory
                .get_stack_in_hand(hand)
                .are_items_and_components_equal(stack)
        {
            return;
        }
        play_sound();
        if brushable.brush(&world, player, face, stack)
            && player
                .inventory
                .get_stack_in_hand(hand)
                .are_items_and_components_equal(stack)
            && player.damage_item_in_slot(&hand_equipment_slot(hand), 1)
            && player.inventory.get_stack_in_hand(hand).is_empty()
        {
            player.living_entity.clear_active_hand();
        }
    }
}

impl ItemBehaviour for BrushItem {
    fn use_on_block_with_hand(
        &self,
        stack: &mut ItemStack,
        player: &Player,
        _location: BlockPos,
        _face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
        hand: Hand,
    ) -> BlockActionResult {
        if !player.may_build()
            && !stack
                .get_data_component::<puffkin_data::data_component_impl::CanPlaceOnImpl>()
                .is_some_and(|predicate| predicate.matches_block(block))
        {
            return BlockActionResult::Pass;
        }
        if player.living_entity.item_use_time.load(Ordering::Relaxed) == 0
            && self.calculate_hit_result(player).is_some()
        {
            player
                .living_entity
                .set_active_hand(hand, stack.clone(), Self::USE_DURATION);
        }
        player.apply_use_cooldown(stack);
        BlockActionResult::Consume
    }

    fn on_use_tick(&self, _stack: &ItemStack, user: &dyn EntityBase, remaining: i32) {
        let Some(player) = user.get_player() else {
            return;
        };
        let living = &player.living_entity;
        let hand = *living
            .active_hand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(hand) = hand else { return };
        let stack = player.inventory.get_stack_in_hand(hand);
        if remaining <= 0
            || player.is_spectator()
            || stack.is_empty()
            || !stack.item.works_like(&Item::BRUSH)
        {
            living.clear_active_hand();
            return;
        }
        let Some((pos, face)) = self.calculate_hit_result(player) else {
            living.clear_active_hand();
            return;
        };
        if remaining == 1 {
            player.apply_use_cooldown(&stack);
            living.clear_active_hand();
            return;
        }
        if (Self::USE_DURATION - remaining + 1) % Self::ANIMATION_CYCLE_TICKS == 5 {
            Self::stroke(player, hand, &stack, pos, face);
        }
    }

    fn get_use_duration(&self) -> i32 {
        Self::USE_DURATION
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
