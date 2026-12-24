//! Item components as the item NBT before 1.20.5, and as the damage of an item before 1.13.

use pumpkin_data::{
    Enchantment,
    data_component::DataComponent,
    data_component_impl::{
        BannerPatternsImpl, BaseColorImpl, BundleContentsImpl, CanBreakImpl, CanPlaceOnImpl,
        ChargedProjectilesImpl, ContainerImpl, CustomModelDataImpl, DamageImpl, DataComponentImpl,
        DyedColorImpl, EnchantmentGlintOverrideImpl, EnchantmentsImpl, FireworkExplosionImpl,
        FireworksImpl, LodestoneTrackerImpl, MapIdImpl, PotionContentsImpl, ProfileImpl,
        StatusEffectInstance, StoredEnchantmentsImpl, TooltipDisplayImpl, TrimImpl,
        UnbreakableImpl, WritableBookContentImpl, WrittenBookContentImpl,
    },
    dye_color::DyeColor,
    effect::StatusEffect,
    item::Item,
    item_stack::ItemStack,
    packet::CURRENT_MC_VERSION,
    potion::Potion,
};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::{
    VarInt,
    codec::item_stack_seralizer::ItemStackSerializer,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use pumpkin_util::{text::TextComponent, translation::Locale, version::JavaMinecraftVersion};
use std::borrow::Cow;

use super::name::{display_nbt, display_to_current};
use crate::legacy::text;
use crate::remap::item_id_remap::{remap_item_id_for_version, remap_item_id_from_version};
use crate::translate::{block_entity, effect, enchantment, registry::entry_names};

/// Item NBT key for the 26.4 component patch. Creative clients send it back, so what their version
/// cannot hold is not lost.
const COMPONENTS: &str = "puffkin:components";

/// Damage bit of splash potions before 1.9.
const SPLASH: u16 = 0x4000;
/// Damage bit of the other potions before 1.9.
const DRINKABLE: u16 = 0x2000;

/// The damage of potions before 1.9. From `ViaVersion`'s `PotionIdMappings1_9`.
const POTION_NUMBERS: [(&str, u16); 35] = [
    ("water", 0),
    ("mundane", 64),
    ("thick", 32),
    ("awkward", 16),
    ("night_vision", 8198),
    ("long_night_vision", 8262),
    ("invisibility", 8206),
    ("long_invisibility", 8270),
    ("leaping", 8203),
    ("long_leaping", 8267),
    ("strong_leaping", 8235),
    ("fire_resistance", 8195),
    ("long_fire_resistance", 8259),
    ("swiftness", 8194),
    ("long_swiftness", 8258),
    ("strong_swiftness", 8226),
    ("slowness", 8202),
    ("long_slowness", 8266),
    ("water_breathing", 8205),
    ("long_water_breathing", 8269),
    ("healing", 8261),
    ("strong_healing", 8229),
    ("harming", 8204),
    ("strong_harming", 8236),
    ("poison", 8196),
    ("long_poison", 8260),
    ("strong_poison", 8228),
    ("regeneration", 8193),
    ("long_regeneration", 8257),
    ("strong_regeneration", 8225),
    ("strength", 8201),
    ("long_strength", 8265),
    ("strong_strength", 8233),
    ("weakness", 8200),
    ("long_weakness", 8264),
];

/// Whether splash potions are potions with another damage.
#[must_use]
pub fn is_numbered_potion(item: u16, version: JavaMinecraftVersion) -> bool {
    version < JavaMinecraftVersion::V_1_9
        && (item == Item::POTION.id || item == Item::SPLASH_POTION.id)
}

/// The NBT of a stack, `None` without any.
pub fn item_nbt(stack: &ItemStack, version: JavaMinecraftVersion) -> Option<NbtCompound> {
    let mut nbt = nested_nbt(stack, version);
    if !stack.patch.is_empty()
        && let Some(patch) = untrusted_patch(stack)
    {
        let patch = patch.into_iter().map(u8::cast_signed).collect();
        nbt.put(COMPONENTS, NbtTag::ByteArray(patch));
    }
    (!nbt.is_empty()).then_some(nbt)
}

/// What the client shows of a stack.
pub fn nested_nbt(stack: &ItemStack, version: JavaMinecraftVersion) -> NbtCompound {
    let mut nbt = display_nbt(stack, version).unwrap_or_default();
    if version >= JavaMinecraftVersion::V_1_13 {
        if let Some(damage) = wear(stack, version) {
            nbt.put_int("Damage", damage);
        }
        if let Some(map) = stack.get_data_component::<MapIdImpl>() {
            nbt.put_int("map", map.id);
        }
    }
    if stack.get_data_component::<UnbreakableImpl>().is_some() {
        nbt.put_bool("Unbreakable", true);
    }
    put_enchantments(&mut nbt, stack, version);
    if let Some(potion) = stack.get_data_component::<PotionContentsImpl>() {
        put_potion(&mut nbt, potion, version);
    }
    if let Some(color) = stack.get_data_component::<DyedColorImpl>() {
        let mut display = nbt.get_compound("display").cloned().unwrap_or_default();
        display.put_int("color", color.rgb);
        nbt.put_compound("display", display);
    }
    if let Some(data) = stack.get_data_component::<CustomModelDataImpl>()
        && let Some(data) = data.floats.first()
    {
        nbt.put_int("CustomModelData", *data as i32);
    }
    let hidden = hide_flags(stack);
    if hidden != 0 {
        nbt.put_int("HideFlags", hidden);
    }
    put_adventure_blocks(&mut nbt, stack, version);
    put_book(&mut nbt, stack, version);
    put_fireworks(&mut nbt, stack);
    put_block_entity(&mut nbt, stack, version);
    if let Some(profile) = stack.get_data_component::<ProfileImpl>() {
        let mut head = NbtCompound::new();
        head.put("profile", profile.write_data());
        block_entity::skull_owner(&mut head, "SkullOwner", version);
        nbt.child_tags.extend(head.child_tags);
    }
    put_crossbow_and_bundle(&mut nbt, stack, version);
    put_lodestone(&mut nbt, stack);
    put_trim(&mut nbt, stack, version);
    nbt
}

/// The damage of an item before 1.13, `None` for the one of its variant.
#[must_use]
pub fn damage_number(stack: &ItemStack, version: JavaMinecraftVersion) -> Option<u16> {
    if let Some(map) = stack.get_data_component::<MapIdImpl>() {
        return u16::try_from(map.id).ok();
    }
    if is_numbered_potion(stack.item.id, version) {
        let potion = stack.get_data_component::<PotionContentsImpl>()?;
        let potion = Potion::from_id(u8::try_from(potion.potion_id?).ok()?)?;
        let (_, number) = *POTION_NUMBERS
            .iter()
            .find(|(name, _)| *name == potion.name)?;
        return Some(potion_number(
            number,
            stack.item.id == Item::SPLASH_POTION.id,
        ));
    }
    u16::try_from(wear(stack, version)?).ok()
}

const fn potion_number(number: u16, splash: bool) -> u16 {
    if splash {
        (number & !DRINKABLE) | SPLASH
    } else {
        number
    }
}

/// The potion item and its name for a damage before 1.9.
fn numbered_potion(damage: u16) -> (&'static Item, Option<&'static Potion>) {
    let splash = damage & SPLASH != 0;
    let potion = POTION_NUMBERS
        .iter()
        .find(|(_, number)| potion_number(*number, splash) == damage)
        .and_then(|(name, _)| Potion::from_name(name));
    let item = if splash {
        &Item::SPLASH_POTION
    } else {
        &Item::POTION
    };
    (item, potion)
}

/// The wear of a tool, in proportion when the client shows one that lasts less or longer.
fn wear(stack: &ItemStack, version: JavaMinecraftVersion) -> Option<i32> {
    let damage = stack.get_data_component::<DamageImpl>()?.damage;
    let max = stack.get_max_damage()?;
    let client_item = remap_item_id_for_version(stack.item.id, version);
    let client_item = Item::from_id(remap_item_id_from_version(client_item, version))?;
    if client_item.id == stack.item.id {
        return (damage > 0).then_some(damage);
    }
    let client_max = ItemStack::new(1, client_item).get_max_damage()?;
    let damage = i64::from(damage) * i64::from(client_max) / i64::from(max.max(1));
    let damage = i32::try_from(damage).ok()?.min(client_max - 1);
    (damage > 0).then_some(damage)
}

fn put_enchantments(nbt: &mut NbtCompound, stack: &ItemStack, version: JavaMinecraftVersion) {
    let numbered = version < JavaMinecraftVersion::V_1_13;
    let list = |enchantments: &[(&'static Enchantment, i32)]| -> Vec<NbtTag> {
        let entries = enchantments.iter().filter_map(|(enchantment, level)| {
            let id = enchantment::client_id(i16::from(enchantment.id), version)?;
            let mut entry = NbtCompound::new();
            if numbered {
                entry.put_short("id", id);
            } else {
                let name = match enchantment.registry_key {
                    "sweeping_edge" => "sweeping",
                    name => name,
                };
                entry.put_string("id", format!("minecraft:{name}"));
            }
            entry.put_short("lvl", i16::try_from(*level).unwrap_or(i16::MAX));
            Some(NbtTag::Compound(entry))
        });
        entries.collect()
    };
    let mut enchantments = stack
        .get_data_component::<EnchantmentsImpl>()
        .map_or_else(Vec::new, |enchantments| list(&enchantments.enchantment));
    let glint = stack.get_data_component::<EnchantmentGlintOverrideImpl>();
    // Clients know which items always glint
    let own_glint = stack
        .patch
        .iter()
        .any(|(id, _)| *id == DataComponent::EnchantmentGlintOverride);
    if enchantments.is_empty() && own_glint && glint.is_some_and(|glint| glint.glint) {
        // Any entry makes the item glint, and an unknown one is not listed
        let mut unknown = NbtCompound::new();
        if numbered {
            unknown.put_short("id", -1);
        }
        enchantments.push(NbtTag::Compound(unknown));
    }
    if !enchantments.is_empty() {
        nbt.put_list(if numbered { "ench" } else { "Enchantments" }, enchantments);
    }
    if let Some(stored) = stack.get_data_component::<StoredEnchantmentsImpl>()
        && !stored.enchantment.is_empty()
    {
        nbt.put_list("StoredEnchantments", list(&stored.enchantment));
    }
}

fn put_potion(nbt: &mut NbtCompound, contents: &PotionContentsImpl, version: JavaMinecraftVersion) {
    let potion = contents.potion_id.and_then(|id| u8::try_from(id).ok());
    if version >= JavaMinecraftVersion::V_1_9
        && let Some(potion) = potion.and_then(Potion::from_id)
    {
        nbt.put_string("Potion", format!("minecraft:{}", potion.name));
    }
    if let Some(color) = contents.custom_color {
        nbt.put_int("CustomPotionColor", color);
    }
    if contents.custom_effects.is_empty() {
        return;
    }
    let effects = contents
        .custom_effects
        .iter()
        .filter_map(|instance| Some(NbtTag::Compound(custom_effect(instance, version)?)))
        .collect();
    let key = if version >= JavaMinecraftVersion::V_1_20_2 {
        "custom_potion_effects"
    } else {
        "CustomPotionEffects"
    };
    nbt.put_list(key, effects);
}

fn custom_effect(
    instance: &StatusEffectInstance,
    version: JavaMinecraftVersion,
) -> Option<NbtCompound> {
    let name = &instance.effect_id;
    let effect =
        StatusEffect::from_name(name).or_else(|| StatusEffect::from_minecraft_name(name))?;
    let id = effect::effect_from_current(VarInt(i32::from(effect.id)), version)?;
    let named = version >= JavaMinecraftVersion::V_1_20_2;
    let key = |named_key: &'static str, key: &'static str| if named { named_key } else { key };
    let mut nbt = NbtCompound::new();
    if named {
        nbt.put_string("id", effect.minecraft_name.to_owned());
    } else {
        nbt.put_byte("Id", id.0 as i8);
    }
    nbt.put_byte(key("amplifier", "Amplifier"), instance.amplifier as i8);
    let duration = effect::duration_from_current(VarInt(instance.duration), version);
    nbt.put_int(key("duration", "Duration"), duration.0);
    nbt.put_bool(key("ambient", "Ambient"), instance.ambient);
    nbt.put_bool(
        key("show_particles", "ShowParticles"),
        instance.show_particles,
    );
    nbt.put_bool(key("show_icon", "ShowIcon"), instance.show_icon);
    Some(nbt)
}

/// `ItemStack.TooltipPart` before 1.20.5.
fn hide_flags(stack: &ItemStack) -> i32 {
    const ALL: i32 = 0xFF;

    let Some(tooltip) = stack.get_data_component::<TooltipDisplayImpl>() else {
        return 0;
    };
    if tooltip.hide_tooltip {
        return ALL;
    }
    tooltip
        .hidden_components
        .iter()
        .map(|component| match component {
            DataComponent::Enchantments => 1,
            DataComponent::AttributeModifiers => 2,
            DataComponent::Unbreakable => 4,
            DataComponent::CanBreak => 8,
            DataComponent::CanPlaceOn => 16,
            DataComponent::StoredEnchantments
            | DataComponent::PotionContents
            | DataComponent::WrittenBookContent
            | DataComponent::Fireworks
            | DataComponent::FireworkExplosion
            | DataComponent::BannerPatterns => 32,
            DataComponent::DyedColor => 64,
            DataComponent::Trim => 128,
            _ => 0,
        })
        .fold(0, |flags, flag| flags | flag)
}

/// The blocks an item breaks or is placed on in adventure mode. The client asks for no others.
// TODO: block names from before 1.13, and predicates about the state or data of a block
fn put_adventure_blocks(nbt: &mut NbtCompound, stack: &ItemStack, version: JavaMinecraftVersion) {
    let can_break = stack.get_data_component::<CanBreakImpl>();
    let can_place = stack.get_data_component::<CanPlaceOnImpl>();
    for (key, predicate) in [
        (
            "CanDestroy",
            can_break.map(|component| &component.predicate),
        ),
        (
            "CanPlaceOn",
            can_place.map(|component| &component.predicate),
        ),
    ] {
        let Some(predicate) = predicate else { continue };
        let mut blocks = Vec::new();
        collect_blocks(predicate, &mut blocks);
        if version < JavaMinecraftVersion::V_1_13 {
            blocks.retain(|block| !block.starts_with('#'));
        }
        let blocks = blocks.into_iter().map(|block| NbtTag::String(block.into()));
        nbt.put_list(key, blocks.collect());
    }
}

/// The names and tags in one or several block predicates.
fn collect_blocks(predicate: &NbtTag, out: &mut Vec<String>) {
    match predicate {
        NbtTag::String(name) => out.push(name.to_string()),
        NbtTag::List(predicates) => {
            for predicate in predicates {
                collect_blocks(predicate, out);
            }
        }
        NbtTag::Compound(predicate) => {
            if let Some(blocks) = predicate
                .get("blocks")
                .or_else(|| predicate.get("predicates"))
            {
                collect_blocks(blocks, out);
            }
        }
        _ => {}
    }
}

fn put_book(nbt: &mut NbtCompound, stack: &ItemStack, version: JavaMinecraftVersion) {
    // 1.8 can't write into a book with an empty list of pages
    if let Some(book) = stack.get_data_component::<WritableBookContentImpl>()
        && !book.pages.is_empty()
    {
        let pages = book
            .pages
            .iter()
            .map(|page| NbtTag::String(page.as_str().into()));
        nbt.put_list("pages", pages.collect());
    }
    if let Some(book) = stack.get_data_component::<WrittenBookContentImpl>() {
        nbt.put_string("title", book.title.clone());
        nbt.put_string("author", book.author.clone());
        nbt.put_int("generation", book.generation);
        nbt.put_bool("resolved", true);
        let pages = book.pages.iter().map(|page| {
            let page = if version >= JavaMinecraftVersion::V_1_8 {
                text::to_json(page, &version)
            } else {
                text::to_legacy_string(page, &version, Locale::EnUs)
            };
            NbtTag::String(page.into())
        });
        nbt.put_list("pages", pages.collect());
    }
}

fn put_fireworks(nbt: &mut NbtCompound, stack: &ItemStack) {
    let explosion = |explosion: &FireworkExplosionImpl| {
        let mut nbt = NbtCompound::new();
        nbt.put_byte("Type", explosion.shape.to_id() as i8);
        nbt.put("Colors", NbtTag::IntArray(explosion.colors.clone()));
        nbt.put(
            "FadeColors",
            NbtTag::IntArray(explosion.fade_colors.clone()),
        );
        nbt.put_bool("Trail", explosion.has_trail);
        nbt.put_bool("Flicker", explosion.has_twinkle);
        nbt
    };
    if let Some(star) = stack.get_data_component::<FireworkExplosionImpl>() {
        nbt.put_compound("Explosion", explosion(star));
    }
    if let Some(rocket) = stack.get_data_component::<FireworksImpl>() {
        let mut fireworks = NbtCompound::new();
        fireworks.put_byte("Flight", rocket.flight_duration as i8);
        let explosions = rocket
            .explosions
            .iter()
            .map(|star| NbtTag::Compound(explosion(star)));
        fireworks.put_list("Explosions", explosions.collect());
        nbt.put_compound("Fireworks", fireworks);
    }
}

/// `BlockEntityTag`: banner patterns, the colour of a shield and the contents of a container.
fn put_block_entity(nbt: &mut NbtCompound, stack: &ItemStack, version: JavaMinecraftVersion) {
    let mut data = NbtCompound::new();
    if let Some(patterns) = stack.get_data_component::<BannerPatternsImpl>()
        && !patterns.layers.is_empty()
    {
        data.put("patterns", patterns.write_data());
        block_entity::patterns(&mut data, version);
    }
    if let Some(base) = stack.get_data_component::<BaseColorImpl>()
        && let Some(color) = DyeColor::ALL.iter().find(|dye| dye.name() == base.color)
    {
        data.put_int("Base", block_entity::color_id(color.id(), version));
    }
    if version >= JavaMinecraftVersion::V_1_13
        && let Some(container) = stack.get_data_component::<ContainerImpl>()
        && !container.items.is_empty()
    {
        let items = container.items.iter().filter(|(_, item)| !item.is_empty());
        let items = items.map(|(slot, item)| {
            let mut item = nested_item(item, version);
            item.put_byte("Slot", slot.cast_signed());
            NbtTag::Compound(item)
        });
        data.put_list("Items", items.collect());
    }
    if !data.is_empty() {
        nbt.put_compound("BlockEntityTag", data);
    }
}

/// An item inside the NBT of another one, since 1.13.
// TODO: names of items that were renamed since, such as short grass
fn nested_item(stack: &ItemStack, version: JavaMinecraftVersion) -> NbtCompound {
    let client_item = remap_item_id_for_version(stack.item.id, version);
    let client_item = Item::from_id(remap_item_id_from_version(client_item, version));
    let mut item = NbtCompound::new();
    let name = client_item.unwrap_or(stack.item).registry_key;
    item.put_string("id", format!("minecraft:{name}"));
    item.put_byte("Count", stack.item_count as i8);
    let nbt = nested_nbt(stack, version);
    if !nbt.is_empty() {
        item.put_compound("tag", nbt);
    }
    item
}

fn put_crossbow_and_bundle(
    nbt: &mut NbtCompound,
    stack: &ItemStack,
    version: JavaMinecraftVersion,
) {
    if let Some(charged) = stack.get_data_component::<ChargedProjectilesImpl>()
        && !charged.projectiles.is_empty()
    {
        let projectiles = charged.projectiles.iter().filter_map(|projectile| {
            let mut item = NbtCompound::new();
            item.put_string("id", projectile.get_string("id")?.to_owned());
            item.put_byte("Count", 1);
            Some(NbtTag::Compound(item))
        });
        nbt.put_list("ChargedProjectiles", projectiles.collect());
        nbt.put_bool("Charged", true);
    }
    if version >= JavaMinecraftVersion::V_1_13
        && let Some(bundle) = stack.get_data_component::<BundleContentsImpl>()
        && !bundle.items.is_empty()
    {
        let items = bundle.items.iter();
        let items = items.map(|item| NbtTag::Compound(nested_item(item, version)));
        nbt.put_list("Items", items.collect());
    }
}

fn put_lodestone(nbt: &mut NbtCompound, stack: &ItemStack) {
    let Some(tracker) = stack.get_data_component::<LodestoneTrackerImpl>() else {
        return;
    };
    nbt.put_bool("LodestoneTracked", tracker.tracked);
    if let Some(target) = &tracker.target {
        let mut position = NbtCompound::new();
        position.put_int("X", target.x);
        position.put_int("Y", target.y);
        position.put_int("Z", target.z);
        nbt.put_compound("LodestonePos", position);
        nbt.put_string("LodestoneDimension", target.dimension.clone());
    }
}

/// Armor trims, which came with 1.20. The client complains about materials it does not know.
fn put_trim(nbt: &mut NbtCompound, stack: &ItemStack, version: JavaMinecraftVersion) {
    if version < JavaMinecraftVersion::V_1_20 {
        return;
    }
    let Some(trim) = stack.get_data_component::<TrimImpl>() else {
        return;
    };
    let mut out = NbtCompound::new();
    for (key, registry, entry) in [
        ("material", "trim_material", &trim.material),
        ("pattern", "trim_pattern", &trim.pattern),
    ] {
        let NbtTag::String(entry) = entry else { return };
        let name = entry.strip_prefix("minecraft:").unwrap_or(entry);
        if !entry_names(registry, version).is_some_and(|names| names.contains(&name)) {
            return;
        }
        out.put_string(key, entry.to_string());
    }
    nbt.put_compound("Trim", out);
}

/// The component patch of a 26.4 untrusted stack: counts, then each component with its length.
fn untrusted_patch(stack: &ItemStack) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    ItemStackSerializer(Cow::Borrowed(stack))
        .write_untrusted_with_version(&mut bytes, &CURRENT_MC_VERSION)
        .ok()?;
    let mut patch = bytes.as_slice();
    patch.get_var_int().ok()?; // count
    patch.get_var_int().ok()?; // item
    Some(patch.to_vec())
}

/// The item and untrusted component patch of a stack from a client before 1.20.5. `item` is the one
/// its number stands for, `damage` the one before 1.13.
// TODO: of the items a client makes up itself, only what its creative menu has is read
pub fn patch_to_current(
    item: &mut u16,
    damage: i16,
    nbt: Option<&NbtCompound>,
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let mut potion = if is_numbered_potion(*item, version) {
        let (potion_item, contents) = numbered_potion(damage.cast_unsigned());
        *item = potion_item.id;
        contents
    } else {
        None
    };
    let empty = NbtCompound::new();
    let nbt = nbt.unwrap_or(&empty);
    let display = display_to_current(nbt, version, item);
    if let Some(patch) = nbt.get_byte_array(COMPONENTS) {
        return Some(patch.iter().map(|byte| byte.cast_unsigned()).collect());
    }

    let mut stack = ItemStack::new(1, Item::from_id(*item)?);
    display.put_components(&mut stack);
    let damage = if version >= JavaMinecraftVersion::V_1_13 {
        nbt.get_numeric_int("Damage").unwrap_or(0)
    } else {
        i32::from(damage)
    };
    if damage > 0 && stack.is_damageable() {
        stack.set_data_component(DamageImpl { damage });
    }
    let enchantments = read_enchantments(nbt, &["ench", "Enchantments"], version);
    if !enchantments.is_empty() {
        let enchantment = enchantments.into();
        stack.set_data_component(EnchantmentsImpl { enchantment });
    }
    let stored = read_enchantments(nbt, &["StoredEnchantments"], version);
    if !stored.is_empty() {
        let enchantment = stored.into();
        stack.set_data_component(StoredEnchantmentsImpl { enchantment });
    }
    if let Some(name) = nbt.get_string("Potion") {
        potion = Potion::from_name(name.strip_prefix("minecraft:").unwrap_or(name));
    }
    if let Some(potion) = potion {
        stack.set_data_component(PotionContentsImpl {
            potion_id: Some(i32::from(potion.id)),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
    }
    if let Some(flight) = nbt
        .get_compound("Fireworks")
        .and_then(|fireworks| fireworks.get_numeric_int("Flight"))
    {
        stack.set_data_component(FireworksImpl {
            flight_duration: flight,
            explosions: Vec::new(),
        });
    }
    untrusted_patch(&stack)
}

fn read_enchantments(
    nbt: &NbtCompound,
    keys: &[&str],
    version: JavaMinecraftVersion,
) -> Vec<(&'static Enchantment, i32)> {
    /// `Enchantment.MAX_LEVEL`
    const MAX_LEVEL: i32 = 255;

    let list = keys.iter().find_map(|key| nbt.get_list(key));
    let entries = list.unwrap_or_default().iter().filter_map(|entry| {
        let NbtTag::Compound(entry) = entry else {
            return None;
        };
        let enchantment = if let Some(name) = entry.get_string("id") {
            match name.strip_prefix("minecraft:").unwrap_or(name) {
                "sweeping" => &Enchantment::SWEEPING_EDGE,
                name => Enchantment::from_name(name)?,
            }
        } else {
            let number = entry.get_numeric_short("id")?;
            let id = (0..=u8::MAX)
                .find(|id| enchantment::client_id(i16::from(*id), version) == Some(number))?;
            Enchantment::from_id(id)?
        };
        let level = entry.get_numeric_int("lvl")?;
        Some((enchantment, level.clamp(1, MAX_LEVEL)))
    });
    entries.collect()
}

/// The 26.4 `EDIT_BOOK` for the NBT of a book the player wrote, before 1.17.1.
pub fn edited_book(
    nbt: &NbtCompound,
    signing: bool,
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    /// `WritableBookContent.MAX_PAGES`
    const MAX_PAGES: usize = 100;
    /// `WritableBookContent.PAGE_EDIT_LENGTH`
    const PAGE_EDIT_LENGTH: usize = 1024;
    /// `WrittenBookContent.TITLE_MAX_LENGTH`
    const TITLE_MAX_LENGTH: usize = 32;

    let short = |text: &str, length| text.chars().take(length).collect::<String>();
    let pages = nbt.get_list("pages").unwrap_or_default();
    let pages: Vec<_> = pages
        .iter()
        .take(MAX_PAGES)
        .filter_map(|page| {
            let NbtTag::String(page) = page else {
                return None;
            };
            // Clients of 1.8 sign books as JSON
            let json = signing && version == JavaMinecraftVersion::V_1_8;
            let plain = json
                .then(|| serde_json::from_str::<TextComponent>(page).ok())
                .flatten()
                .map(TextComponent::get_text);
            Some(short(plain.as_deref().unwrap_or(page), PAGE_EDIT_LENGTH))
        })
        .collect();

    let mut out = Vec::new();
    out.write_var_int(&VarInt(0)).ok()?; // Slot, which core knows better
    out.write_var_int(&VarInt(i32::try_from(pages.len()).ok()?))
        .ok()?;
    for page in &pages {
        out.write_string(page).ok()?;
    }
    out.write_bool(signing).ok()?;
    if signing {
        let title = nbt.get_string("title").unwrap_or_default();
        out.write_string(&short(title, TITLE_MAX_LENGTH)).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use JavaMinecraftVersion as V;

    use super::*;

    fn entries(nbt: &NbtCompound, key: &str) -> Vec<NbtCompound> {
        let list = nbt.get_list(key).unwrap_or_default();
        list.iter()
            .map(|entry| entry.extract_compound().unwrap().clone())
            .collect()
    }

    fn enchanted_sword() -> ItemStack {
        let mut sword = ItemStack::new(1, &Item::DIAMOND_SWORD);
        sword.set_data_component(EnchantmentsImpl {
            enchantment: vec![
                (&Enchantment::SHARPNESS, 5),
                (&Enchantment::SWEEPING_EDGE, 3),
            ]
            .into(),
        });
        sword.set_data_component(DamageImpl { damage: 100 });
        sword
    }

    fn potion(item: &'static Item, potion: &Potion) -> ItemStack {
        let mut stack = ItemStack::new(1, item);
        stack.set_data_component(PotionContentsImpl {
            potion_id: Some(i32::from(potion.id)),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
        stack
    }

    #[test]
    fn enchantments_and_wear_follow_the_version() {
        let sword = enchanted_sword();
        // Sweeping Edge came with 1.11.1
        let nbt = item_nbt(&sword, V::V_1_8).unwrap();
        let ench = entries(&nbt, "ench");
        assert_eq!(ench.len(), 1);
        assert_eq!(ench[0].get_short("id"), Some(16));
        assert_eq!(ench[0].get_short("lvl"), Some(5));
        assert_eq!(nbt.get("Damage"), None);
        assert_eq!(damage_number(&sword, V::V_1_8), Some(100));

        let nbt = item_nbt(&sword, V::V_1_16_4).unwrap();
        let names: Vec<_> = entries(&nbt, "Enchantments")
            .iter()
            .map(|entry| entry.get_string("id").unwrap().to_owned())
            .collect();
        assert_eq!(names, ["minecraft:sharpness", "minecraft:sweeping"]);
        assert_eq!(nbt.get_int("Damage"), Some(100));
    }

    #[test]
    fn substituted_tools_wear_in_proportion() {
        let mut sword = ItemStack::new(1, &Item::NETHERITE_SWORD);
        sword.set_data_component(DamageImpl { damage: 2030 });
        // A diamond sword lasts 1561 hits instead of 2031
        assert_eq!(damage_number(&sword, V::V_1_12_2), Some(1560));
        assert_eq!(wear(&sword, V::V_1_16), Some(2030));
        // Shown as an iron ingot, where a damage would be another item
        let mut shield = ItemStack::new(1, &Item::SHIELD);
        shield.set_data_component(DamageImpl { damage: 20 });
        assert_eq!(damage_number(&shield, V::V_1_8), None);
    }

    #[test]
    fn potions_have_numbers_before_1_9() {
        let swiftness = potion(&Item::POTION, &Potion::LONG_SWIFTNESS);
        let splash = potion(&Item::SPLASH_POTION, &Potion::LONG_SWIFTNESS);
        assert_eq!(damage_number(&swiftness, V::V_1_8), Some(8258));
        assert_eq!(damage_number(&splash, V::V_1_8), Some(16450));
        assert_eq!(damage_number(&splash, V::V_1_9), None);
        let nbt = item_nbt(&splash, V::V_1_9).unwrap();
        assert_eq!(nbt.get_string("Potion"), Some("minecraft:long_swiftness"));

        // As the creative menu of 1.8 sends them
        for (damage, expected) in [(8258, &swiftness), (16450, &splash)] {
            let mut item = Item::POTION.id;
            let patch = patch_to_current(&mut item, damage, None, V::V_1_8);
            assert_eq!(item, expected.item.id);
            assert_eq!(patch, untrusted_patch(expected));
        }
    }

    #[test]
    fn unused_items_have_no_nbt() {
        for item in [
            &Item::WRITABLE_BOOK,
            &Item::SHULKER_BOX,
            &Item::BUNDLE,
            &Item::CROSSBOW,
            &Item::DIAMOND_SWORD,
            &Item::ENCHANTED_BOOK,
            &Item::PLAYER_HEAD,
            &Item::WHITE_BANNER,
        ] {
            let nbt = item_nbt(&ItemStack::new(1, item), V::V_1_20_3);
            assert!(nbt.is_none(), "{}: {nbt:?}", item.registry_key);
        }
    }

    #[test]
    fn creative_menu_books_keep_their_enchantment() {
        let mut book = ItemStack::new(1, &Item::ENCHANTED_BOOK);
        book.set_data_component(StoredEnchantmentsImpl {
            enchantment: vec![(&Enchantment::MENDING, 1)].into(),
        });
        for version in [V::V_1_12_2, V::V_1_13, V::V_1_20_3] {
            let mut nbt = item_nbt(&book, version).unwrap();
            nbt.child_tags.remove(COMPONENTS);
            let mut item = Item::ENCHANTED_BOOK.id;
            let patch = patch_to_current(&mut item, 0, Some(&nbt), version);
            assert_eq!(patch, untrusted_patch(&book), "{version}");
        }
    }

    #[test]
    fn components_the_client_cannot_hold_come_back() {
        let mut mace = ItemStack::new(1, &Item::MACE);
        mace.set_data_component(EnchantmentsImpl {
            enchantment: vec![(&Enchantment::DENSITY, 4)].into(),
        });
        for version in [V::V_1_7_2, V::V_1_12_2, V::V_1_20_3] {
            let nbt = item_nbt(&mace, version).unwrap();
            assert_eq!(nbt.get("ench").or_else(|| nbt.get("Enchantments")), None);
            let mut item = remap_item_id_from_version(
                remap_item_id_for_version(Item::MACE.id, version),
                version,
            );
            let patch = patch_to_current(&mut item, 0, Some(&nbt), version);
            assert_eq!(item, Item::MACE.id, "{version}");
            assert_eq!(patch, untrusted_patch(&mace), "{version}");
        }
    }

    #[test]
    fn signed_books_become_pages_and_a_title() {
        let mut nbt = NbtCompound::new();
        let page = |text: &str| vec![NbtTag::String(text.into())];
        nbt.put_string("title", "T".to_owned());
        let expected = [0, 1, 2, b'H', b'i', 1, 1, b'T'];
        nbt.put_list("pages", page("Hi"));
        for version in [V::V_1_7_6, V::V_1_12_2, V::V_1_17] {
            assert_eq!(edited_book(&nbt, true, version).unwrap(), expected);
        }
        nbt.put_list("pages", page(r#"{"text":"Hi"}"#));
        assert_eq!(edited_book(&nbt, true, V::V_1_8).unwrap(), expected);
        nbt.put_list("pages", page("Hi"));
        let edited = edited_book(&nbt, false, V::V_1_8).unwrap();
        assert_eq!(edited, [0, 1, 2, b'H', b'i', 0]);
    }
}
