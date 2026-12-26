//! Vanilla `ItemStackComponentizationFix` (data version 3818.5): the tag of an item became
//! components.

use std::mem;

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use super::{
    util::{add_names, namespaced_id, rename_and_fix, rename_field, string_tag, visit_item_stacks},
    v3568_mob_effect_ids::holds_potion,
    v3818_banner_patterns::{dye_name, dye_number},
};
use crate::{DataFixType, FixContext};

const HIDE_ENCHANTMENTS: i32 = 1;
const HIDE_MODIFIERS: i32 = 2;
const HIDE_UNBREAKABLE: i32 = 4;
const HIDE_CAN_DESTROY: i32 = 8;
const HIDE_CAN_PLACE: i32 = 16;
const HIDE_ADDITIONAL: i32 = 32;
const HIDE_DYE: i32 = 64;
const HIDE_UPGRADES: i32 = 128;

const DEFAULT_LEATHER_COLOR: i32 = 10_511_680;

const BUCKETED_MOB_TAGS: [&str; 10] = [
    "NoAI",
    "Silent",
    "NoGravity",
    "Glowing",
    "Invulnerable",
    "Health",
    "Age",
    "Variant",
    "HuntingCooldown",
    "BucketVariantTag",
];

const BOOLEAN_BLOCK_STATE_PROPERTIES: [&str; 47] = [
    "attached",
    "bottom",
    "conditional",
    "disarmed",
    "drag",
    "enabled",
    "extended",
    "eye",
    "falling",
    "hanging",
    "has_bottle_0",
    "has_bottle_1",
    "has_bottle_2",
    "has_record",
    "has_book",
    "inverted",
    "in_wall",
    "lit",
    "locked",
    "occupied",
    "open",
    "persistent",
    "powered",
    "short",
    "signal_fire",
    "snowy",
    "triggered",
    "unstable",
    "waterlogged",
    "berries",
    "bloom",
    "shrieking",
    "can_summon",
    "up",
    "down",
    "north",
    "east",
    "south",
    "west",
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
    "cracked",
    "crafting",
];

const ATTRIBUTE_OPERATIONS: [&str; 3] =
    ["add_value", "add_multiplied_base", "add_multiplied_total"];

const EXPLOSION_SHAPES: [&str; 5] = ["small_ball", "large_ball", "star", "creeper", "burst"];

const EXPLOSION_FIELDS: [(&str, &str); 4] = [
    ("Colors", "colors"),
    ("FadeColors", "fade_colors"),
    ("Trail", "has_trail"),
    ("Flicker", "has_twinkle"),
];

const MAP_DECORATIONS: [&str; 34] = [
    "player",
    "frame",
    "red_marker",
    "blue_marker",
    "target_x",
    "target_point",
    "player_off_map",
    "player_off_limits",
    "mansion",
    "monument",
    "banner_white",
    "banner_orange",
    "banner_magenta",
    "banner_light_blue",
    "banner_yellow",
    "banner_lime",
    "banner_pink",
    "banner_gray",
    "banner_light_gray",
    "banner_cyan",
    "banner_purple",
    "banner_blue",
    "banner_brown",
    "banner_green",
    "banner_red",
    "banner_black",
    "red_x",
    "village_desert",
    "village_plains",
    "village_savanna",
    "village_snowy",
    "village_taiga",
    "jungle_temple",
    "swamp_hut",
];

/// Tags that became one component as they are, with the default that is left out.
const MOVED_TAGS: [(&str, &str, Option<i32>); 4] = [
    ("Damage", "minecraft:damage", Some(0)),
    ("RepairCost", "minecraft:repair_cost", Some(0)),
    ("CustomModelData", "minecraft:custom_model_data", None),
    ("EntityTag", "minecraft:entity_data", None),
];

/// Tags of one item that became one component as they are.
const MOVED_ITEM_TAGS: [(&str, &str, &str); 6] = [
    ("minecraft:filled_map", "map", "minecraft:map_id"),
    (
        "minecraft:suspicious_stew",
        "effects",
        "minecraft:suspicious_stew_effects",
    ),
    (
        "minecraft:debug_stick",
        "DebugProperty",
        "minecraft:debug_stick_state",
    ),
    ("minecraft:goat_horn", "instrument", "minecraft:instrument"),
    ("minecraft:knowledge_book", "Recipes", "minecraft:recipes"),
    ("minecraft:bundle", "Items", "minecraft:bundle_contents"),
];

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        let Some(count) = stack.get_numeric_int("Count") else {
            return;
        };
        if stack.get_string("id").is_none() {
            return;
        }
        let item = namespaced_id(stack);
        stack.child_tags.remove("Count");
        let tag = match stack.child_tags.remove("tag") {
            Some(NbtTag::Compound(tag)) => tag,
            _ => NbtCompound::new(),
        };
        let components = to_components(&item, tag);
        stack.put_string("id", item);
        stack.put_int("count", count);
        if !components.is_empty() {
            stack.put_compound("components", components);
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        if stack.get_string("id").is_none() || stack.has("Count") {
            return;
        }
        let item = namespaced_id(stack);
        let count = stack.get_numeric_int("count").unwrap_or(1);
        stack.child_tags.remove("count");
        stack.put_byte("Count", count as i8);
        let Some(NbtTag::Compound(components)) = stack.child_tags.remove("components") else {
            return;
        };
        put_unless_empty(stack, "tag", to_tag(&item, components));
    });
}

fn to_components(item: &str, mut tag: NbtCompound) -> NbtCompound {
    let mut components = NbtCompound::new();
    let hidden = tag.get_numeric_int("HideFlags").unwrap_or(0);
    tag.child_tags.remove("HideFlags");

    for (key, component, default) in MOVED_TAGS {
        if let Some(value) = tag.child_tags.remove(key)
            && default.is_none_or(|default| value != NbtTag::Int(default))
        {
            components.put(component, value);
        }
    }
    if let Some(state) = tag.child_tags.remove("BlockStateTag") {
        components.put("minecraft:block_state", fix_block_state(state));
    }
    let mut data = take_compound(&mut tag, "BlockEntityTag");
    block_entity_to_components(&mut data, &mut components);
    if data.child_tags.keys().any(|key| &**key != "id") {
        components.put_compound("minecraft:block_entity_data", data);
    }
    if let Some(unbreakable) = tag.child_tags.remove("Unbreakable")
        && unbreakable.as_numeric_int().is_some_and(|value| value != 0)
    {
        let component = NbtCompound::new();
        put_with_tooltip(
            &mut components,
            "minecraft:unbreakable",
            component,
            hidden & HIDE_UNBREAKABLE != 0,
        );
    }

    fix_enchantments(
        &mut tag,
        &mut components,
        ("Enchantments", "minecraft:enchantments"),
        hidden & HIDE_ENCHANTMENTS != 0,
    );
    if item == "minecraft:enchanted_book" {
        fix_enchantments(
            &mut tag,
            &mut components,
            ("StoredEnchantments", "minecraft:stored_enchantments"),
            hidden & HIDE_ADDITIONAL != 0,
        );
    }
    fix_display(item, &mut tag, &mut components, hidden & HIDE_DYE != 0);
    for (key, component, flag) in [
        ("CanDestroy", "minecraft:can_break", HIDE_CAN_DESTROY),
        ("CanPlaceOn", "minecraft:can_place_on", HIDE_CAN_PLACE),
    ] {
        if let Some(blocks) = tag.child_tags.remove(key) {
            let blocks = into_list(blocks).into_iter().map(|block| match &block {
                NbtTag::String(predicate) => NbtTag::Compound(parse_block_predicate(predicate)),
                _ => block,
            });
            let mut predicates = NbtCompound::new();
            predicates.put_list("predicates", blocks.collect());
            put_with_tooltip(&mut components, component, predicates, hidden & flag != 0);
        }
    }
    if let Some(modifiers) = tag.child_tags.remove("AttributeModifiers") {
        let modifiers = compounds(into_list(modifiers)).map(|modifier| fix_modifier(&modifier));
        let mut component = NbtCompound::new();
        component.put_list("modifiers", modifiers.collect());
        put_with_tooltip(
            &mut components,
            "minecraft:attribute_modifiers",
            component,
            hidden & HIDE_MODIFIERS != 0,
        );
    }
    if let Some(NbtTag::Compound(trim)) = tag.child_tags.remove("Trim") {
        put_with_tooltip(
            &mut components,
            "minecraft:trim",
            trim,
            hidden & HIDE_UPGRADES != 0,
        );
    }
    if hidden & HIDE_ADDITIONAL != 0 {
        components.put_compound("minecraft:hide_additional_tooltip", NbtCompound::new());
    }
    fix_item_tags(item, &mut tag, &mut components);

    if !tag.is_empty() {
        components.put_compound("minecraft:custom_data", tag);
    }
    components
}

/// What only certain items have in their tag.
fn fix_item_tags(item: &str, tag: &mut NbtCompound, components: &mut NbtCompound) {
    for (holder, key, component) in MOVED_ITEM_TAGS {
        if item == holder
            && let Some(value) = tag.child_tags.remove(key)
            && value != NbtTag::List(Vec::new())
        {
            components.put(component, value);
        }
    }
    match item {
        "minecraft:crossbow" => {
            tag.child_tags.remove("Charged");
            if let Some(projectiles) = tag.child_tags.remove("ChargedProjectiles")
                && projectiles != NbtTag::List(Vec::new())
            {
                components.put("minecraft:charged_projectiles", projectiles);
            }
        }
        "minecraft:filled_map" => {
            let mut decorations = NbtCompound::new();
            for decoration in take_compounds(tag, "Decorations") {
                let id = decoration.get_string("id").unwrap_or_default();
                if !decorations.has(id) {
                    decorations.put_compound(id, fix_decoration(&decoration));
                }
            }
            if !decorations.is_empty() {
                components.put_compound("minecraft:map_decorations", decorations);
            }
        }
        "minecraft:writable_book" => {
            if let Some(pages) = fix_pages(tag) {
                let mut book = NbtCompound::new();
                book.put_list("pages", pages);
                components.put_compound("minecraft:writable_book_content", book);
            }
        }
        "minecraft:written_book" => {
            components.put_compound("minecraft:written_book_content", fix_book(tag));
        }
        "minecraft:pufferfish_bucket"
        | "minecraft:salmon_bucket"
        | "minecraft:cod_bucket"
        | "minecraft:tropical_fish_bucket"
        | "minecraft:axolotl_bucket"
        | "minecraft:tadpole_bucket" => {
            let mut data = NbtCompound::new();
            for key in BUCKETED_MOB_TAGS {
                move_field(tag, key, &mut data, key);
            }
            if !data.is_empty() {
                components.put_compound("minecraft:bucket_entity_data", data);
            }
        }
        "minecraft:compass" => fix_lodestone(tag, components),
        "minecraft:firework_rocket" => {
            if let Some(NbtTag::Compound(mut fireworks)) = tag.child_tags.remove("Fireworks") {
                let explosions = take_compounds(&mut fireworks, "Explosions")
                    .map(|explosion| NbtTag::Compound(fix_explosion(explosion)));
                let mut component = NbtCompound::new();
                component.put_list("explosions", explosions.collect());
                let flight = fireworks.get_numeric_int("Flight").unwrap_or(0);
                fireworks.child_tags.remove("Flight");
                component.put_byte("flight_duration", flight as i8);
                components.put_compound("minecraft:fireworks", component);
                put_unless_empty(tag, "Fireworks", fireworks);
            }
        }
        "minecraft:firework_star" => {
            if let Some(NbtTag::Compound(mut explosion)) = tag.child_tags.remove("Explosion") {
                components.put_compound(
                    "minecraft:firework_explosion",
                    fix_explosion(explosion.clone()),
                );
                explosion.child_tags.remove("Type");
                for (old, _) in EXPLOSION_FIELDS {
                    explosion.child_tags.remove(old);
                }
                put_unless_empty(tag, "Explosion", explosion);
            }
        }
        "minecraft:player_head" => {
            if let Some(owner) = tag.child_tags.remove("SkullOwner") {
                components.put_compound("minecraft:profile", fix_profile(&owner));
            }
        }
        item if holds_potion(item) => {
            let contents = fix_potion(tag);
            if !contents.is_empty() {
                components.put_compound("minecraft:potion_contents", contents);
            }
        }
        _ => {}
    }
}

fn fix_book(tag: &mut NbtCompound) -> NbtCompound {
    let pages = fix_pages(tag);
    let mut book = NbtCompound::new();
    let title = tag.child_tags.remove("title");
    let title = title.as_ref().and_then(|title| title.extract_string());
    let filtered = tag.child_tags.remove("filtered_title");
    let filtered = filtered.as_ref().and_then(|title| title.extract_string());
    book.put("title", filtered_text(title.unwrap_or_default(), filtered));
    for key in ["author", "resolved", "generation"] {
        move_field(tag, key, &mut book, key);
    }
    if let Some(pages) = pages {
        book.put_list("pages", pages);
    }
    book
}

fn fix_potion(tag: &mut NbtCompound) -> NbtCompound {
    let mut contents = NbtCompound::new();
    if let Some(NbtTag::String(potion)) = tag.child_tags.remove("Potion")
        && &*potion != "minecraft:empty"
    {
        contents.put("potion", NbtTag::String(potion));
    }
    move_field(tag, "CustomPotionColor", &mut contents, "custom_color");
    move_field(
        tag,
        "custom_potion_effects",
        &mut contents,
        "custom_effects",
    );
    contents
}

fn to_tag(item: &str, mut components: NbtCompound) -> NbtCompound {
    let mut tag = take_compound(&mut components, "minecraft:custom_data");
    let mut hidden = 0;

    for (key, component, _) in MOVED_TAGS {
        move_field(&mut components, component, &mut tag, key);
    }
    move_field(
        &mut components,
        "minecraft:block_state",
        &mut tag,
        "BlockStateTag",
    );
    let mut data = take_compound(&mut components, "minecraft:block_entity_data");
    components_to_block_entity(item, &mut components, &mut data);
    put_unless_empty(&mut tag, "BlockEntityTag", data);
    if components.has("minecraft:unbreakable") {
        tag.put_bool("Unbreakable", true);
        take_with_tooltip(
            &mut components,
            "minecraft:unbreakable",
            HIDE_UNBREAKABLE,
            &mut hidden,
        );
    }

    for (key, component, flag) in [
        ("Enchantments", "minecraft:enchantments", HIDE_ENCHANTMENTS),
        (
            "StoredEnchantments",
            "minecraft:stored_enchantments",
            HIDE_ADDITIONAL,
        ),
    ] {
        let Some(enchantments) = take_with_tooltip(&mut components, component, flag, &mut hidden)
        else {
            continue;
        };
        let levels = enchantments.get_compound("levels");
        let levels = levels.into_iter().flat_map(|levels| &levels.child_tags);
        let enchantments: Vec<_> = levels
            .map(|(id, level)| {
                let mut enchantment = NbtCompound::new();
                enchantment.put("id", NbtTag::String(id.clone()));
                enchantment.put_short("lvl", level.as_numeric_short().unwrap_or(1));
                NbtTag::Compound(enchantment)
            })
            .collect();
        if !enchantments.is_empty() {
            tag.put_list(key, enchantments);
        }
    }
    if components.get_bool("minecraft:enchantment_glint_override") == Some(true)
        && !tag.has("Enchantments")
    {
        // Any entry makes the item glint, and one without an id is not listed
        tag.put_list("Enchantments", vec![NbtTag::Compound(NbtCompound::new())]);
    }

    let display = revert_display(&mut components, &mut hidden);
    put_unless_empty(&mut tag, "display", display);

    for (key, component, flag) in [
        ("CanDestroy", "minecraft:can_break", HIDE_CAN_DESTROY),
        ("CanPlaceOn", "minecraft:can_place_on", HIDE_CAN_PLACE),
    ] {
        if let Some(mut predicates) =
            take_with_tooltip(&mut components, component, flag, &mut hidden)
        {
            let blocks = take_compounds(&mut predicates, "predicates")
                .flat_map(|predicate| write_block_predicate(&predicate))
                .map(|block| NbtTag::String(block.into()));
            tag.put_list(key, blocks.collect());
        }
    }
    if let Some(mut modifiers) = take_with_tooltip(
        &mut components,
        "minecraft:attribute_modifiers",
        HIDE_MODIFIERS,
        &mut hidden,
    ) {
        let modifiers = take_compounds(&mut modifiers, "modifiers")
            .map(|modifier| NbtTag::Compound(revert_modifier(modifier)));
        tag.put_list("AttributeModifiers", modifiers.collect());
    }
    if let Some(trim) = take_with_tooltip(
        &mut components,
        "minecraft:trim",
        HIDE_UPGRADES,
        &mut hidden,
    ) {
        tag.put_compound("Trim", trim);
    }
    if components.has("minecraft:hide_additional_tooltip") {
        hidden |= HIDE_ADDITIONAL;
    }
    revert_item_tags(&mut components, &mut tag);
    if hidden != 0 {
        tag.put_int("HideFlags", hidden);
    }
    add_names(item, &mut tag);
    tag
}

fn revert_display(components: &mut NbtCompound, hidden: &mut i32) -> NbtCompound {
    let mut display = NbtCompound::new();
    move_field(components, "minecraft:custom_name", &mut display, "Name");
    move_field(components, "minecraft:lore", &mut display, "Lore");
    if let Some(color) = take_with_tooltip(components, "minecraft:dyed_color", HIDE_DYE, hidden)
        && let Some(rgb) = color.get("rgb")
    {
        display.put("color", rgb.clone());
    }
    if let Some(key) = components
        .get_string("minecraft:item_name")
        .and_then(crate::text::translation_key)
    {
        display.put_string("LocName", key);
    }
    display
}

fn revert_item_tags(components: &mut NbtCompound, tag: &mut NbtCompound) {
    for (_, key, component) in MOVED_ITEM_TAGS {
        move_field(components, component, tag, key);
    }
    if let Some(projectiles) = components
        .child_tags
        .remove("minecraft:charged_projectiles")
    {
        tag.put("ChargedProjectiles", projectiles);
        tag.put_bool("Charged", true);
    }
    let decorations = take_compound(components, "minecraft:map_decorations");
    if !decorations.is_empty() {
        let decorations = decorations.into_iter().filter_map(|(id, decoration)| {
            Some(NbtTag::Compound(revert_decoration(
                &id,
                decoration.extract_compound()?,
            )))
        });
        tag.put_list("Decorations", decorations.collect());
    }
    if let Some(NbtTag::Compound(mut book)) = components
        .child_tags
        .remove("minecraft:writable_book_content")
    {
        revert_pages(&mut book, tag);
    }
    if let Some(NbtTag::Compound(mut book)) = components
        .child_tags
        .remove("minecraft:written_book_content")
    {
        revert_pages(&mut book, tag);
        if let Some(title) = book.get("title") {
            let (title, filtered) = split_filtered_text(title);
            tag.put_string("title", title.to_string());
            if let Some(filtered) = filtered {
                tag.put_string("filtered_title", filtered.to_string());
            }
        }
        for key in ["author", "resolved", "generation"] {
            move_field(&mut book, key, tag, key);
        }
    }
    let bucketed = take_compound(components, "minecraft:bucket_entity_data");
    tag.child_tags.extend(bucketed.child_tags);
    if let Some(NbtTag::Compound(mut tracker)) =
        components.child_tags.remove("minecraft:lodestone_tracker")
    {
        let mut target = take_compound(&mut tracker, "target");
        move_field(&mut target, "pos", tag, "LodestonePos");
        move_field(&mut target, "dimension", tag, "LodestoneDimension");
        tag.put_bool(
            "LodestoneTracked",
            tracker.get_bool("tracked").unwrap_or(true),
        );
    }
    if let Some(NbtTag::Compound(mut fireworks)) =
        components.child_tags.remove("minecraft:fireworks")
    {
        let mut old = NbtCompound::new();
        let explosions = take_compounds(&mut fireworks, "explosions")
            .map(|explosion| NbtTag::Compound(revert_explosion(explosion)));
        old.put_list("Explosions", explosions.collect());
        move_field(&mut fireworks, "flight_duration", &mut old, "Flight");
        tag.put_compound("Fireworks", old);
    }
    if let Some(NbtTag::Compound(explosion)) =
        components.child_tags.remove("minecraft:firework_explosion")
    {
        tag.put_compound("Explosion", revert_explosion(explosion));
    }
    if let Some(profile) = components.child_tags.remove("minecraft:profile") {
        tag.put_compound("SkullOwner", revert_profile(&profile));
    }
    let mut potion = take_compound(components, "minecraft:potion_contents");
    move_field(&mut potion, "potion", tag, "Potion");
    move_field(&mut potion, "custom_color", tag, "CustomPotionColor");
    move_field(&mut potion, "custom_effects", tag, "custom_potion_effects");
}

fn fix_block_state(state: NbtTag) -> NbtTag {
    let NbtTag::Compound(state) = state else {
        return state;
    };
    let properties = state.into_iter().map(|(key, value)| {
        let number = value
            .as_numeric_int()
            .filter(|_| BOOLEAN_BLOCK_STATE_PROPERTIES.contains(&&*key));
        let text = match (&value, number) {
            (_, Some(flag)) => Some((flag != 0).to_string()),
            (NbtTag::Float(value), _) => Some(format!("{value:?}")),
            (NbtTag::Double(value), _) => Some(format!("{value:?}")),
            (value, _) => value.as_numeric_long().map(|value| value.to_string()),
        };
        (key, text.map_or(value, |text| NbtTag::String(text.into())))
    });
    NbtTag::Compound(properties.collect())
}

const fn is_container(id: &str) -> bool {
    matches!(
        id.as_bytes(),
        b"minecraft:shulker_box"
            | b"minecraft:chest"
            | b"minecraft:trapped_chest"
            | b"minecraft:furnace"
            | b"minecraft:ender_chest"
            | b"minecraft:dispenser"
            | b"minecraft:dropper"
            | b"minecraft:brewing_stand"
            | b"minecraft:hopper"
            | b"minecraft:barrel"
            | b"minecraft:smoker"
            | b"minecraft:blast_furnace"
            | b"minecraft:campfire"
            | b"minecraft:chiseled_bookshelf"
            | b"minecraft:crafter"
    )
}

fn block_entity_to_components(data: &mut NbtCompound, components: &mut NbtCompound) {
    move_field(data, "Lock", components, "minecraft:lock");
    if let Some(table) = data.child_tags.remove("LootTable") {
        let mut loot = NbtCompound::new();
        loot.put("loot_table", table);
        let seed = data.get_numeric_long("LootTableSeed").unwrap_or(0);
        data.child_tags.remove("LootTableSeed");
        if seed != 0 {
            loot.put_long("seed", seed);
        }
        components.put_compound("minecraft:container_loot", loot);
    }

    match namespaced_id(data).as_str() {
        "minecraft:skull" => move_field(
            data,
            "note_block_sound",
            components,
            "minecraft:note_block_sound",
        ),
        "minecraft:decorated_pot" => {
            move_field(data, "sherds", components, "minecraft:pot_decorations");
            if let Some(item) = data.child_tags.remove("item") {
                components.put_list("minecraft:container", vec![container_slot(0, item)]);
            }
        }
        "minecraft:banner" => {
            move_field(data, "patterns", components, "minecraft:banner_patterns");
            if let Some(base) = data.get_numeric_int("Base") {
                components.put_string("minecraft:base_color", dye_name(base).to_string());
            }
            data.child_tags.remove("Base");
        }
        "minecraft:beehive" => move_field(data, "bees", components, "minecraft:bees"),
        id if is_container(id) => {
            let slots: Vec<_> = take_compounds(data, "Items")
                .map(|mut item| {
                    let slot = item.get_numeric_byte("Slot").unwrap_or(0);
                    item.child_tags.remove("Slot");
                    container_slot(slot.cast_unsigned(), NbtTag::Compound(item))
                })
                .collect();
            if !slots.is_empty() {
                components.put_list("minecraft:container", slots);
            }
        }
        _ => {}
    }
}

fn container_slot(slot: u8, item: NbtTag) -> NbtTag {
    let mut entry = NbtCompound::new();
    entry.put_int("slot", i32::from(slot));
    entry.put("item", item);
    NbtTag::Compound(entry)
}

fn components_to_block_entity(item: &str, components: &mut NbtCompound, data: &mut NbtCompound) {
    let id = {
        let mut tag = NbtCompound::new();
        tag.put_compound("BlockEntityTag", data.clone());
        add_names(item, &mut tag);
        tag.get_compound("BlockEntityTag")
            .map_or_else(String::new, namespaced_id)
    };
    if id.is_empty() {
        return;
    }

    move_field(components, "minecraft:lock", data, "Lock");
    let mut loot = take_compound(components, "minecraft:container_loot");
    move_field(&mut loot, "loot_table", data, "LootTable");
    move_field(&mut loot, "seed", data, "LootTableSeed");
    match id.as_str() {
        "minecraft:skull" => move_field(
            components,
            "minecraft:note_block_sound",
            data,
            "note_block_sound",
        ),
        "minecraft:decorated_pot" => {
            move_field(components, "minecraft:pot_decorations", data, "sherds");
            if let Some(mut slot) = take_compounds(components, "minecraft:container").next() {
                move_field(&mut slot, "item", data, "item");
            }
        }
        "minecraft:banner" => {
            move_field(components, "minecraft:banner_patterns", data, "patterns");
            rename_and_fix(components, "minecraft:base_color", "Base", |color| {
                NbtTag::Int(dye_number(color.extract_string().unwrap_or_default()))
            });
            move_field(components, "Base", data, "Base");
        }
        "minecraft:beehive" => move_field(components, "minecraft:bees", data, "bees"),
        id if is_container(id) => {
            let items: Vec<_> = take_compounds(components, "minecraft:container")
                .map(|mut slot| {
                    let mut item = take_compound(&mut slot, "item");
                    let slot = slot.get_numeric_int("slot").unwrap_or(0);
                    item.put_byte("Slot", slot as i8);
                    NbtTag::Compound(item)
                })
                .collect();
            if !items.is_empty() {
                data.put_list("Items", items);
            }
        }
        _ => {}
    }
}

fn fix_enchantments(
    tag: &mut NbtCompound,
    components: &mut NbtCompound,
    (key, component): (&str, &str),
    hide: bool,
) {
    let enchantments = tag.child_tags.remove(key);
    let has_list = enchantments.is_some();
    let mut levels = NbtCompound::new();
    for enchantment in compounds(enchantments.map(into_list).unwrap_or_default()) {
        if let Some(id) = enchantment.get_string("id")
            && let Some(level) = enchantment.get_numeric_int("lvl")
            && level > 0
        {
            levels.put_int(id, level.min(255));
        }
    }
    if has_list && levels.is_empty() {
        components.put_bool("minecraft:enchantment_glint_override", true);
    }
    if !levels.is_empty() || hide {
        let mut enchantments = NbtCompound::new();
        enchantments.put_compound("levels", levels);
        put_with_tooltip(components, component, enchantments, hide);
    }
}

fn fix_display(item: &str, tag: &mut NbtCompound, components: &mut NbtCompound, hide_dye: bool) {
    let is_json = |text: &NbtTag| {
        text.extract_string()
            .is_some_and(|text| serde_json::from_str::<serde_json::Value>(text).is_ok())
    };
    let mut display = take_compound(tag, "display");
    if let Some(name) = display.child_tags.remove("Name").filter(is_json) {
        components.put("minecraft:custom_name", name);
    }
    if let Some(lore) = display.child_tags.remove("Lore") {
        let lines = into_list(lore).into_iter().filter(is_json);
        components.put_list("minecraft:lore", lines.collect());
    }
    let color = display.get_numeric_int("color");
    display.child_tags.remove("color");
    if color.is_some() || hide_dye {
        let mut dyed = NbtCompound::new();
        dyed.put_int("rgb", color.unwrap_or(DEFAULT_LEATHER_COLOR));
        put_with_tooltip(components, "minecraft:dyed_color", dyed, hide_dye);
    }
    if let Some(NbtTag::String(key)) = display.child_tags.remove("LocName") {
        let name = serde_json::json!({ "translate": &*key });
        components.put_string("minecraft:item_name", name.to_string());
    }
    if item == "minecraft:filled_map" {
        move_field(&mut display, "MapColor", components, "minecraft:map_color");
    }
    put_unless_empty(tag, "display", display);
}

/// A block or tag with properties and data, as in `minecraft:chest[facing=north]{}`.
fn parse_block_predicate(predicate: &str) -> NbtCompound {
    let between = |open: char, close: char| {
        let start = predicate.find(open)?;
        let end = predicate.find(close)?;
        predicate.get(start..=end)
    };
    let mut parsed = NbtCompound::new();
    let name = predicate.split(['[', '{']).next().unwrap_or_default();
    parsed.put_string("blocks", name.trim().to_string());
    if let Some(properties) = between('[', ']') {
        let properties = properties
            .trim_matches(['[', ']'])
            .split(',')
            .filter_map(|property| property.split_once('='))
            .map(|(key, value)| (key.trim().to_string(), string_tag(value.trim())));
        parsed.put_compound("state", properties.collect());
    }
    if let Some(data) = between('{', '}') {
        parsed.put_string("nbt", data.to_string());
    }
    parsed
}

fn write_block_predicate(predicate: &NbtCompound) -> Vec<String> {
    let blocks = match predicate.get("blocks") {
        Some(NbtTag::String(block)) => vec![&**block],
        Some(NbtTag::List(blocks)) => blocks.iter().filter_map(NbtTag::extract_string).collect(),
        _ => Vec::new(),
    };
    let state = predicate.get_compound("state");
    let mut suffix = state.map_or_else(String::new, |state| {
        let properties: Vec<_> = state
            .child_tags
            .iter()
            .filter_map(|(key, value)| Some(format!("{key}={}", value.extract_string()?)))
            .collect();
        format!("[{}]", properties.join(","))
    });
    suffix += predicate.get_string("nbt").unwrap_or_default();
    blocks
        .into_iter()
        .map(|block| format!("{block}{suffix}"))
        .collect()
}

fn fix_modifier(old: &NbtCompound) -> NbtTag {
    let mut modifier = NbtCompound::new();
    modifier.put_string("name", String::new());
    modifier.put_double("amount", 0.0);
    let operation = old.get_numeric_int("Operation").unwrap_or(0);
    let operation = usize::try_from(operation)
        .ok()
        .and_then(|operation| ATTRIBUTE_OPERATIONS.get(operation));
    modifier.put_string(
        "operation",
        (*operation.unwrap_or(&ATTRIBUTE_OPERATIONS[0])).to_string(),
    );
    for (from, to) in [
        ("AttributeName", "type"),
        ("Slot", "slot"),
        ("UUID", "uuid"),
        ("Name", "name"),
        ("Amount", "amount"),
    ] {
        if let Some(value) = old.get(from) {
            modifier.put(to, value.clone());
        }
    }
    NbtTag::Compound(modifier)
}

fn revert_modifier(mut modifier: NbtCompound) -> NbtCompound {
    for (to, from) in [
        ("AttributeName", "type"),
        ("Slot", "slot"),
        ("UUID", "uuid"),
        ("Name", "name"),
        ("Amount", "amount"),
    ] {
        rename_field(&mut modifier, from, to);
    }
    rename_and_fix(&mut modifier, "operation", "Operation", |operation| {
        let operation = ATTRIBUTE_OPERATIONS
            .iter()
            .position(|name| Some(*name) == operation.extract_string());
        NbtTag::Int(operation.unwrap_or(0) as i32)
    });
    modifier
}

fn fix_decoration(old: &NbtCompound) -> NbtCompound {
    let kind = old.get_numeric_int("type").unwrap_or(0);
    let kind = usize::try_from(kind)
        .ok()
        .and_then(|kind| MAP_DECORATIONS.get(kind))
        .unwrap_or(&MAP_DECORATIONS[0]);
    let mut decoration = NbtCompound::new();
    decoration.put_string("type", (*kind).to_string());
    for axis in ["x", "z"] {
        decoration.put_double(axis, old.get_numeric_double(axis).unwrap_or(0.0));
    }
    let rotation = old.get_numeric_double("rot").unwrap_or(0.0);
    decoration.put_float("rotation", rotation as f32);
    decoration
}

fn revert_decoration(id: &str, decoration: &NbtCompound) -> NbtCompound {
    let kind = decoration.get_string("type").unwrap_or_default();
    let kind = kind.strip_prefix("minecraft:").unwrap_or(kind);
    let kind = MAP_DECORATIONS.iter().position(|name| *name == kind);
    let mut old = NbtCompound::new();
    old.put_string("id", id.to_string());
    old.put_byte("type", kind.unwrap_or(0) as i8);
    for (from, to) in [("x", "x"), ("z", "z"), ("rotation", "rot")] {
        old.put_double(to, decoration.get_numeric_double(from).unwrap_or(0.0));
    }
    old
}

fn fix_pages(tag: &mut NbtCompound) -> Option<Vec<NbtTag>> {
    let filtered = take_compound(tag, "filtered_pages");
    let pages = into_list(tag.child_tags.remove("pages")?);
    let pages: Vec<_> = pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            let filtered = filtered.get_string(&index.to_string());
            filtered_text(page.extract_string().unwrap_or_default(), filtered)
        })
        .collect();
    (!pages.is_empty()).then_some(pages)
}

fn revert_pages(book: &mut NbtCompound, tag: &mut NbtCompound) {
    let Some(pages) = book.child_tags.remove("pages") else {
        return;
    };
    let mut filtered_pages = NbtCompound::new();
    let pages = into_list(pages);
    let pages = pages.iter().enumerate().map(|(index, page)| {
        let (page, filtered) = split_filtered_text(page);
        if let Some(filtered) = filtered {
            filtered_pages.put_string(&index.to_string(), filtered.to_string());
        }
        string_tag(page)
    });
    tag.put_list("pages", pages.collect());
    put_unless_empty(tag, "filtered_pages", filtered_pages);
}

fn filtered_text(text: &str, filtered: Option<&str>) -> NbtTag {
    let mut page = NbtCompound::new();
    page.put_string("raw", text.to_string());
    if let Some(filtered) = filtered {
        page.put_string("filtered", filtered.to_string());
    }
    NbtTag::Compound(page)
}

fn split_filtered_text(text: &NbtTag) -> (&str, Option<&str>) {
    match text {
        NbtTag::Compound(text) => (
            text.get_string("raw").unwrap_or_default(),
            text.get_string("filtered"),
        ),
        text => (text.extract_string().unwrap_or_default(), None),
    }
}

fn fix_lodestone(tag: &mut NbtCompound, components: &mut NbtCompound) {
    let position = tag.child_tags.remove("LodestonePos");
    let dimension = tag.child_tags.remove("LodestoneDimension");
    if position.is_none() && dimension.is_none() {
        return;
    }
    let tracked = tag
        .get_numeric_int("LodestoneTracked")
        .is_none_or(|tracked| tracked != 0);
    tag.child_tags.remove("LodestoneTracked");
    let mut tracker = NbtCompound::new();
    if let Some(position) = position
        && let Some(dimension) = dimension
    {
        let mut target = NbtCompound::new();
        target.put("pos", position);
        target.put("dimension", dimension);
        tracker.put_compound("target", target);
    }
    if !tracked {
        tracker.put_bool("tracked", false);
    }
    components.put_compound("minecraft:lodestone_tracker", tracker);
}

fn fix_explosion(mut explosion: NbtCompound) -> NbtCompound {
    let shape = explosion.get_numeric_int("Type").unwrap_or(0);
    let shape = usize::try_from(shape)
        .ok()
        .and_then(|shape| EXPLOSION_SHAPES.get(shape))
        .unwrap_or(&EXPLOSION_SHAPES[0]);
    explosion.child_tags.remove("Type");
    explosion.put_string("shape", (*shape).to_string());
    for (old, new) in EXPLOSION_FIELDS {
        rename_field(&mut explosion, old, new);
    }
    explosion
}

fn revert_explosion(mut explosion: NbtCompound) -> NbtCompound {
    rename_and_fix(&mut explosion, "shape", "Type", |shape| {
        let shape = EXPLOSION_SHAPES
            .iter()
            .position(|name| Some(*name) == shape.extract_string());
        NbtTag::Byte(shape.unwrap_or(0) as i8)
    });
    for (old, new) in EXPLOSION_FIELDS {
        rename_field(&mut explosion, new, old);
    }
    explosion
}

/// Vanilla `ItemStackComponentizationFix.fixProfile`.
pub fn fix_profile(owner: &NbtTag) -> NbtCompound {
    let mut profile = NbtCompound::new();
    let mut put_name = |name: &str| {
        let is_valid = name.len() <= 16 && name.bytes().all(|byte| (33..127).contains(&byte));
        if is_valid {
            profile.put_string("name", name.to_string());
        }
    };
    let owner = match owner {
        NbtTag::String(name) => {
            put_name(name);
            return profile;
        }
        NbtTag::Compound(owner) => owner,
        _ => &NbtCompound::new(),
    };
    put_name(owner.get_string("Name").unwrap_or_default());
    if let Some(id) = owner.get("Id") {
        profile.put("id", id.clone());
    }
    let mut properties = Vec::new();
    for (name, values) in owner
        .get_compound("Properties")
        .into_iter()
        .flat_map(|properties| &properties.child_tags)
    {
        for value in values.extract_list().unwrap_or_default() {
            let value = value.extract_compound();
            let field = |key| value.and_then(|value| value.get_string(key));
            let mut property = NbtCompound::new();
            property.put_string("name", name.to_string());
            property.put_string("value", field("Value").unwrap_or_default().to_string());
            if let Some(signature) = field("Signature") {
                property.put_string("signature", signature.to_string());
            }
            properties.push(NbtTag::Compound(property));
        }
    }
    if owner
        .get_compound("Properties")
        .is_some_and(|properties| !properties.is_empty())
    {
        profile.put_list("properties", properties);
    }
    profile
}

/// The owner of a head before 1.20.5.
#[must_use]
pub fn revert_profile(profile: &NbtTag) -> NbtCompound {
    let mut owner = NbtCompound::new();
    let profile = match profile {
        NbtTag::String(name) => {
            owner.put("Name", NbtTag::String(name.clone()));
            return owner;
        }
        NbtTag::Compound(profile) => profile,
        _ => return owner,
    };
    for (from, to) in [("name", "Name"), ("id", "Id")] {
        if let Some(value) = profile.get(from) {
            owner.put(to, value.clone());
        }
    }
    let mut properties = NbtCompound::new();
    for property in profile.get_list("properties").unwrap_or_default() {
        let Some(property) = property.extract_compound() else {
            continue;
        };
        let Some(name) = property.get_string("name") else {
            continue;
        };
        let mut old = NbtCompound::new();
        for (from, to) in [("value", "Value"), ("signature", "Signature")] {
            if let Some(value) = property.get(from) {
                old.put(to, value.clone());
            }
        }
        let mut values = properties.get_list(name).unwrap_or_default().to_vec();
        values.push(NbtTag::Compound(old));
        properties.put_list(name, values);
    }
    put_unless_empty(&mut owner, "Properties", properties);
    owner
}

/// Puts a component that hides itself from the tooltip with `show_in_tooltip`.
fn put_with_tooltip(
    components: &mut NbtCompound,
    key: &str,
    mut component: NbtCompound,
    hide: bool,
) {
    if hide {
        component.put_bool("show_in_tooltip", false);
    }
    components.put_compound(key, component);
}

fn take_with_tooltip(
    components: &mut NbtCompound,
    key: &str,
    flag: i32,
    hidden: &mut i32,
) -> Option<NbtCompound> {
    let Some(NbtTag::Compound(mut component)) = components.child_tags.remove(key) else {
        return None;
    };
    if component.get_bool("show_in_tooltip") == Some(false) {
        *hidden |= flag;
    }
    component.child_tags.remove("show_in_tooltip");
    Some(component)
}

fn move_field(from: &mut NbtCompound, key: &str, to: &mut NbtCompound, new_key: &str) {
    if let Some(value) = from.child_tags.remove(key) {
        to.put(new_key, value);
    }
}

fn put_unless_empty(nbt: &mut NbtCompound, key: &str, value: NbtCompound) {
    if !value.is_empty() {
        nbt.put_compound(key, value);
    }
}

/// Takes the named compound out, an empty one if there is none.
fn take_compound(nbt: &mut NbtCompound, key: &str) -> NbtCompound {
    match nbt.child_tags.get_mut(key) {
        Some(NbtTag::Compound(compound)) => {
            let taken = mem::take(compound);
            nbt.child_tags.remove(key);
            taken
        }
        _ => NbtCompound::new(),
    }
}

fn take_compounds(nbt: &mut NbtCompound, key: &str) -> impl Iterator<Item = NbtCompound> + use<> {
    compounds(
        nbt.child_tags
            .remove(key)
            .map(into_list)
            .unwrap_or_default(),
    )
}

fn into_list(tag: NbtTag) -> Vec<NbtTag> {
    match tag {
        NbtTag::List(list) => list,
        _ => Vec::new(),
    }
}

fn compounds(list: Vec<NbtTag>) -> impl Iterator<Item = NbtCompound> {
    list.into_iter().filter_map(|tag| match tag {
        NbtTag::Compound(compound) => Some(compound),
        _ => None,
    })
}
