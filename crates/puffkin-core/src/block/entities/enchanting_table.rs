use super::BlockEntity;
use puffkin_data::data_component_impl::{CustomNameImpl, DataComponentImpl};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use std::sync::Mutex;

pub struct EnchantingTableBlockEntity {
    pub position: BlockPos,
    pub custom_name: Mutex<Option<TextComponent>>,
}

impl BlockEntity for EnchantingTableBlockEntity {
    fn resource_location(&self) -> &'static str {
        Self::ID
    }

    fn get_position(&self) -> BlockPos {
        self.position
    }

    fn from_nbt(nbt: &puffkin_nbt::compound::NbtCompound, position: BlockPos) -> Self
    where
        Self: Sized,
    {
        let custom_name = nbt
            .get("CustomName")
            .and_then(CustomNameImpl::read_data)
            .map(|component| component.name);
        Self {
            position,
            custom_name: Mutex::new(custom_name),
        }
    }

    fn write_nbt(&self, nbt: &mut NbtCompound) {
        if let Some(name) = self.get_custom_name() {
            nbt.put("CustomName", CustomNameImpl { name }.write_data());
        }
    }

    fn chunk_data_nbt(&self) -> Option<NbtCompound> {
        let mut nbt = NbtCompound::new();
        self.write_nbt(&mut nbt);
        Some(nbt)
    }

    fn bedrock_block_actor_data(
        &self,
        _state_id: puffkin_data::BlockStateId,
    ) -> Option<NbtCompound> {
        let custom_name = self.get_custom_name().map(TextComponent::get_text);
        Some(
            super::bedrock::BedrockBlockActorBuilder::new("EnchantTable", self.position)
                .movable(false)
                .custom_name(custom_name.as_deref())
                .put_float("rott", 0.0)
                .finish(),
        )
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn collect_item_components(&self, stack: &mut puffkin_data::item_stack::ItemStack) {
        if let Some(name) = self.get_custom_name() {
            stack.set_data_component(CustomNameImpl { name });
        }
    }

    fn apply_item_components(&self, stack: &puffkin_data::item_stack::ItemStack) {
        if let Some(custom_name) = stack.get_data_component::<CustomNameImpl>() {
            *self
                .custom_name
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(custom_name.name.clone());
        }
    }

    fn get_custom_name(&self) -> Option<TextComponent> {
        self.custom_name
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl EnchantingTableBlockEntity {
    pub const ID: &'static str = "minecraft:enchanting_table";
    #[must_use]
    pub const fn new(position: BlockPos) -> Self {
        Self {
            position,
            custom_name: Mutex::new(None),
        }
    }
}
