use super::BlockEntity;
use crate::world::World;
use puffkin_data::data_component_impl::{
    CustomNameImpl, DataComponentImpl, NoteBlockSoundImpl, ProfileImpl,
};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct SkullData {
    profile: Option<ProfileImpl>,
    note_block_sound: Option<NoteBlockSoundImpl>,
    custom_name: Option<CustomNameImpl>,
}

pub struct SkullBlockEntity {
    pub position: BlockPos,
    data: Mutex<SkullData>,
}

impl SkullBlockEntity {
    pub const ID: &'static str = "minecraft:skull";

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self {
            position,
            data: Mutex::default(),
        }
    }

    #[must_use]
    pub fn note_block_sound(&self) -> Option<String> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .note_block_sound
            .as_ref()
            .map(|value| value.sound.clone())
    }
}

impl BlockEntity for SkullBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &NbtCompound, position: BlockPos) -> Self {
        let data = SkullData {
            profile: nbt.get("profile").and_then(ProfileImpl::read_data),
            note_block_sound: nbt
                .get("note_block_sound")
                .and_then(NoteBlockSoundImpl::read_data),
            custom_name: nbt
                .get("custom_name")
                .or_else(|| nbt.get("CustomName"))
                .and_then(TextComponent::try_from_nbt)
                .map(|name| CustomNameImpl { name }),
        };
        Self {
            position,
            data: Mutex::new(data),
        }
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        let data = self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(profile) = &data.profile {
            nbt.put("profile", profile.write_data());
        }
        if let Some(sound) = &data.note_block_sound {
            nbt.put("note_block_sound", sound.write_data());
        }
        if let Some(name) = &data.custom_name {
            nbt.put("custom_name", name.write_data());
        }
    }

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        self.write_nbt(&mut nbt);
        Some(nbt)
    }

    fn get_custom_name(&self) -> Option<TextComponent> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .custom_name
            .as_ref()
            .map(|name| name.name.clone())
    }

    fn collect_item_components(&self, stack: &mut ItemStack) {
        let data = self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(profile) = &data.profile {
            stack.set_data_component(profile.clone());
        }
        if let Some(sound) = &data.note_block_sound {
            stack.set_data_component(sound.clone());
        }
        if let Some(name) = &data.custom_name {
            stack.set_data_component(name.clone());
        }
    }

    fn is_loot_item(&self, block: &puffkin_data::Block, stack: &ItemStack) -> bool {
        stack.item.id == block.item_id
    }

    fn collect_loot_components(&self, stack: &mut ItemStack, _tool: Option<&ItemStack>) {
        if stack.item.works_like(&Item::PLAYER_HEAD) {
            self.collect_item_components(stack);
        } else if let Some(name) = self.get_custom_name() {
            stack.set_data_component(CustomNameImpl { name });
        }
    }

    fn remove_components_from_tag(&self, nbt: &mut NbtCompound) {
        for key in ["profile", "note_block_sound", "custom_name"] {
            nbt.child_tags.remove(key);
        }
    }

    fn apply_item_components(&self, stack: &ItemStack) {
        *self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = SkullData {
            profile: stack.get_data_component::<ProfileImpl>().cloned(),
            note_block_sound: stack.get_data_component::<NoteBlockSoundImpl>().cloned(),
            custom_name: stack.get_data_component::<CustomNameImpl>().cloned(),
        };
    }

    fn set_changed(&self, world: &Arc<World>) {
        if let Some(entity) = world.get_block_entity(&self.position) {
            world.update_block_entity(&entity);
        }
    }

    fn bedrock_block_actor_data(
        &self,
        state_id: puffkin_data::BlockStateId,
    ) -> Option<NbtCompound> {
        use puffkin_data::{
            Block, BlockState,
            block_properties::{
                BlockProperties, SkeletonSkullLikeProperties, SkeletonWallSkullLikeProperties,
            },
        };

        let (block, _) = BlockState::from_id_with_block(state_id);
        let skull_type: i8 = if block.works_like(&Block::WITHER_SKELETON_SKULL)
            || block.works_like(&Block::WITHER_SKELETON_WALL_SKULL)
        {
            1
        } else if block.works_like(&Block::ZOMBIE_HEAD)
            || block.works_like(&Block::ZOMBIE_WALL_HEAD)
        {
            2
        } else if block.works_like(&Block::PLAYER_HEAD)
            || block.works_like(&Block::PLAYER_WALL_HEAD)
        {
            3
        } else if block.works_like(&Block::CREEPER_HEAD)
            || block.works_like(&Block::CREEPER_WALL_HEAD)
        {
            4
        } else if block.works_like(&Block::DRAGON_HEAD)
            || block.works_like(&Block::DRAGON_WALL_HEAD)
        {
            5
        } else if block.works_like(&Block::PIGLIN_HEAD)
            || block.works_like(&Block::PIGLIN_WALL_HEAD)
        {
            6
        } else {
            0
        };

        let (rotation, powered) = if SkeletonWallSkullLikeProperties::handles_block_id(block.id) {
            let props = SkeletonWallSkullLikeProperties::from_state_id(state_id);
            (0.0, props.powered)
        } else if SkeletonSkullLikeProperties::handles_block_id(block.id) {
            let props = SkeletonSkullLikeProperties::from_state_id(state_id);
            (f32::from(props.rotation) * 22.5, props.powered)
        } else {
            (0.0, false)
        };

        Some(
            super::bedrock::BedrockBlockActorBuilder::new("Skull", self.position)
                .put_byte("SkullType", skull_type)
                .put_float("Rotation", rotation)
                .put_bool("DoingAnimation", powered)
                .put_int("MouthTickCount", 0)
                .finish(),
        )
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
