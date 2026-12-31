use std::borrow::Cow;
use std::io::{Error, ErrorKind, Read, Write};
use std::num::NonZero;

use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::{
    CustomNameImpl, DyedColorImpl, EnchantmentGlintOverrideImpl, EnchantmentsImpl, ItemNameImpl,
    LoreImpl, PotionContentsImpl, StoredEnchantmentsImpl, TrimImpl, get,
};
use puffkin_data::item::{BedrockItem, Item, JavaToBedrockItemMapping};
use puffkin_data::item_stack::ItemStack;
use puffkin_data::item_text::{self, ItemTextStyle};
use puffkin_data::potion::Potion;
use puffkin_nbt::{Nbt, compound::NbtCompound, deserializer::NbtReadHelperBedrockLe, tag::NbtTag};
use puffkin_util::text::TextComponent;
use puffkin_util::translation::Locale;

use crate::{
    codec::{var_int::VarInt, var_uint::VarUInt},
    serial::{PacketRead, PacketWrite},
};

/// Describes a network item stack transmitted over the wire in Bedrock packets.
///
/// Contains the item runtime ID, count, aux/metadata value, block runtime state,
/// and variable user data including NBT, can-place, and can-destroy block filters.
#[derive(Default, Clone, Debug)]
pub struct NetworkItemDescriptor {
    /// Runtime item identifier.
    pub id: VarInt,
    /// Stack item count.
    pub stack_size: u16,
    /// Auxiliary metadata or damage value.
    pub aux_value: VarUInt,
    /// Block runtime ID associated with the item (for block items).
    pub block_runtime_id: VarInt,

    // remainder is expansion of `User Data Buffer` (ItemInstanceUserData)
    /// NBT component data (display name, enchantments, etc.).
    pub nbt_data: Nbt,
    /// Block identifiers this item can be placed against in Adventure mode.
    pub place_on_blocks: Vec<String>,
    /// Block identifiers this tool can destroy in Adventure mode.
    pub destroy_blocks: Vec<String>,

    /// Shield blocking tick counter used for shield cooldown sync.
    pub shield_blocking_tick: i64,
}

impl PacketWrite for NetworkItemDescriptor {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        (self.id.0 as i16).write(writer)?;
        self.write_stack_data(writer, None)
    }
}

impl PacketRead for NetworkItemDescriptor {
    fn read<R: Read>(buf: &mut R) -> Result<Self, Error> {
        let id = VarInt(i32::from(i16::read(buf)?));
        let stack_size = u16::read(buf)?;
        let aux_value = VarUInt::read(buf)?;

        let has_net_id = bool::read(buf)?;
        if has_net_id {
            let _net_id = VarInt::read(buf)?;
        }

        let block_runtime_id = VarInt(VarUInt::read(buf)?.0 as i32);

        let user_data_len = VarUInt::read(buf)?.0 as usize;
        if user_data_len > 1_048_576 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "user_data_len exceeds 1MB limit",
            ));
        }
        let mut user_data = vec![0u8; user_data_len];
        buf.read_exact(&mut user_data)?;

        let (nbt_data, place_on_blocks, destroy_blocks, shield_blocking_tick) =
            read_user_data(user_data, id.0 == i32::from(BedrockItem::SHIELD.id))?;

        Ok(Self {
            id,
            stack_size,
            aux_value,
            block_runtime_id,
            nbt_data,
            place_on_blocks,
            destroy_blocks,
            shield_blocking_tick,
        })
    }
}

impl NetworkItemDescriptor {
    fn write_stack_data<W: Write>(
        &self,
        writer: &mut W,
        net_id: Option<VarInt>,
    ) -> Result<(), Error> {
        self.stack_size.write(writer)?;
        self.aux_value.write(writer)?;
        net_id.is_some().write(writer)?;
        if let Some(net_id) = net_id {
            net_id.write(writer)?;
        }
        VarUInt(self.block_runtime_id.0 as u32).write(writer)?;
        self.write_user_data(writer)?;
        Ok(())
    }

    /// Writes the 1.26.40 `NetworkItemInstanceDescriptor` used by creative and
    /// crafting packets. Regular item fields use the stack descriptor instead.
    pub fn write_item_instance<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.id.write(writer)?;
        self.stack_size.write(writer)?;
        self.aux_value.write(writer)?;
        self.block_runtime_id.write(writer)?;
        self.write_user_data(writer)
    }

    fn write_user_data<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        if self.id.0 == 0 {
            return VarUInt(0).write(writer);
        }

        let buf = self.user_data()?;
        VarUInt(buf.len() as u32).write(writer)?;
        writer.write_all(&buf)
    }

    fn user_data(&self) -> Result<Vec<u8>, Error> {
        let mut buf = Vec::new();
        if self.nbt_data.is_empty() {
            (0i16).write(&mut buf)?;
        } else {
            (-1i16).write(&mut buf)?;
            (1i8).write(&mut buf)?;
            let nbt = self.nbt_data.clone().try_write_bedrock_le();
            buf.write_all(&nbt.map_err(Error::other)?)?;
        }
        write_user_data_strings(&mut buf, &self.place_on_blocks)?;
        write_user_data_strings(&mut buf, &self.destroy_blocks)?;
        if self.id.0 == i32::from(BedrockItem::SHIELD.id) {
            self.shield_blocking_tick.write(&mut buf)?;
        }
        Ok(buf)
    }
}

/// Potion names by their Bedrock aux value. Tipped arrows use the next higher value.
const BEDROCK_POTIONS: [&str; 49] = [
    "water",
    "mundane",
    "long_mundane",
    "thick",
    "awkward",
    "night_vision",
    "long_night_vision",
    "invisibility",
    "long_invisibility",
    "leaping",
    "long_leaping",
    "strong_leaping",
    "fire_resistance",
    "long_fire_resistance",
    "swiftness",
    "long_swiftness",
    "strong_swiftness",
    "slowness",
    "long_slowness",
    "water_breathing",
    "long_water_breathing",
    "healing",
    "strong_healing",
    "harming",
    "strong_harming",
    "poison",
    "long_poison",
    "strong_poison",
    "regeneration",
    "long_regeneration",
    "strong_regeneration",
    "strength",
    "long_strength",
    "strong_strength",
    "weakness",
    "long_weakness",
    "wither",
    "turtle_master",
    "long_turtle_master",
    "strong_turtle_master",
    "slow_falling",
    "long_slow_falling",
    "strong_slowness",
    "wind_charged",
    "weaving",
    "oozing",
    "infested",
    "freezing",
    "long_freezing",
];

/// Enchantment names by their Bedrock id.
const BEDROCK_ENCHANTMENTS: [&str; 42] = [
    "protection",
    "fire_protection",
    "feather_falling",
    "blast_protection",
    "projectile_protection",
    "thorns",
    "respiration",
    "depth_strider",
    "aqua_affinity",
    "sharpness",
    "smite",
    "bane_of_arthropods",
    "knockback",
    "fire_aspect",
    "looting",
    "efficiency",
    "silk_touch",
    "unbreaking",
    "fortune",
    "power",
    "punch",
    "flame",
    "infinity",
    "luck_of_the_sea",
    "lure",
    "frost_walker",
    "mending",
    "binding_curse",
    "vanishing_curse",
    "impaling",
    "riptide",
    "loyalty",
    "channeling",
    "multishot",
    "piercing",
    "quick_charge",
    "soul_speed",
    "swift_sneak",
    "wind_burst",
    "density",
    "breach",
    "lunge",
];

/// Whether the item stores its potion in the Bedrock aux value.
const fn is_potion_item(item: &Item) -> bool {
    item.id == Item::POTION.id
        || item.id == Item::SPLASH_POTION.id
        || item.id == Item::LINGERING_POTION.id
}

fn bedrock_aux_value(stack: &ItemStack, mapping: &JavaToBedrockItemMapping) -> VarUInt {
    let is_tipped_arrow = stack.item.id == Item::TIPPED_ARROW.id;
    let potion = (is_tipped_arrow || is_potion_item(stack.item))
        .then(|| stack.get_data_component::<PotionContentsImpl>()?.potion_id)
        .flatten()
        .and_then(|id| Potion::from_id(u8::try_from(id).ok()?));
    let aux_value =
        potion.and_then(|potion| BEDROCK_POTIONS.iter().position(|name| *name == potion.name));
    VarUInt(aux_value.map_or(mapping.bedrock_data, |aux_value| {
        aux_value as u32 + u32::from(is_tipped_arrow)
    }))
}

/// Creates one Java item for a Bedrock item, with the potion its aux value stands for.
#[must_use]
pub fn stack_from_bedrock(item_id: i16, aux_value: u32) -> Option<ItemStack> {
    let item = JavaToBedrockItemMapping::from_bedrock(item_id, aux_value)?.java_item;
    let (item, potion_aux) = if is_potion_item(item) {
        (item, aux_value)
    } else if item.id == Item::ARROW.id && aux_value > 0 {
        (&Item::TIPPED_ARROW, aux_value - 1)
    } else {
        return Some(ItemStack::new(1, item));
    };
    let mut stack = ItemStack::new(1, item);
    if let Some(potion) = BEDROCK_POTIONS
        .get(potion_aux as usize)
        .and_then(|name| Potion::from_name(name))
    {
        stack.set_data_component(PotionContentsImpl {
            potion_id: Some(i32::from(potion.id)),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
    }
    Some(stack)
}

/// Returns the Bedrock id of an enchantment, if Bedrock has it.
#[must_use]
pub fn bedrock_enchantment_id(name: &str) -> Option<i16> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    BEDROCK_ENCHANTMENTS
        .iter()
        .position(|enchantment| *enchantment == name)
        .map(|id| id as i16)
}

const OPAQUE: i32 = 0xFF << 24;
/// The client writes names of stacks in italics, which Java only does for custom names, and
/// descriptions in italics and purple.
const STYLE_RESET: &str = "§r";

/// The name of an item that isn't the one of its base, which the client uses otherwise.
fn own_item_name(stack: &ItemStack) -> Option<&ItemNameImpl> {
    let name = stack.get_data_component::<ItemNameImpl>()?;
    let mut base = stack.item.base().components.iter();
    let (_, base_name) = base.find(|(id, _)| *id == DataComponent::ItemName)?;
    (name != get::<ItemNameImpl>(*base_name)).then_some(name)
}

/// Converts the item's name, lore, enchantments, dye and trim to Bedrock item NBT. Bedrock clients
/// can't translate the texts themselves.
fn bedrock_item_nbt(stack: &ItemStack, locale: Locale, style: Option<&ItemTextStyle>) -> Nbt {
    // Strings of this NBT cannot be longer. All texts share it, as an item can have 256 lines.
    let mut room = usize::from(u16::MAX) - STYLE_RESET.len();
    let mut legacy_text = |text: &TextComponent| {
        if room == 0 {
            return String::new();
        }
        let mut text = text.0.to_bedrock_legacy(locale);
        if text.len() > room {
            text.truncate(text.floor_char_boundary(room));
            room = 0;
        }
        room -= text.len().min(room);
        text
    };
    let mut root = NbtCompound::new();

    let mut display = NbtCompound::new();
    let custom_name = stack.get_data_component::<CustomNameImpl>();
    let name = custom_name.map_or_else(
        || own_item_name(stack).map(|name| Cow::Owned(name.text())),
        |custom| Some(Cow::Borrowed(&custom.name)),
    );
    if let Some(name) = name {
        let styled = style.and_then(|style| style.name(stack, &name));
        let prefix = if custom_name.is_some() && styled.is_none() {
            ""
        } else {
            STYLE_RESET
        };
        let name = legacy_text(styled.as_ref().unwrap_or(&name));
        display.put_string("Name", format!("{prefix}{name}"));
    }
    let enchantments = stack
        .get_data_component::<EnchantmentsImpl>()
        .map(|component| &component.enchantment);
    let stored_enchantments = stack
        .get_data_component::<StoredEnchantmentsImpl>()
        .map(|component| &component.enchantment);
    let enchantments = enchantments
        .into_iter()
        .chain(stored_enchantments)
        .flat_map(|enchantments| enchantments.iter());

    // Bedrock has no enchantments of data packs and plugins, so their names go above the lore.
    let added = enchantments
        .clone()
        .filter(|(enchantment, _)| !enchantment.is_built_in())
        .map(|(enchantment, level)| Cow::Owned(enchantment.get_fullname(*level)));
    let lore = stack.get_data_component::<LoreImpl>();
    let lore = lore.iter().flat_map(|lore| &lore.lines).map(Cow::Borrowed);
    let lines: Vec<_> = added
        .chain(lore)
        .map(|line| match style {
            Some(style) => {
                let line = legacy_text(&style.lore_line(line.into_owned()));
                NbtTag::String(format!("{STYLE_RESET}{line}").into())
            }
            None => NbtTag::String(legacy_text(&line).into()),
        })
        .collect();
    if !lines.is_empty() {
        display.put_list("Lore", lines);
    }
    if !display.is_empty() {
        root.put_compound("display", display);
    }

    let enchantments: Vec<_> = enchantments
        .filter_map(|(enchantment, level)| {
            let mut entry = NbtCompound::new();
            entry.put_short("id", bedrock_enchantment_id(enchantment.name)?);
            entry.put_short("lvl", i16::try_from(*level).unwrap_or(i16::MAX));
            Some(NbtTag::Compound(entry))
        })
        .collect();
    let glints = stack
        .get_data_component::<EnchantmentGlintOverrideImpl>()
        .is_some_and(|component| component.glint);
    // An empty list glints without an enchantment in the description
    if glints || !enchantments.is_empty() {
        root.put_list("ench", enchantments);
    }
    if let Some(color) = stack.get_data_component::<DyedColorImpl>() {
        root.put_int("customColor", color.rgb | OPAQUE);
    }
    if let Some(trim) = stack.get_data_component::<TrimImpl>()
        && let (Some(material), Some(pattern)) = (
            trim.material.extract_string(),
            trim.pattern.extract_string(),
        )
    {
        let path = |id: &str| id.rsplit(':').next().unwrap_or(id).to_owned();
        let mut entry = NbtCompound::new();
        entry.put_string("Material", path(material));
        entry.put_string("Pattern", path(pattern));
        root.put_compound("Trim", entry);
    }

    Nbt::from(root)
}

impl NetworkItemDescriptor {
    /// The stack for a client with this language.
    #[must_use]
    pub fn from_stack(stack: &ItemStack, locale: Locale) -> Self {
        if stack.is_empty() {
            Self::default()
        } else {
            JavaToBedrockItemMapping::from_java_item_id(stack.get_item().base().id).map_or(
                Self::default(),
                |mapping| Self {
                    id: VarInt::from(mapping.bedrock_item.id),
                    stack_size: stack.item_count as u16,
                    aux_value: bedrock_aux_value(stack, mapping),
                    block_runtime_id: VarInt::from(mapping.bedrock_block_state),
                    nbt_data: bedrock_item_nbt(stack, locale, item_text::style()),
                    place_on_blocks: Vec::default(),
                    destroy_blocks: Vec::default(),
                    shield_blocking_tick: 0,
                },
            )
        }
    }
}

/// Wrapped network item stack including its network ID for slot tracking.
#[derive(Default, Clone, Debug)]
pub struct ItemStackWrapper {
    /// Item runtime ID.
    pub id: i16,
    /// Stack count.
    pub stack_size: u16,
    /// Auxiliary metadata or damage value.
    pub aux_value: VarUInt,
    /// Runtime block state identifier.
    pub block_runtime_id: VarInt,
    /// Item NBT data.
    pub nbt_data: Nbt,
    /// Allowed block placement filter.
    pub place_on_blocks: Vec<String>,
    /// Allowed block destruction filter.
    pub destroy_blocks: Vec<String>,
    /// Shield blocking tick counter.
    pub shield_blocking_tick: i64,
    /// Server-assigned unique network stack ID, if present.
    pub net_id: Option<NonZero<i32>>,
}

impl PacketWrite for ItemStackWrapper {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.id.write(writer)?;
        self.stack_size.write(writer)?;
        self.aux_value.write(writer)?;
        self.net_id.is_some().write(writer)?;
        if let Some(id) = self.net_id {
            VarInt(id.get()).write(writer)?;
        }
        VarUInt(self.block_runtime_id.0 as u32).write(writer)?;

        let descriptor = NetworkItemDescriptor {
            id: VarInt(i32::from(self.id)),
            stack_size: self.stack_size,
            aux_value: self.aux_value,
            block_runtime_id: self.block_runtime_id,
            nbt_data: self.nbt_data.clone(),
            place_on_blocks: self.place_on_blocks.clone(),
            destroy_blocks: self.destroy_blocks.clone(),
            shield_blocking_tick: self.shield_blocking_tick,
        };
        descriptor.write_user_data(writer)
    }
}

impl PacketRead for ItemStackWrapper {
    fn read<R: Read>(buf: &mut R) -> Result<Self, Error> {
        let id = i16::read(buf)?;
        let stack_size = u16::read(buf)?;
        let aux_value = VarUInt::read(buf)?;

        let has_net_id = bool::read(buf)?;
        let net_id = if has_net_id {
            let stack_id = VarInt::read(buf)?;
            NonZero::new(stack_id.0)
        } else {
            None
        };

        let block_runtime_id = VarInt(VarUInt::read(buf)?.0 as i32);

        let user_data_len = VarUInt::read(buf)?.0 as usize;
        if user_data_len > 1_048_576 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "user_data_len exceeds 1MB limit",
            ));
        }
        let mut user_data = vec![0u8; user_data_len];
        buf.read_exact(&mut user_data)?;

        let (nbt_data, place_on_blocks, destroy_blocks, shield_blocking_tick) =
            read_user_data(user_data, id == BedrockItem::SHIELD.id)?;

        Ok(Self {
            id,
            stack_size,
            aux_value,
            block_runtime_id,
            nbt_data,
            place_on_blocks,
            destroy_blocks,
            shield_blocking_tick,
            net_id,
        })
    }
}

impl ItemStackWrapper {
    /// The stack for a client with this language.
    #[must_use]
    pub fn from_stack(stack: &ItemStack, locale: Locale) -> Self {
        if stack.is_empty() {
            Self::default()
        } else {
            JavaToBedrockItemMapping::from_java_item_id(stack.get_item().base().id).map_or(
                Self::default(),
                |mapping| Self {
                    id: mapping.bedrock_item.id,
                    stack_size: stack.item_count as u16,
                    aux_value: bedrock_aux_value(stack, mapping),
                    block_runtime_id: VarInt::from(mapping.bedrock_block_state),
                    nbt_data: bedrock_item_nbt(stack, locale, item_text::style()),
                    place_on_blocks: Vec::default(),
                    destroy_blocks: Vec::default(),
                    shield_blocking_tick: 0,
                    net_id: Some(stack.uid),
                },
            )
        }
    }
}

/// Compact network item stack descriptor with unparsed raw extra data bytes.
#[derive(Default, Clone, Debug)]
pub struct NetworkItemStackDescriptor {
    /// Item runtime ID.
    pub id: i16,
    /// Stack count.
    pub stack_size: u16,
    /// Auxiliary metadata or damage value.
    pub aux_value: VarUInt,
    /// Runtime block state identifier.
    pub block_runtime_id: VarUInt,
    /// Serialized user data buffer (NBT, filters).
    pub extra_data: Vec<u8>,
    /// Unique network stack ID.
    pub net_id: Option<NonZero<i32>>,
}

impl PacketWrite for NetworkItemStackDescriptor {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        self.id.write(writer)?;

        self.stack_size.write(writer)?;
        self.aux_value.write(writer)?;

        self.net_id.is_some().write(writer)?;
        if let Some(id) = self.net_id {
            VarInt(id.get()).write(writer)?;
        }

        self.block_runtime_id.write(writer)?;

        VarUInt(self.extra_data.len() as u32).write(writer)?;
        writer.write_all(&self.extra_data)?;

        Ok(())
    }
}

impl PacketRead for NetworkItemStackDescriptor {
    fn read<R: Read>(buf: &mut R) -> Result<Self, Error> {
        let id = i16::read(buf)?;

        let stack_size = u16::read(buf)?;
        let aux_value = VarUInt::read(buf)?;

        let has_net_id = bool::read(buf)?;
        let net_id = if has_net_id {
            let stack_id = VarInt::read(buf)?;
            NonZero::new(stack_id.0)
        } else {
            None
        };

        let block_runtime_id = VarUInt::read(buf)?;

        let extra_data_len = VarUInt::read(buf)?.0 as usize;
        if extra_data_len > 1_048_576 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "extra_data_len exceeds 1MB limit",
            ));
        }
        let mut extra_data = vec![0u8; extra_data_len];
        buf.read_exact(&mut extra_data)?;

        Ok(Self {
            id,
            stack_size,
            aux_value,
            block_runtime_id,
            extra_data,
            net_id,
        })
    }
}

impl NetworkItemStackDescriptor {
    /// Replaces each text of the name and lore for which `change` returns another one, and
    /// returns whether there was any.
    pub fn change_texts(&mut self, change: &mut dyn FnMut(&str) -> Option<String>) -> bool {
        let is_shield = self.id == BedrockItem::SHIELD.id;
        let Ok((mut nbt_data, place_on_blocks, destroy_blocks, shield_blocking_tick)) =
            read_user_data(self.extra_data.clone(), is_shield)
        else {
            return false;
        };
        let Some(NbtTag::Compound(display)) = nbt_data.root_tag.child_tags.get_mut("display")
        else {
            return false;
        };
        let mut is_changed = false;
        for tag in display.child_tags.values_mut() {
            is_changed |= change_text(tag, change);
        }
        let descriptor = NetworkItemDescriptor {
            id: VarInt(self.id.into()),
            nbt_data,
            place_on_blocks,
            destroy_blocks,
            shield_blocking_tick,
            ..NetworkItemDescriptor::default()
        };
        if is_changed && let Ok(extra_data) = descriptor.user_data() {
            self.extra_data = extra_data;
            return true;
        }
        false
    }
}

/// Replaces a text or each one of a list if `change` returns another one for it.
pub fn change_text(tag: &mut NbtTag, change: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    match tag {
        NbtTag::String(text) => {
            let Some(changed) = change(text) else {
                return false;
            };
            *text = changed.into();
            true
        }
        NbtTag::List(tags) => {
            let mut is_changed = false;
            for tag in tags {
                is_changed |= change_text(tag, change);
            }
            is_changed
        }
        _ => false,
    }
}

impl From<NetworkItemDescriptor> for NetworkItemStackDescriptor {
    fn from(descriptor: NetworkItemDescriptor) -> Self {
        if descriptor.id.0 == 0 {
            return Self::default();
        }
        Self {
            id: descriptor.id.0 as i16,
            stack_size: descriptor.stack_size,
            aux_value: descriptor.aux_value,
            block_runtime_id: VarUInt(descriptor.block_runtime_id.0 as u32),
            extra_data: descriptor.user_data().unwrap_or_default(),
            net_id: None,
        }
    }
}

impl NetworkItemStackDescriptor {
    /// The stack for a client with this language.
    #[must_use]
    pub fn from_stack(stack: &ItemStack, locale: Locale) -> Self {
        let mut descriptor = Self::from(NetworkItemDescriptor::from_stack(stack, locale));
        descriptor.net_id = (descriptor.id != 0).then_some(stack.uid);
        descriptor
    }
}

/// Container identifier paired with an optional dynamic session ID for complex inventories.
#[derive(PacketWrite, PacketRead, Clone, Debug, PartialEq, Eq)]
pub struct FullContainerName {
    /// Specific container slot category.
    pub container_name: ContainerName,
    /// Dynamic ID assigned to temporary containers (e.g. trading or crafting).
    pub dynamic_id: Option<u32>,
}

/// Identifies the container or inventory screen segment referenced by an item stack request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ContainerName {
    AnvilInput,
    AnvilMaterial,
    AnvilResultPreview,
    SmithingTableInput,
    SmithingTableMaterial,
    SmithingTableResultPreview,
    Armor,
    LevelEntity,
    BeaconPayment,
    BrewingStandInput,
    BrewingStandResult,
    BrewingStandFuel,
    CombinedHotBarAndInventory,
    CraftingInput,
    CraftingOutputPreview,
    RecipeConstruction,
    RecipeNature,
    RecipeItems,
    RecipeSearch,
    RecipeSearchBar,
    RecipeEquipment,
    RecipeBook,
    EnchantingInput,
    EnchantingMaterial,
    FurnaceFuel,
    FurnaceIngredient,
    FurnaceResult,
    HorseEquip,
    HotBar,
    Inventory,
    ShulkerBox,
    TradeIngredient1,
    TradeIngredient2,
    TradeResultPreview,
    Offhand,
    CompoundCreatorInput,
    CompoundCreatorOutputPreview,
    ElementConstructorOutputPreview,
    MaterialReducerInput,
    MaterialReducerOutput,
    LabTableInput,
    LoomInput,
    LoomDye,
    LoomMaterial,
    LoomResultPreview,
    BlastFurnaceIngredient,
    SmokerIngredient,
    Trade2Ingredient1,
    Trade2Ingredient2,
    Trade2ResultPreview,
    GrindstoneInput,
    GrindstoneAdditional,
    GrindstoneResultPreview,
    StonecutterInput,
    StonecutterResultPreview,
    CartographyInput,
    CartographyAdditional,
    CartographyResultPreview,
    Barrel,
    Cursor,
    CreatedOutput,
    SmithingTableTemplate,
    CrafterLevelEntity,
    Dynamic,
    RecipeFood,
    RecipeBlocks,
    RecipeFurnaceItems,
    DiscPressBlock,
    DiscPressDye,
    DiscPressDisc,
    DiscPressResultPreview,
    VirtualContainer,
}

impl TryFrom<u8> for ContainerName {
    type Error = Error;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::AnvilInput),
            1 => Ok(Self::AnvilMaterial),
            2 => Ok(Self::AnvilResultPreview),
            3 => Ok(Self::SmithingTableInput),
            4 => Ok(Self::SmithingTableMaterial),
            5 => Ok(Self::SmithingTableResultPreview),
            6 => Ok(Self::Armor),
            7 => Ok(Self::LevelEntity),
            8 => Ok(Self::BeaconPayment),
            9 => Ok(Self::BrewingStandInput),
            10 => Ok(Self::BrewingStandResult),
            11 => Ok(Self::BrewingStandFuel),
            12 => Ok(Self::CombinedHotBarAndInventory),
            13 => Ok(Self::CraftingInput),
            14 => Ok(Self::CraftingOutputPreview),
            15 => Ok(Self::RecipeConstruction),
            16 => Ok(Self::RecipeNature),
            17 => Ok(Self::RecipeItems),
            18 => Ok(Self::RecipeSearch),
            19 => Ok(Self::RecipeSearchBar),
            20 => Ok(Self::RecipeEquipment),
            21 => Ok(Self::RecipeBook),
            22 => Ok(Self::EnchantingInput),
            23 => Ok(Self::EnchantingMaterial),
            24 => Ok(Self::FurnaceFuel),
            25 => Ok(Self::FurnaceIngredient),
            26 => Ok(Self::FurnaceResult),
            27 => Ok(Self::HorseEquip),
            28 => Ok(Self::HotBar),
            29 => Ok(Self::Inventory),
            30 => Ok(Self::ShulkerBox),
            31 => Ok(Self::TradeIngredient1),
            32 => Ok(Self::TradeIngredient2),
            33 => Ok(Self::TradeResultPreview),
            34 => Ok(Self::Offhand),
            35 => Ok(Self::CompoundCreatorInput),
            36 => Ok(Self::CompoundCreatorOutputPreview),
            37 => Ok(Self::ElementConstructorOutputPreview),
            38 => Ok(Self::MaterialReducerInput),
            39 => Ok(Self::MaterialReducerOutput),
            40 => Ok(Self::LabTableInput),
            41 => Ok(Self::LoomInput),
            42 => Ok(Self::LoomDye),
            43 => Ok(Self::LoomMaterial),
            44 => Ok(Self::LoomResultPreview),
            45 => Ok(Self::BlastFurnaceIngredient),
            46 => Ok(Self::SmokerIngredient),
            47 => Ok(Self::Trade2Ingredient1),
            48 => Ok(Self::Trade2Ingredient2),
            49 => Ok(Self::Trade2ResultPreview),
            50 => Ok(Self::GrindstoneInput),
            51 => Ok(Self::GrindstoneAdditional),
            52 => Ok(Self::GrindstoneResultPreview),
            53 => Ok(Self::StonecutterInput),
            54 => Ok(Self::StonecutterResultPreview),
            55 => Ok(Self::CartographyInput),
            56 => Ok(Self::CartographyAdditional),
            57 => Ok(Self::CartographyResultPreview),
            58 => Ok(Self::Barrel),
            59 => Ok(Self::Cursor),
            60 => Ok(Self::CreatedOutput),
            61 => Ok(Self::SmithingTableTemplate),
            62 => Ok(Self::CrafterLevelEntity),
            63 => Ok(Self::Dynamic),
            64 => Ok(Self::RecipeFood),
            65 => Ok(Self::RecipeBlocks),
            66 => Ok(Self::RecipeFurnaceItems),
            67 => Ok(Self::DiscPressBlock),
            68 => Ok(Self::DiscPressDye),
            69 => Ok(Self::DiscPressDisc),
            70 => Ok(Self::DiscPressResultPreview),
            71 => Ok(Self::VirtualContainer),
            _ => Err(Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid ContainerName ID: {value}"),
            )),
        }
    }
}

impl PacketWrite for ContainerName {
    fn write<W: Write>(&self, writer: &mut W) -> Result<(), Error> {
        (*self as u8).write(writer)?;
        Ok(())
    }
}

impl PacketRead for ContainerName {
    fn read<R: Read>(buf: &mut R) -> Result<Self, Error> {
        let value = u8::read(buf)?;
        Self::try_from(value)
    }
}

/// Compact representation of an item stack in network transactions with raw extra data bytes.
#[derive(Debug, Clone)]
pub struct NetworkItemStack {
    /// Runtime item ID.
    pub id: VarInt,
    /// Stack count.
    pub count: u16,
    /// Auxiliary metadata or damage value.
    pub aux_value: VarUInt,
    /// Runtime block state identifier.
    pub block_runtime_id: VarInt,
    /// Raw unparsed extra user data buffer.
    pub extra_data: Vec<u8>,
}

impl PacketRead for NetworkItemStack {
    fn read<R: Read>(buf: &mut R) -> Result<Self, Error> {
        let id = VarInt::read(buf)?;
        let count = u16::read(buf)?;
        let aux_value = VarUInt::read(buf)?;
        let block_runtime_id = VarInt::read(buf)?;

        let extra_data_len = VarUInt::read(buf)?.0 as usize;
        if extra_data_len > 1_048_576 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "extra_data_len exceeds 1MB limit",
            ));
        }
        let mut extra_data = vec![0u8; extra_data_len];
        buf.read_exact(&mut extra_data)?;

        Ok(Self {
            id,
            count,
            aux_value,
            block_runtime_id,
            extra_data,
        })
    }
}

fn write_user_data_strings<W: Write>(writer: &mut W, values: &[String]) -> Result<(), Error> {
    (values.len() as i32).write(writer)?;
    for value in values {
        let bytes = value.as_bytes();
        let len = u16::try_from(bytes.len())
            .map_err(|_| Error::new(std::io::ErrorKind::InvalidInput, "item string too long"))?;
        writer.write_all(&len.to_be_bytes())?;
        writer.write_all(bytes)?;
    }
    Ok(())
}

fn read_user_data_strings<R: Read>(reader: &mut R) -> Result<Vec<String>, Error> {
    let len = i32::read(reader)?;
    if !(0..=1024).contains(&len) {
        return Err(Error::new(
            std::io::ErrorKind::InvalidData,
            "item string array length out of bounds",
        ));
    }
    let mut values = Vec::with_capacity((len as usize).min(32));
    for _ in 0..len {
        let mut length = [0; 2];
        reader.read_exact(&mut length)?;
        let str_len = usize::from(u16::from_be_bytes(length));
        if str_len > 32767 {
            return Err(Error::new(
                std::io::ErrorKind::InvalidData,
                "item string too long",
            ));
        }
        let mut bytes = vec![0; str_len];
        reader.read_exact(&mut bytes)?;
        values.push(
            String::from_utf8(bytes)
                .map_err(|error| Error::new(std::io::ErrorKind::InvalidData, error))?,
        );
    }
    Ok(values)
}

fn read_user_data(
    user_data: Vec<u8>,
    is_shield: bool,
) -> Result<(Nbt, Vec<String>, Vec<String>, i64), Error> {
    if user_data.is_empty() {
        return Ok((Nbt::default(), Vec::new(), Vec::new(), 0));
    }

    let mut cursor = std::io::Cursor::new(user_data);
    let nbt_version = i16::read(&mut cursor)?;
    let nbt_data = if nbt_version == -1 {
        let _version = i8::read(&mut cursor)?;
        let mut nbt_reader = NbtReadHelperBedrockLe::new(&mut cursor);
        Nbt::read(&mut nbt_reader)
            .map_err(|error| Error::new(std::io::ErrorKind::InvalidData, error))?
    } else {
        Nbt::default()
    };
    let place_on_blocks = read_user_data_strings(&mut cursor)?;
    let destroy_blocks = read_user_data_strings(&mut cursor)?;
    let shield_blocking_tick = if is_shield {
        i64::read(&mut cursor)?
    } else {
        0
    };
    Ok((
        nbt_data,
        place_on_blocks,
        destroy_blocks,
        shield_blocking_tick,
    ))
}

#[cfg(test)]
mod tests {
    use puffkin_data::{Enchantment, custom_item};
    use puffkin_util::text::color::{Color, NamedColor};

    use super::*;

    #[test]
    fn parses_disc_press_and_virtual_container_names() {
        assert_eq!(
            ContainerName::try_from(67).unwrap(),
            ContainerName::DiscPressBlock
        );
        assert_eq!(
            ContainerName::try_from(68).unwrap(),
            ContainerName::DiscPressDye
        );
        assert_eq!(
            ContainerName::try_from(69).unwrap(),
            ContainerName::DiscPressDisc
        );
        assert_eq!(
            ContainerName::try_from(70).unwrap(),
            ContainerName::DiscPressResultPreview
        );
        assert_eq!(
            ContainerName::try_from(71).unwrap(),
            ContainerName::VirtualContainer
        );
    }

    #[test]
    fn item_names_and_enchantments_use_fixed_width_nbt() {
        let mut stack = ItemStack::new(1, &Item::GOLDEN_APPLE);
        stack.set_data_component(LoreImpl {
            lines: vec![TextComponent::text("a")],
        });
        stack.set_data_component(EnchantmentsImpl {
            enchantment: vec![(&Enchantment::SWEEPING_EDGE, 3), (&Enchantment::MENDING, 1)].into(),
        });
        let extra_data = NetworkItemStackDescriptor::from_stack(&stack, Locale::EnUs).extra_data;

        assert_eq!(&extra_data[..6], b"\xff\xff\x01\x0a\0\0");
        for tag in [
            &b"\x09\x04\0Lore\x08\x01\0\0\0\x01\0a"[..],
            &b"\x09\x04\0ench\x0a\x01\0\0\0"[..],
            &b"\x02\x02\0id\x1a\0"[..],
        ] {
            assert!(extra_data.windows(tag.len()).any(|bytes| bytes == tag));
        }
        assert!(read_user_data(extra_data, false).is_ok());
    }

    #[test]
    fn armor_keeps_its_glint_dye_and_trim() {
        let mut stack = ItemStack::new(1, &Item::LEATHER_CHESTPLATE);
        assert!(
            NetworkItemDescriptor::from_stack(&stack, Locale::EnUs)
                .nbt_data
                .is_empty()
        );
        stack.set_data_component(EnchantmentGlintOverrideImpl { glint: true });
        stack.set_data_component(DyedColorImpl { rgb: 0x0012_3456 });
        stack.set_data_component(TrimImpl {
            material: NbtTag::String("minecraft:gold".into()),
            pattern: NbtTag::String("minecraft:coast".into()),
        });
        let nbt = NetworkItemDescriptor::from_stack(&stack, Locale::EnUs)
            .nbt_data
            .root_tag;
        assert_eq!(nbt.get_list("ench"), Some(&[][..]));
        assert_eq!(nbt.get_int("customColor"), Some(0xFF12_3456u32 as i32));
        let trim = nbt.get_compound("Trim").unwrap();
        assert_eq!(trim.get_string("Material"), Some("gold"));
        assert_eq!(trim.get_string("Pattern"), Some("coast"));
    }

    #[test]
    fn items_show_a_name_that_their_base_does_not_have() {
        let name = |stack: &ItemStack| {
            let nbt = NetworkItemDescriptor::from_stack(stack, Locale::EnUs)
                .nbt_data
                .root_tag;
            let display = nbt.get_compound("display")?;
            Some(display.get_string("Name")?.to_owned())
        };
        let ruby = || ItemNameImpl::Text(TextComponent::text("Ruby"));
        let patch: custom_item::ComponentPatch =
            vec![(DataComponent::ItemName, Some(Box::new(ruby())))];
        let item = custom_item::add("network_item:ruby", &Item::EMERALD, patch, None).unwrap();
        assert_eq!(name(&ItemStack::new(1, item)).as_deref(), Some("§rRuby"));

        let mut stack = ItemStack::new(1, &Item::EMERALD);
        assert_eq!(name(&stack), None);
        stack.set_data_component(ruby());
        assert_eq!(name(&stack).as_deref(), Some("§rRuby"));
        stack.set_custom_name("Mine".to_owned());
        assert_eq!(name(&stack).as_deref(), Some("Mine"));
    }

    #[test]
    fn texts_of_items_get_the_style_that_they_leave_open() {
        let [white, yellow, aqua, gray, red] = [
            NamedColor::White,
            NamedColor::Yellow,
            NamedColor::Aqua,
            NamedColor::Gray,
            NamedColor::Red,
        ]
        .map(Color::Named);
        let style = ItemTextStyle {
            lore_color: gray,
            lore_italic: false,
            custom_name_italic: false,
            rarity_colors: [white, yellow, aqua, red],
        };
        let texts = |stack: &ItemStack, style| {
            let nbt = bedrock_item_nbt(stack, Locale::EnUs, style).root_tag;
            let display = nbt.get_compound("display").unwrap();
            let lines = display.get_list("Lore").unwrap().iter();
            let lines = lines.map(|line| line.extract_string().unwrap().to_owned());
            let name = display.get_string("Name").unwrap().to_owned();
            std::iter::once(name).chain(lines).collect::<Vec<_>>()
        };

        let mut egg = ItemStack::new(1, &Item::DRAGON_EGG);
        egg.set_custom_name("Mine".to_owned());
        let part = TextComponent::text("part").color(red);
        egg.set_data_component(LoreImpl {
            lines: vec![
                TextComponent::text("plain"),
                TextComponent::text("own").color(red).italic(),
                TextComponent::text("a ")
                    .add_child(part)
                    .add_child(TextComponent::text(" b")),
                TextComponent::text("§credor§r not"),
            ],
        });
        assert_eq!(
            texts(&egg, None),
            [
                "Mine",
                "plain",
                "§c§oown",
                "a §cpart§r b§r",
                "§credor§r not"
            ]
        );
        assert_eq!(
            texts(&egg, Some(&style)),
            [
                "§r§cMine",
                "§r§7plain",
                "§r§c§oown",
                "§r§7a §cpart§r§7 b§r",
                "§r§7§credor§r§7 not",
            ]
        );
    }

    #[test]
    fn long_item_texts_fit_into_bedrocks_nbt() {
        let mut stack = ItemStack::new(1, &Item::GOLDEN_APPLE);
        let long = TextComponent::text("§".repeat(40_000));
        stack.set_data_component(ItemNameImpl::Text(long.clone()));
        stack.set_data_component(LoreImpl {
            lines: vec![long; 256],
        });
        let extra_data = NetworkItemStackDescriptor::from_stack(&stack, Locale::EnUs).extra_data;

        assert!(extra_data.len() < 70_000);
        assert!(read_user_data(extra_data, false).is_ok());
    }

    #[test]
    fn the_texts_of_an_item_can_be_changed() {
        let mut stack = ItemStack::new(1, &Item::SHIELD);
        let text = |text: &str| TextComponent::text(text.to_owned());
        stack.set_data_component(LoreImpl {
            lines: vec![text("old"), text("kept")],
        });
        let mut descriptor = NetworkItemStackDescriptor::from_stack(&stack, Locale::EnUs);
        let before = descriptor.extra_data.clone();
        assert!(!descriptor.change_texts(&mut |_| None));
        assert_eq!(descriptor.extra_data, before);

        let mut change = |text: &str| (text == "old").then(|| "new".to_owned());
        assert!(descriptor.change_texts(&mut change));
        stack.set_data_component(LoreImpl {
            lines: vec![text("new"), text("kept")],
        });
        let expected = NetworkItemStackDescriptor::from_stack(&stack, Locale::EnUs);
        assert_eq!(descriptor.extra_data, expected.extra_data);
    }

    #[test]
    fn potions_keep_their_bedrock_aux_value() {
        for (item, aux_value) in [
            (BedrockItem::SPLASH_POTION, 21),
            (BedrockItem::POTION, 48),
            (BedrockItem::ARROW, 22),
        ] {
            let stack = stack_from_bedrock(item.id, aux_value).unwrap();
            let descriptor = NetworkItemDescriptor::from_stack(&stack, Locale::EnUs);
            assert_eq!(descriptor.id.0, i32::from(item.id));
            assert_eq!(descriptor.aux_value.0, aux_value);
        }
    }
}
