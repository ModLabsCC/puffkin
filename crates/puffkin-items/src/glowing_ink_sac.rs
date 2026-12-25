use puffkin_core::block::entities::sign::SignEntityRef;
use puffkin_core::item::SignApplicator;
use std::sync::{Arc, atomic::Ordering};

use puffkin_core::block::entities::BlockEntity;
use puffkin_data::item::Item;

use puffkin_core::{
    block::{UseWithItemArgs, registry::BlockActionResult},
    item::{ItemBehaviour, ItemMetadata},
};

pub struct GlowingInkSacItem;

impl ItemMetadata for GlowingInkSacItem {
    fn ids() -> Box<[u16]> {
        [Item::GLOW_INK_SAC.id].into()
    }
}

impl ItemBehaviour for GlowingInkSacItem {
    fn as_sign_applicator(&self) -> Option<&dyn SignApplicator> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl SignApplicator for GlowingInkSacItem {
    fn try_apply_to_sign(
        &self,
        args: &UseWithItemArgs<'_>,
        block_entity: &Arc<dyn BlockEntity>,
        sign: &SignEntityRef<'_>,
        is_front_text: bool,
    ) -> BlockActionResult {
        let text = sign.get_text(is_front_text);
        if !text.has_message(args.player.is_text_filtering_enabled()) {
            return BlockActionResult::PassToDefaultBlockAction;
        }
        let changed = !text.has_glowing_text.swap(true, Ordering::Relaxed);

        if !changed {
            return BlockActionResult::PassToDefaultBlockAction;
        }

        args.world.update_block_entity(block_entity);
        args.world.play_block_sound(
            puffkin_data::sound::Sound::ItemGlowInkSacUse,
            puffkin_data::sound::SoundCategory::Blocks,
            *args.position,
        );
        BlockActionResult::Success
    }
}
