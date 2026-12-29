/* This file is generated. Do not edit manually. */
#[doc = r" How the item model turns, in blocks and degrees. Vanilla `ItemTransform`."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemPose {
    pub translation: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}
impl ItemPose {
    pub const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    #[doc = r" A picture."]
    Flat,
    #[doc = r" A picture that stands on its corner, like a sword."]
    Tool,
    Block,
}
#[doc = r" How clients show an item that nobody uses, custom ones like their base."]
pub struct ItemLook {
    pub held: Held,
    poses: &'static [ItemPose; 9],
    #[doc = r" The properties of the block that looks like the item."]
    state: &'static [(&'static str, &'static str)],
}
impl ItemLook {
    #[must_use]
    pub fn of(item: &crate::item::Item) -> &'static Self {
        &LOOKS[usize::from(item.base().id)]
    }
    #[doc = r" The state that the item looks like, which isn't always the default one."]
    #[must_use]
    pub fn block_state(item: &crate::item::Item) -> Option<crate::BlockStateId> {
        let block = crate::Block::from_item_id(item.base().id)?;
        let state: Vec<_> = Self::of(item)
            .state
            .iter()
            .filter_map(|(key, value)| crate::Property::from_str_pair(key, value))
            .collect();
        Some(if state.is_empty() {
            block.default_state.id
        } else {
            block.from_properties(&state).to_state_id(block)
        })
    }
    #[doc = r" The pose in an `ItemDisplayContext`."]
    #[must_use]
    pub fn pose(&self, context: u8) -> &'static ItemPose {
        usize::from(context)
            .checked_sub(1)
            .and_then(|index| self.poses.get(index))
            .unwrap_or(&ItemPose::IDENTITY)
    }
}
static POSES: [[ItemPose; 9]; 58] = [
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 135.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.025, 0.1, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.8, 0.8, 0.8],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.3125, -0.5625],
            rotation: [-60.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 135.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [45.0, -45.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [45.0, 45.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 135.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.6, 0.6, 0.6],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 135.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 135.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.140625, 0.015625],
            rotation: [53.0, 0.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.140625, 0.015625],
            rotation: [53.0, 0.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [-0.015625, 0.0, 0.0],
            rotation: [0.0, -45.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, -0.296875, -0.859375],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.203125, -0.1875, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.159375, -0.084375],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.3, 0.3, 0.3],
        },
        ItemPose {
            translation: [0.0, -0.0625, -0.421875],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.25],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 135.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -90.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 135.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, -0.125],
            rotation: [30.0, -340.0, 0.0],
            scale: [0.23, 0.23, 0.23],
        },
        ItemPose {
            translation: [0.0, 0.1875, -0.125],
            rotation: [30.0, 340.0, 0.0],
            scale: [0.23, 0.23, 0.23],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [30.0, -340.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [30.0, 340.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.625, -0.5],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.125, 0.1875, 0.0],
            rotation: [30.0, 340.0, 0.0],
            scale: [0.5325, 0.5325, 0.5325],
        },
        ItemPose {
            translation: [0.0, 0.0625, 0.125],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.25, -0.1875],
            rotation: [270.0, 180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.90625, 0.15625],
            rotation: [90.0, 0.0, 0.0],
            scale: [0.9375, 0.9375, 0.9375],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, -0.125],
            rotation: [30.0, -340.0, 0.0],
            scale: [0.23, 0.23, 0.23],
        },
        ItemPose {
            translation: [0.0, 0.1875, -0.125],
            rotation: [30.0, 340.0, 0.0],
            scale: [0.23, 0.23, 0.23],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [30.0, -340.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [30.0, 340.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.625, -0.5],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.125, 0.1875, 0.0],
            rotation: [30.0, 340.0, 0.0],
            scale: [0.5325, 0.5325, 0.5325],
        },
        ItemPose {
            translation: [0.0, 0.0625, 0.125],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.25, -0.125],
            rotation: [270.0, 180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.90625, 0.15625],
            rotation: [90.0, 0.0, 0.0],
            scale: [0.9375, 0.9375, 0.9375],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, -0.1875, -0.375],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, -0.0625, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [0.8, 0.8, 0.8],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, -0.1875, -0.375],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, -0.0625, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [0.8, 0.8, 0.8],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 135.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.125, 0.03125],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.03125],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.53125, 0.25, 0.0],
            rotation: [-180.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.1875, 0.0625, 0.0],
            rotation: [75.0, -135.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [-0.1875, 0.0625, 0.0],
            rotation: [75.0, 135.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, 135.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.15625, -0.09375, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, -0.0859375],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, -0.25],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.25],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.125],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.125],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.2625, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.2625, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 45.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 135.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.875, -0.3125],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.0625, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.0625, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.070625, 0.0, 0.070625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, -0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.03125],
            rotation: [0.0, -90.0, 55.0],
            scale: [0.85, 0.85, 0.85],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.03125],
            rotation: [0.0, -90.0, 55.0],
            scale: [0.85, 0.85, 0.85],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, -0.28125, -0.40625],
            rotation: [0.0, 0.0, -45.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0625, -0.125, 0.15625],
            rotation: [-80.0, 280.0, -40.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [-0.0625, -0.125, 0.15625],
            rotation: [-80.0, 260.0, -40.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.0],
            rotation: [0.0, 0.0, 45.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0],
            rotation: [0.0, 0.0, 45.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [-0.5, 0.03125, -0.34375],
            rotation: [55.0, 85.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [-0.4375, -0.25, -0.4375],
            rotation: [0.0, 90.0, -60.0],
            scale: [0.8, 0.8, 0.8],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -315.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 315.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -315.0, 0.0],
            scale: [0.8, 0.8, 0.8],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 315.0, 0.0],
            scale: [0.8, 0.8, 0.8],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [-0.125, 0.00625, -0.1875],
            rotation: [-90.0, 0.0, -30.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.125, 0.00625, -0.1875],
            rotation: [-90.0, 0.0, -60.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [-90.0, 0.0, -35.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [-90.0, 0.0, -55.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.125, 0.03125],
            rotation: [0.0, -90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.03125],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 1.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.5, 1.5, 1.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [0.6, 0.6, 0.6],
        },
        ItemPose {
            translation: [0.0, 0.0625, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, -0.0625, 0.125],
            rotation: [0.0, -180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, -0.0625, 0.125],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [-0.125, 0.125, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [0.6, 0.6, 0.6],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.25, 1.25, 1.25],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [-0.0625, 0.8125, 0.4375],
            rotation: [0.0, 0.0, 45.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.03125],
            rotation: [0.0, -90.0, 55.0],
            scale: [0.85, 0.85, 0.85],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.03125],
            rotation: [0.0, -90.0, 55.0],
            scale: [0.85, 0.85, 0.85],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, -90.0, 55.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, -90.0, 55.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.05],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.05],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.15625],
            rotation: [0.0, 90.0, 55.0],
            scale: [0.85, 0.85, 0.85],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.15625],
            rotation: [0.0, 90.0, 55.0],
            scale: [0.85, 0.85, 0.85],
        },
        ItemPose {
            translation: [0.0, 0.1, 0.05],
            rotation: [0.0, 90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.1, 0.05],
            rotation: [0.0, 90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.0, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.0, 0.070625],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.0, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0625, -0.0625, 0.0],
            rotation: [0.0, -100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [-0.0625, -0.0625, 0.0],
            rotation: [0.0, 100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, -100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, 100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.875, -0.3125],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.171875, -0.171875, -0.40625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.8, 0.8, 0.8],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.875, -0.3125],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.375, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0625, -0.0625, 0.0],
            rotation: [0.0, -100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [-0.0625, -0.0625, 0.0],
            rotation: [0.0, 100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, -100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, 100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [-0.625, 0.375, 0.75],
            rotation: [0.0, -90.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.625, 0.375, -0.25],
            rotation: [0.0, 90.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [-0.625, 0.0, -0.625],
            rotation: [0.0, -180.0, -5.0],
            scale: [1.25, 1.25, 1.25],
        },
        ItemPose {
            translation: [-0.625, 0.109375, -0.625],
            rotation: [0.0, 180.0, 5.0],
            scale: [1.25, 1.25, 1.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.125, 0.1875, 0.0],
            rotation: [15.0, -25.0, -5.0],
            scale: [0.65, 0.65, 0.65],
        },
        ItemPose {
            translation: [0.125, 0.25, 0.125],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [-0.28125, 0.28125, -0.3125],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.6875, 1.15625, 0.54375],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.4, 1.4, 1.4],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.375, 0.0],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.375, 0.0],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.875, -0.3125],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.4375, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -225.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.2, 0.0],
            rotation: [0.0, 45.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 225.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.125, 0.125],
            rotation: [5.0, 270.0, -40.0],
            scale: [1.7, 1.7, 0.85],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.125],
            rotation: [5.0, 270.0, -40.0],
            scale: [1.7, 1.7, 0.85],
        },
        ItemPose {
            translation: [-0.195625, 0.125, 0.008125],
            rotation: [-20.0, 90.0, -35.0],
            scale: [1.36, 1.36, 0.68],
        },
        ItemPose {
            translation: [0.195625, 0.125, 0.008125],
            rotation: [-20.0, 90.0, -35.0],
            scale: [1.36, 1.36, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, -1.0],
            rotation: [90.0, 0.0, 0.0],
            scale: [1.6, 1.6, 1.6],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0625, -0.0625, 0.0],
            rotation: [0.0, -100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [-0.0625, -0.0625, 0.0],
            rotation: [0.0, 100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, -100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, -0.125, 0.0],
            rotation: [0.0, 100.0, 0.0],
            scale: [0.9, 0.9, 0.9],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.125, 0.03125],
            rotation: [0.0, -90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.03125],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 1.0, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.5, 1.5, 1.5],
        },
        ItemPose {
            translation: [0.0, -0.203125, 0.0],
            rotation: [30.0, 20.0, 0.0],
            scale: [0.5325, 0.5325, 0.5325],
        },
        ItemPose {
            translation: [0.0, 0.0625, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -315.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 315.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -315.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 315.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, 45.0, -180.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, -45.0, 180.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, 45.0, -180.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.3125, 0.0],
            rotation: [0.0, -45.0, 180.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 1.40625, 0.0],
            rotation: [0.0, 180.0, 180.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [30.0, 45.0, 180.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 180.0],
            scale: [0.35, 0.35, 0.35],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 180.0, 180.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.5, 0.0],
            rotation: [0.0, 0.0, 180.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0625],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.55, 0.55, 0.55],
        },
        ItemPose {
            translation: [-0.070625, 0.2, 0.070625],
            rotation: [0.0, 90.0, -25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.070625, 0.2, 0.070625],
            rotation: [0.0, -90.0, 25.0],
            scale: [0.68, 0.68, 0.68],
        },
        ItemPose {
            translation: [0.0, 0.8125, 0.4375],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [-0.03125, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, -315.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.15625, 0.0],
            rotation: [75.0, 315.0, 0.0],
            scale: [0.375, 0.375, 0.375],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, -315.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 315.0, 0.0],
            scale: [0.4, 0.4, 0.4],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [0.625, 0.625, 0.625],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.25, 0.25, 0.25],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
    [
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [45.0, -45.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [45.0, 45.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [30.0, 45.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.1875, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.25, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.5, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [2.0, 2.0, 2.0],
        },
    ],
    [
        ItemPose {
            translation: [-0.1875, 1.0625, 0.75],
            rotation: [0.0, -60.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.6875, 1.0625, -0.125],
            rotation: [0.0, 60.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [-0.8125, 1.0625, 0.0625],
            rotation: [0.0, -90.0, 25.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [-0.1875, 1.0625, 0.0625],
            rotation: [0.0, -90.0, 25.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.125, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [0.5, 0.5, 0.5],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 180.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
        ItemPose {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    ],
];
static LOOKS: [ItemLook; 1686] = [
    ItemLook {
        held: Held::Block,
        poses: &POSES[22],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("snowy", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("snowy", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("dusted", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("dusted", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[6],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[10],
        state: &[("age", "0"), ("facing", "north")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[39],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[24],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[47],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[19],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[31],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[4],
        state: &[("facing", "up")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("age", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y"), ("creaking_heart_state", "uprooted")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("moisture", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north"), ("lit", "false")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("layers", "1")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[2],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[9],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("snowy", "false")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[5],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("bloom", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("can_summon", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("eye", "false"), ("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("conditional", "false"), ("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[13],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[13],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[13],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[21],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("conditional", "false"), ("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("conditional", "false"), ("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[55],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[17],
        state: &[("facing", "south")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[3],
        state: &[("facing", "north"), ("hydration", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("age", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[29],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("bottom", "false")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("facing", "north"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[7],
        state: &[("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[18],
        state: &[("facing", "up"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("inverted", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("sculk_sensor_phase", "inactive")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[1],
        state: &[("facing", "north"), ("sculk_sensor_phase", "inactive")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("power", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("power", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("powered", "false")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "north"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[20],
        state: &[("facing", "east"), ("half", "bottom"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[15],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[16],
        state: &[("facing", "south"), ("in_wall", "false"), ("open", "false")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[38],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[38],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("orientation", "north_up")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("mode", "start")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[26],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[33],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[38],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[49],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[28],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[25],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[14],
        state: &[("facing", "north"), ("part", "head")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[12],
        state: &[("facing", "south"), ("part", "head")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[
            ("crafting", "false"),
            ("orientation", "north_up"),
            ("triggered", "false"),
        ],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[37],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[56],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[56],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[56],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[56],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[56],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[32],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[56],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[42],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[51],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[45],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[48],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[48],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[48],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[48],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[48],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[48],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[48],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Tool,
        poses: &POSES[36],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[54],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[57],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[30],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[35],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("facing", "up"), ("open", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north"), ("lit", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north"), ("lit", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("face", "floor"), ("facing", "north")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("facing", "north")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north"), ("honey_level", "0")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[8],
        state: &[("facing", "north"), ("honey_level", "0")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("type", "bottom")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[11],
        state: &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
        ],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("charges", "0")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[46],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[43],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[41],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[23],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[40],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[44],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[50],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("axis", "y")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[27],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("lit", "false"), ("powered", "false")],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[52],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[53],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[("ominous", "false"), ("trial_spawner_state", "cooldown")],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
    ItemLook {
        held: Held::Block,
        poses: &POSES[0],
        state: &[
            ("facing", "north"),
            ("ominous", "false"),
            ("vault_state", "inactive"),
        ],
    },
    ItemLook {
        held: Held::Flat,
        poses: &POSES[34],
        state: &[],
    },
];
