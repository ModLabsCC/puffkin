//! Custom items that Bedrock players see with a picture of their own, see
//! [`puffkin_data::custom_item`].

use std::collections::BTreeSet;

use puffkin_data::{
    Block, BlockId,
    data_component::DataComponent,
    data_component_impl::{
        ConsumableImpl, ConsumeAnimation, CookingFuelImpl, EnchantableImpl, FoodImpl, IDSet,
        ToolImpl, UseCooldownImpl, UseEffectsImpl,
    },
    item::{Item, JavaToBedrockItemMapping},
    item_pose::{Held, ItemLook},
    item_stack::ItemStack,
    tag::Taggable,
};
use puffkin_nbt::{Nbt, compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    bedrock::{
        client::item_registry::ItemData,
        network_item::{
            ItemStackWrapper, NetworkItemDescriptor, NetworkItemStackDescriptor, stack_from_bedrock,
        },
    },
    codec::{var_int::VarInt, var_uint::VarUInt},
};
use puffkin_util::translation::Locale;

/// Above the ids of the game's items.
const FIRST_ID: i16 = 10_000;
/// `ItemVersion` of items that consist of components.
const DATA_DRIVEN: i32 = 1;
const TICKS_PER_SECOND: f32 = 20.0;

/// The items of the game that a Bedrock client treats in a way that no component describes.
const BUILT_IN_USES: [&Item; 9] = [
    &Item::BOW,
    &Item::BRUSH,
    &Item::BUCKET,
    &Item::CROSSBOW,
    &Item::FISHING_ROD,
    &Item::GLASS_BOTTLE,
    &Item::SPYGLASS,
    &Item::TRIDENT,
    &Item::WRITTEN_BOOK,
];
const COMPONENTS_WITH_BUILT_IN_USES: [DataComponent; 6] = [
    DataComponent::BundleContents,
    DataComponent::Equippable,
    DataComponent::Instrument,
    DataComponent::KineticWeapon,
    DataComponent::MapDecorations,
    DataComponent::WritableBookContent,
];

/// Whether an item that works like `base` can have its own picture on Bedrock. The client draws a
/// bow, wears armor and places blocks only with the items of the game.
#[must_use]
pub fn can_have_picture(base: &Item) -> bool {
    Block::from_item_id(base.id).is_none()
        && !BUILT_IN_USES.contains(&base)
        && !base
            .components
            .iter()
            .any(|(id, _)| COMPONENTS_WITH_BUILT_IN_USES.contains(id))
}

/// The id of a custom item, whether or not a client knows it.
fn custom_id(item: &Item) -> Option<i16> {
    item.custom?.picture.as_ref()?;
    let index = i16::try_from(item.id.checked_sub(Item::BUILT_IN_COUNT)?).ok()?;
    FIRST_ID.checked_add(index)
}

/// The key of an item's picture in `textures/item_texture.json`.
#[must_use]
pub fn icon(item: &Item) -> String {
    item.registry_key.replace(':', ".").replace('/', "_")
}

/// What a client calls an item.
pub struct BedrockName {
    pub name: &'static str,
    pub id: i16,
    pub data: u32,
    pub block_state: u16,
}

/// Which custom items a client can show. It only learns of them when it joins, so for those that a
/// reload adds it needs their base.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnownItems {
    /// Java's id after the last one.
    end: u16,
}

impl KnownItems {
    /// Those in `items`, which are [`puffkin_data::custom_item::all`].
    #[must_use]
    pub fn new(items: &[&Item]) -> Self {
        Self {
            end: items.last().map_or(0, |item| item.id + 1),
        }
    }

    fn custom_id(self, item: &Item) -> Option<i16> {
        custom_id(item).filter(|_| item.id < self.end)
    }

    #[must_use]
    pub fn name(self, item: &Item) -> Option<BedrockName> {
        if let Some(id) = self.custom_id(item) {
            return Some(BedrockName {
                name: item.registry_key,
                id,
                data: 0,
                block_state: 0,
            });
        }
        let mapping = JavaToBedrockItemMapping::from_java_item_id(item.base().id)?;
        Some(BedrockName {
            name: mapping.bedrock_item.registry_key,
            id: mapping.bedrock_item.id,
            data: mapping.bedrock_data,
            block_state: mapping.bedrock_block_state,
        })
    }

    #[must_use]
    pub fn stack(self, stack: &ItemStack) -> NetworkItemStackDescriptor {
        let mut descriptor = NetworkItemStackDescriptor::from(stack);
        if let Some(id) = self.custom_id(stack.item) {
            descriptor.id = id;
            descriptor.aux_value = VarUInt(0);
            descriptor.block_runtime_id = VarUInt(0);
        }
        descriptor
    }

    #[must_use]
    pub fn wrapped_stack(self, stack: &ItemStack) -> ItemStackWrapper {
        let mut wrapper = ItemStackWrapper::from(stack);
        if let Some(id) = self.custom_id(stack.item) {
            wrapper.id = id;
            wrapper.aux_value = VarUInt(0);
            wrapper.block_runtime_id = VarInt(0);
        }
        wrapper
    }
}

/// The stack that a client means, without its components.
#[must_use]
pub fn stack_from_client(descriptor: &NetworkItemDescriptor) -> Option<ItemStack> {
    let id = i16::try_from(descriptor.id.0).ok()?;
    let mut stack = match id.checked_sub(FIRST_ID) {
        Some(index) if index >= 0 => {
            let item = Item::from_id(Item::BUILT_IN_COUNT + index.cast_unsigned())?;
            ItemStack::new(1, item)
        }
        _ => stack_from_bedrock(id, descriptor.aux_value.0)?,
    };
    stack.item_count = descriptor.stack_size as u8;
    Some(stack)
}

/// What a client has to know about the custom items with a picture.
#[must_use]
pub fn definitions(items: &[&'static Item]) -> Vec<ItemData> {
    items
        .iter()
        .filter_map(|item| {
            Some(ItemData {
                item_name: item.registry_key.into(),
                item_id: custom_id(item)?,
                is_component_based: true,
                item_version: VarInt(DATA_DRIVEN),
                component_data: Nbt::from(definition(item, custom_id(item)?))
                    .write_bedrock()
                    .into(),
            })
        })
        .collect()
}

fn value(value: NbtTag) -> NbtCompound {
    let mut compound = NbtCompound::new();
    compound.put("value", value);
    compound
}

/// The components are those that Geyser's `CustomItemRegistryPopulator` found to work.
fn definition(item: &'static Item, id: i16) -> NbtCompound {
    let stack = ItemStack::new(1, item);
    let mut properties = NbtCompound::new();
    let mut components = NbtCompound::new();

    let mut textures = NbtCompound::new();
    textures.put_string("default", icon(item));
    let mut icon = NbtCompound::new();
    icon.put_compound("textures", textures);
    properties.put_compound("minecraft:icon", icon);
    let name = item.translated_name().0.to_bedrock_legacy(Locale::EnUs);
    components.put_compound("minecraft:display_name", value(NbtTag::String(name.into())));

    let max_stack_size = stack.get_max_stack_size();
    properties.put_int("max_stack_size", max_stack_size.into());
    let max_stack_size = value(NbtTag::Byte(max_stack_size.cast_signed()));
    components.put_compound("minecraft:max_stack_size", max_stack_size);
    properties.put_bool("allow_off_hand", true);
    let is_tool = ItemLook::of(item).held == Held::Tool;
    properties.put_bool("hand_equipped", is_tool);
    properties.put_float("mining_speed", 1.0);

    let tool = stack.get_data_component::<ToolImpl>();
    let breaks_in_creative = tool.is_none_or(|tool| tool.can_destroy_blocks_in_creative);
    properties.put_bool("can_destroy_in_creative", breaks_in_creative);
    components.put_compound(
        "minecraft:can_destroy_in_creative",
        value(breaks_in_creative.into()),
    );
    if let Some(tool) = tool {
        components.put_compound("minecraft:digger", digger(tool));
    }

    if let Some(max_damage) = stack.get_max_damage() {
        let mut chance = NbtCompound::new();
        chance.put_int("min", 1);
        chance.put_int("max", 1);
        let mut durability = NbtCompound::new();
        durability.put_compound("damage_chance", chance);
        durability.put_int("max_durability", max_damage);
        components.put_compound("minecraft:durability", durability);
    }
    if let Some(enchantable) = stack.get_data_component::<EnchantableImpl>() {
        properties.put_string("enchantable_slot", "all".into());
        properties.put_int("enchantable_value", enchantable.value);
        let level = enchantable.value.clamp(0, i8::MAX.into()) as i8;
        let mut component = value(NbtTag::Byte(level));
        component.put_string("slot", "all".into());
        components.put_compound("minecraft:enchantable", component);
    }
    if let Some(consumable) = stack.get_data_component::<ConsumableImpl>() {
        put_use(&stack, consumable, &mut properties, &mut components);
    }
    if let Some(cooldown) = stack.get_data_component::<UseCooldownImpl>() {
        let mut component = NbtCompound::new();
        let group = cooldown.cooldown_group.as_deref();
        let group = group.unwrap_or(item.registry_key);
        component.put_string("category", group.to_owned());
        component.put_float("duration", cooldown.seconds);
        components.put_compound("minecraft:cooldown", component);
    }
    if stack.get_data_component::<CookingFuelImpl>().is_some() {
        // Only opens the slot for fuel, the server counts
        let mut fuel = NbtCompound::new();
        fuel.put_float("duration", 1.0);
        components.put_compound("minecraft:fuel", fuel);
    }

    components.put_compound("item_properties", properties);
    let mut root = NbtCompound::new();
    root.put_string("name", item.registry_key.to_owned());
    root.put_int("id", id.into());
    root.put_compound("components", components);
    root
}

/// How fast the client thinks it breaks blocks, which it tells the server.
fn digger(tool: &ToolImpl) -> NbtCompound {
    let mut speeds = Vec::new();
    for rule in tool.rules.iter() {
        let Some(speed) = rule.speed else { continue };
        let blocks: BTreeSet<_> = (0..BlockId::COUNT)
            .filter_map(BlockId::new)
            .map(Block::from_id)
            .filter(|block| match &rule.blocks {
                IDSet::Tag(tag) => block.is_tagged_with(tag).unwrap_or(false),
                IDSet::IDs(blocks) => blocks.contains(block),
            })
            .filter_map(|block| JavaToBedrockItemMapping::from_java_item_id(block.item_id))
            .map(|mapping| mapping.bedrock_item.registry_key)
            .collect();
        speeds.extend(blocks.into_iter().map(|name| {
            let mut block = NbtCompound::new();
            block.put_string("name", name.to_owned());
            block.put_compound("states", NbtCompound::new());
            block.put_string("tags", String::new());
            let mut entry = NbtCompound::new();
            entry.put_compound("block", block);
            entry.put_int("speed", speed as i32);
            NbtTag::Compound(entry)
        }));
    }
    let mut digger = NbtCompound::new();
    digger.put_list("destroy_speeds", speeds);
    digger.put_bool("use_efficiency", true);
    digger
}

fn put_use(
    stack: &ItemStack,
    consumable: &ConsumableImpl,
    properties: &mut NbtCompound,
    components: &mut NbtCompound,
) {
    let animation = match consumable.animation {
        ConsumeAnimation::None | ConsumeAnimation::Horn => 0,
        ConsumeAnimation::Eat => 1,
        ConsumeAnimation::Drink => 2,
        ConsumeAnimation::Block => 3,
        ConsumeAnimation::Bow => 4,
        ConsumeAnimation::Spear => 6,
        ConsumeAnimation::Crossbow => 9,
        ConsumeAnimation::Spyglass => 10,
        ConsumeAnimation::Brush => 12,
    };
    properties.put_int("use_animation", animation);
    let ticks = consumable.consume_seconds * TICKS_PER_SECOND;
    properties.put_int("use_duration", ticks as i32);
    let animation = value(consumable.animation.to_str().into());
    components.put_compound("minecraft:use_animation", animation);

    let effects = stack.get_data_component::<UseEffectsImpl>();
    let effects = effects.unwrap_or(&UseEffectsImpl::DEFAULT);
    let mut modifiers = NbtCompound::new();
    modifiers.put_float("movement_modifier", effects.speed_multiplier);
    modifiers.put_float("use_duration", consumable.consume_seconds);
    components.put_compound("minecraft:use_modifiers", modifiers);

    let food = stack.get_data_component::<FoodImpl>();
    let mut component = NbtCompound::new();
    let can_always_eat = food.is_none_or(|food| food.can_always_eat);
    component.put_bool("can_always_eat", can_always_eat);
    component.put_int("nutrition", food.map_or(0, |food| food.nutrition));
    component.put_float("saturation_modifier", 0.0);
    component.put_compound("using_converts_to", NbtCompound::new());
    components.put_compound("minecraft:food", component);
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use puffkin_data::{
        custom_item::{self, ComponentPatch},
        data_component_impl::ItemNameImpl,
    };
    use puffkin_nbt::deserializer::NbtReadHelperBedrock;
    use puffkin_util::text::TextComponent;

    use super::*;

    fn add(name: &str, base: &'static Item, has_picture: bool) -> &'static Item {
        let item_name = ItemNameImpl::Text(TextComponent::text("Ruby"));
        let patch: ComponentPatch = vec![(DataComponent::ItemName, Some(Box::new(item_name)))];
        let picture = has_picture.then(|| Box::from(&b"png"[..]));
        custom_item::add(name, base, patch, picture).unwrap()
    }

    #[test]
    fn a_client_sees_the_items_it_joined_with() {
        let plain = add("bedrock_test:plain", &Item::EMERALD, false);
        let ruby = add("bedrock_test:ruby", &Item::EMERALD, true);
        let known = KnownItems::new(&[plain, ruby]);
        let later = add("bedrock_test:later", &Item::EMERALD, true);

        let base = KnownItems::default().stack(&ItemStack::new(3, &Item::EMERALD));
        for item in [plain, later] {
            assert_eq!(known.stack(&ItemStack::new(3, item)).id, base.id);
        }
        let stack = ItemStack::new(3, ruby);
        assert_eq!(KnownItems::default().stack(&stack).id, base.id);
        let shown = known.stack(&stack);
        assert_ne!(shown.id, base.id);
        assert_eq!(shown.stack_size, 3);
        assert_eq!(known.wrapped_stack(&stack).id, shown.id);
        assert_eq!(known.name(ruby).unwrap().name, "bedrock_test:ruby");
        assert_eq!(known.name(later).unwrap().name, "minecraft:emerald");

        // And the client sends the item back
        let sent = NetworkItemDescriptor {
            id: VarInt(shown.id.into()),
            stack_size: 2,
            ..Default::default()
        };
        let read = stack_from_client(&sent).unwrap();
        assert_eq!((read.item, read.item_count), (ruby, 2));
    }

    #[test]
    fn the_definition_has_the_picture_and_the_components() {
        let define = |name: &str, base| {
            let item = add(name, base, true);
            let [definition] = <[_; 1]>::try_from(definitions(&[item])).ok().unwrap();
            assert_eq!(definition.item_name, name);
            let data = definition.component_data.as_slice();
            let nbt = Nbt::read(&mut NbtReadHelperBedrock::new(Cursor::new(data))).unwrap();
            assert_eq!(nbt.root_tag.get_int("id"), Some(definition.item_id.into()));
            nbt.root_tag.get_compound("components").unwrap().clone()
        };
        let apple = define("bedrock_test:food/apple", &Item::APPLE);
        let get = |compound: &NbtCompound, key: &str| compound.get_compound(key).unwrap().clone();
        let properties = get(&apple, "item_properties");
        let textures = get(&get(&properties, "minecraft:icon"), "textures");
        assert_eq!(
            textures.get_string("default"),
            Some("bedrock_test.food_apple")
        );
        let name = get(&apple, "minecraft:display_name");
        assert_eq!(name.get_string("value"), Some("Ruby"));
        assert_eq!(get(&apple, "minecraft:food").get_int("nutrition"), Some(4));
        assert_eq!(properties.get_int("use_duration"), Some(32));
        assert_eq!(properties.get_bool("hand_equipped"), Some(false));

        let pickaxe = define("bedrock_test:pickaxe", &Item::IRON_PICKAXE);
        let properties = get(&pickaxe, "item_properties");
        assert_eq!(properties.get_bool("hand_equipped"), Some(true));
        assert_eq!(properties.get_int("max_stack_size"), Some(1));
        let durability = get(&pickaxe, "minecraft:durability");
        assert_eq!(durability.get_int("max_durability"), Some(250));
        let digger = get(&pickaxe, "minecraft:digger");
        let speeds = digger.get_list("destroy_speeds").unwrap();
        let stone = speeds.iter().find_map(|speed| {
            let speed = speed.extract_compound()?;
            let block = speed.get_compound("block")?.get_string("name")?;
            (block == "minecraft:stone").then(|| speed.get_int("speed"))?
        });
        assert_eq!(stone, Some(6));
    }

    #[test]
    fn items_that_the_client_has_to_know_keep_their_look() {
        for item in [&Item::EMERALD, &Item::APPLE, &Item::IRON_SWORD] {
            assert!(can_have_picture(item), "{item:?}");
        }
        for item in [
            &Item::STONE,
            &Item::TORCH,
            &Item::BOW,
            &Item::SHIELD,
            &Item::IRON_CHESTPLATE,
            &Item::BUNDLE,
            &Item::IRON_SPEAR,
        ] {
            assert!(!can_have_picture(item), "{item:?}");
        }
    }
}
