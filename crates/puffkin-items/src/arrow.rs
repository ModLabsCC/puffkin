use std::any::Any;

use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_data::item::Item;

pub struct ArrowItem;

impl ItemMetadata for ArrowItem {
    fn ids() -> Box<[u16]> {
        Box::new([
            Item::ARROW.id,
            Item::TIPPED_ARROW.id,
            Item::SPECTRAL_ARROW.id,
        ])
    }
}

impl ItemBehaviour for ArrowItem {
    fn as_any(&self) -> &dyn Any {
        self
    }
}
