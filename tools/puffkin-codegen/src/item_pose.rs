use std::{collections::BTreeMap, fs};

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use serde::Deserialize;

/// `ItemDisplayContext` in the order of its ids, without `none`.
const CONTEXTS: [&str; 9] = [
    "thirdperson_lefthand",
    "thirdperson_righthand",
    "firstperson_lefthand",
    "firstperson_righthand",
    "head",
    "gui",
    "ground",
    "fixed",
    "on_shelf",
];
/// `ItemTransform.Deserializer.MAX_TRANSLATION` and `MAX_SCALE`.
const MAX_TRANSLATION: f32 = 5.0;
const MAX_SCALE: f32 = 4.0;

#[derive(Deserialize)]
struct ItemPoses {
    poses: BTreeMap<String, BTreeMap<String, Pose>>,
    items: BTreeMap<String, PosedItem>,
}

#[derive(Deserialize, Default, Clone, Copy)]
struct Pose {
    translation: [f32; 3],
    rotation: [f32; 3],
    scale: [f32; 3],
}

#[derive(Deserialize)]
struct PosedItem {
    held: String,
    pose: String,
    #[serde(default)]
    state: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Item {
    id: u16,
}

impl Pose {
    const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
    };

    /// `ItemTransform.apply`, which mirrors what the left hand holds.
    fn tokens(&self, context: &str) -> TokenStream {
        let left = if context.ends_with("_lefthand") {
            -1.0
        } else {
            1.0
        };
        let [x, y, z] = self
            .translation
            .map(|value| (value / 16.0).clamp(-MAX_TRANSLATION, MAX_TRANSLATION));
        let translation = [x * left, y, z].map(literal);
        let [x, y, z] = self.rotation;
        let rotation = [x, y * left, z * left].map(literal);
        let scale = self
            .scale
            .map(|value| literal(value.clamp(-MAX_SCALE, MAX_SCALE)));
        quote! {
            ItemPose {
                translation: [#(#translation),*],
                rotation: [#(#rotation),*],
                scale: [#(#scale),*],
            }
        }
    }
}

fn literal(value: f32) -> Literal {
    // No -0.0
    Literal::f32_unsuffixed(value + 0.0)
}

/// Generates how clients show items in each `ItemDisplayContext`.
pub fn build() -> TokenStream {
    let ItemPoses { poses, items } =
        serde_json::from_str(&fs::read_to_string("../../assets/item_poses.json").unwrap())
            .expect("Failed to parse item_poses.json");
    let registry: BTreeMap<String, Item> =
        serde_json::from_str(&fs::read_to_string("../../assets/items.json").unwrap())
            .expect("Failed to parse items.json");

    let pose_count = Literal::usize_unsuffixed(poses.len());
    let contexts = poses.values().map(|poses| {
        let poses = CONTEXTS.map(|context| {
            poses
                .get(context)
                .unwrap_or(&Pose::IDENTITY)
                .tokens(context)
        });
        quote! { [#(#poses),*] }
    });

    let mut by_id: Vec<_> = registry
        .iter()
        .map(|(name, item)| (item.id, name, &items[name]))
        .collect();
    by_id.sort_unstable_by_key(|(id, ..)| *id);
    let item_count = Literal::usize_unsuffixed(by_id.len());
    let entries = by_id.iter().enumerate().map(|(index, (id, name, item))| {
        assert_eq!(index, usize::from(*id), "The item ids have a gap");
        let held = match item.held.as_str() {
            "flat" => format_ident!("Flat"),
            "tool" => format_ident!("Tool"),
            "block" => format_ident!("Block"),
            held => panic!("{name} is held in the unknown way {held}"),
        };
        let pose = poses.keys().position(|pose| *pose == item.pose);
        let pose = Literal::usize_unsuffixed(pose.expect("Unknown pose"));
        let state = item
            .state
            .iter()
            .map(|(key, value)| quote! { (#key, #value) });
        quote! { ItemLook { held: Held::#held, poses: &POSES[#pose], state: &[#(#state),*] } }
    });

    quote! {
        /// How the item model turns, in blocks and degrees. Vanilla `ItemTransform`.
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
            /// A picture.
            Flat,
            /// A picture that stands on its corner, like a sword.
            Tool,
            Block,
        }

        /// How clients show an item that nobody uses, custom ones like their base.
        pub struct ItemLook {
            pub held: Held,
            poses: &'static [ItemPose; 9],
            /// The properties of the block that looks like the item.
            state: &'static [(&'static str, &'static str)],
        }

        impl ItemLook {
            #[must_use]
            pub fn of(item: &crate::item::Item) -> &'static Self {
                &LOOKS[usize::from(item.base().id)]
            }

            /// The state that the item looks like, which isn't always the default one.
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

            /// The pose in an `ItemDisplayContext`.
            #[must_use]
            pub fn pose(&self, context: u8) -> &'static ItemPose {
                usize::from(context)
                    .checked_sub(1)
                    .and_then(|index| self.poses.get(index))
                    .unwrap_or(&ItemPose::IDENTITY)
            }
        }

        static POSES: [[ItemPose; 9]; #pose_count] = [#(#contexts),*];
        static LOOKS: [ItemLook; #item_count] = [#(#entries),*];
    }
}
