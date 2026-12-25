pub mod common;
pub mod potion;
pub mod projectile_weapon;
pub mod registry;

use std::any::Any;
use std::sync::Arc;

use crate::block::entities::{BlockEntity, sign::SignEntityRef};
use crate::block::placement::PlacementTarget;
use crate::block::registry::BlockActionResult;
use crate::block::{BlockPlaceContext, UseWithItemArgs};
use crate::entity::EntityBase;
use crate::entity::player::Player;
use crate::server::Server;
use crate::world::World;
use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{self, Taggable};
use puffkin_util::Hand;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

pub fn record_item_use(player: &Player, item: &Item) {
    // Rods and filled maps award the statistic only after a successful cast or banner use.
    if item.id != Item::FISHING_ROD.id && !item.has_tag(&tag::Item::MINECRAFT_CLONABLE_MAPS) {
        player.increment_stat(
            puffkin_data::statistic::StatisticCategory::Used,
            i32::from(item.id),
            1,
        );
    }
}

/// An item that changes a sign it is used on. Vanilla `SignApplicator`.
pub trait SignApplicator: Send + Sync {
    fn try_apply_to_sign(
        &self,
        args: &UseWithItemArgs<'_>,
        block_entity: &Arc<dyn BlockEntity>,
        sign: &SignEntityRef<'_>,
        is_front_text: bool,
    ) -> BlockActionResult;
}

pub trait ItemMetadata {
    fn ids() -> Box<[u16]>;
}

pub trait ItemBehaviour: Send + Sync {
    /// Vanilla `Item.use`. The result decides whether the player swings.
    fn normal_use(&self, _item: &Item, _player: &Player) -> BlockActionResult {
        BlockActionResult::Pass
    }

    /// Handles an item use with the rotation reported for that action.
    ///
    /// Java clients include this rotation in the use-item packet. Item behaviours
    /// that perform a raycast should override this method instead of relying on
    /// the player's potentially stale entity rotation.
    fn normal_use_with_rotation(
        &self,
        item: &Item,
        player: &Player,
        _yaw: f32,
        _pitch: f32,
    ) -> BlockActionResult {
        self.normal_use(item, player)
    }

    /// Handles an item use with the rotation and the hand reported for that
    /// action, where [`Hand::Right`] is the main hand.
    ///
    /// Defaults to [`Self::normal_use_with_rotation`] so item behaviours that do
    /// not care about the hand keep working unchanged.
    fn normal_use_with_hand(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        _hand: Hand,
    ) -> BlockActionResult {
        self.normal_use_with_rotation(item, player, yaw, pitch)
    }

    #[expect(clippy::too_many_arguments)]
    fn use_on_block(
        &self,
        _item: &mut ItemStack,
        _player: &Player,
        _location: BlockPos,
        _face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        _block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        BlockActionResult::Pass
    }

    #[expect(clippy::too_many_arguments)]
    fn use_on_block_with_hand(
        &self,
        stack: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        cursor_pos: Vector3<f32>,
        block: &Block,
        server: &Server,
        _hand: Hand,
    ) -> BlockActionResult {
        self.use_on_block(stack, player, location, face, cursor_pos, block, server)
    }

    fn use_on_entity(
        &self,
        _item: &mut ItemStack,
        _player: &Player,
        _entity: Arc<dyn EntityBase>,
    ) -> bool {
        false
    }

    fn on_stopped_using(&self, _stack: &ItemStack, _player: &Player) {}

    fn on_spear_jab(&self, _stack: &ItemStack, _player: &Player) {}

    fn on_use_tick(
        &self,
        _stack: &ItemStack,
        _user: &dyn crate::entity::EntityBase,
        _remaining_use_ticks: i32,
    ) {
    }

    /// Returns the maximum number of ticks this item can be used for.
    /// Return 0 if the item does not have a behaviour-driven use duration.
    fn get_use_duration(&self) -> i32 {
        0
    }

    fn can_mine(&self, _player: &Player) -> bool {
        true
    }

    /// Vanilla `BlockItem.updatePlacementContext`: moves the block of this item to another
    /// position. `None` cancels the placement.
    fn update_placement_context(
        &self,
        _world: &World,
        _player: &Player,
        _place_context: &BlockPlaceContext,
        target: PlacementTarget,
    ) -> Option<PlacementTarget> {
        Some(target)
    }

    /// Vanilla `BlockItem.mustSurvive`: whether the placed block has to be able to survive where it goes.
    fn must_survive(&self) -> bool {
        true
    }

    fn get_start_and_end_pos(&self, player: &Player) -> (Vector3<f64>, Vector3<f64>) {
        let (yaw, pitch) = player.rotation();
        self.get_start_and_end_pos_with_rotation(player, yaw, pitch)
    }

    fn get_start_and_end_pos_with_rotation(
        &self,
        player: &Player,
        yaw: f32,
        pitch: f32,
    ) -> (Vector3<f64>, Vector3<f64>) {
        let start_pos = player.eye_position();
        let (yaw_rad, pitch_rad) = (f64::from(yaw.to_radians()), f64::from(pitch.to_radians()));
        let block_interaction_range = player.block_interaction_range();
        let direction = Vector3::new(
            -yaw_rad.sin() * pitch_rad.cos() * block_interaction_range,
            -pitch_rad.sin() * block_interaction_range,
            pitch_rad.cos() * yaw_rad.cos() * block_interaction_range,
        );

        let end_pos = start_pos.add(&direction);
        (start_pos, end_pos)
    }

    fn as_sign_applicator(&self) -> Option<&dyn SignApplicator> {
        None
    }

    fn as_any(&self) -> &dyn Any;
}
