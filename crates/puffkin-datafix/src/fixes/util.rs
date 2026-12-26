use puffkin_data::{Block, block_properties::BLOCK_ENTITY_TYPES, entity::EntityType};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{DataFixType, ensure_namespaced};

/// Sides of a decorated pot, in the order of its list of sherds.
pub const POT_SIDES: [&str; 4] = ["back", "left", "right", "front"];

/// Keys of an entity's `equipment`.
const EQUIPMENT_SLOTS: [&str; 8] = [
    "mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle",
];

/// Data that vanilla's schemas give a type of its own.
pub enum Node<'a> {
    Entity(&'a mut NbtCompound),
    BlockEntity(&'a mut NbtCompound),
    ItemStack(&'a mut NbtCompound),
    Components(&'a mut NbtCompound),
    VillagerTrade(&'a mut NbtCompound),
    BlockState(&'a mut NbtCompound),
    Particle(&'a mut NbtTag),
    /// Nested texts are not visited on their own.
    Text(&'a mut NbtTag),
}

type Visitor<'v> = dyn FnMut(Node<'_>) + 'v;

/// Returns the translation key when `tag` is a single-entry compound `{"translate": "<key>"}`.
/// Mirrors vanilla `ExtraDataFixUtils.getPlainTranslationKey`.
pub fn get_plain_translation_key(tag: &NbtTag) -> Option<&str> {
    let NbtTag::Compound(compound) = tag else {
        return None;
    };
    if compound.child_tags.len() != 1 {
        return None;
    }
    compound.get_string("translate")
}

/// Checks whether a block entity or entity compound has the given namespaced `"id"`.
pub fn has_namespaced_id(compound: &NbtCompound, expected: &str) -> bool {
    compound
        .get_string("id")
        .is_some_and(|id| ensure_namespaced(id) == expected)
}

/// The namespaced `"id"`, empty when there is none.
pub fn namespaced_id(compound: &NbtCompound) -> String {
    compound
        .get_string("id")
        .map_or_else(String::new, |id| ensure_namespaced(id).into_owned())
}

/// The named compound.
pub fn compound_mut<'a>(nbt: &'a mut NbtCompound, key: &str) -> Option<&'a mut NbtCompound> {
    match nbt.child_tags.get_mut(key) {
        Some(NbtTag::Compound(compound)) => Some(compound),
        _ => None,
    }
}

/// The compounds in the named list.
pub fn compounds_mut<'a>(
    nbt: &'a mut NbtCompound,
    key: &str,
) -> impl Iterator<Item = &'a mut NbtCompound> {
    let list = match nbt.child_tags.get_mut(key) {
        Some(NbtTag::List(list)) => list.as_mut_slice(),
        _ => &mut [],
    };
    list.iter_mut().filter_map(|tag| match tag {
        NbtTag::Compound(compound) => Some(compound),
        _ => None,
    })
}

/// Vanilla `Dynamic.renameField`.
pub fn rename_field(nbt: &mut NbtCompound, from: &str, to: &str) {
    if let Some(value) = nbt.child_tags.remove(from) {
        nbt.put(to, value);
    }
}

/// Vanilla `Dynamic.renameAndFixField`.
pub fn rename_and_fix(
    nbt: &mut NbtCompound,
    from: &str,
    to: &str,
    fix: impl FnOnce(NbtTag) -> NbtTag,
) {
    if let Some(value) = nbt.child_tags.remove(from) {
        nbt.put(to, fix(value));
    }
}

/// Renames a component, also where a patch removes it. Mirrors vanilla `DataComponentRemainderFix`.
pub fn rename_component(components: &mut NbtCompound, from: &str, to: &str) {
    rename_field(components, from, to);
    rename_field(components, &format!("!{from}"), &format!("!{to}"));
}

pub fn string_tag(value: &str) -> NbtTag {
    NbtTag::String(value.into())
}

/// Visits everything vanilla's schemas know in `nbt`, parents first and always in the same order.
pub fn walk(fix_type: DataFixType, nbt: &mut NbtCompound, f: &mut Visitor<'_>) {
    match fix_type {
        DataFixType::Chunk => {
            for section in compounds_mut(nbt, "sections") {
                if let Some(blocks) = compound_mut(section, "block_states") {
                    for state in compounds_mut(blocks, "palette") {
                        f(Node::BlockState(state));
                    }
                }
            }
            for data in compounds_mut(nbt, "block_entities") {
                walk_block_entity(data, f);
            }
        }
        DataFixType::EntityChunk => {
            for data in compounds_mut(nbt, "Entities") {
                walk_entity(data, f);
            }
        }
        DataFixType::Entity | DataFixType::Player => walk_entity(nbt, f),
        DataFixType::BlockEntity => walk_block_entity(nbt, f),
        DataFixType::ItemStack => walk_item_stack(nbt, f),
        DataFixType::DataComponents => walk_components(nbt, f),
        DataFixType::Level | DataFixType::SavedData => {}
    }
}

fn walk_entity(entity: &mut NbtCompound, f: &mut Visitor<'_>) {
    f(Node::Entity(entity));

    walk_texts(entity, &["CustomName", "LastOutput"], f);
    if has_namespaced_id(entity, "minecraft:text_display") {
        walk_texts(entity, &["text"], f);
    }
    for key in ["Particle", "custom_particle"] {
        if let Some(particle) = entity.child_tags.get_mut(key) {
            f(Node::Particle(particle));
            if let NbtTag::Compound(particle) = particle {
                walk_items(particle, &["item"], f);
                walk_block_states(particle, &["block_state"], f);
            }
        }
    }
    for key in [
        "Inventory",
        "EnderItems",
        "Items",
        "ArmorItems",
        "HandItems",
    ] {
        for stack in compounds_mut(entity, key) {
            walk_item_stack(stack, f);
        }
    }
    walk_items(
        entity,
        &[
            "Item",
            "item",
            "weapon",
            "FireworksItem",
            "ArmorItem",
            "SaddleItem",
            "DecorItem",
            "body_armor_item",
            "saddle",
        ],
        f,
    );
    if let Some(equipment) = compound_mut(entity, "equipment") {
        walk_items(equipment, &EQUIPMENT_SLOTS, f);
    }
    if let Some(offers) = compound_mut(entity, "Offers") {
        for trade in compounds_mut(offers, "Recipes") {
            f(Node::VillagerTrade(trade));
            walk_items(trade, &["buy", "buyB", "sell"], f);
        }
    }
    walk_block_states(
        entity,
        &[
            "BlockState",
            "carriedBlockState",
            "DisplayState",
            "block_state",
            "inBlockState",
        ],
        f,
    );
    if let Some(data) = compound_mut(entity, "TileEntityData") {
        walk_block_entity(data, f);
    }
    walk_spawner(entity, "SpawnData", "SpawnPotentials", f);

    for key in ["Passengers", "ender_pearls"] {
        for entity in compounds_mut(entity, key) {
            walk_entity(entity, f);
        }
    }
    for key in ["ShoulderEntityLeft", "ShoulderEntityRight"] {
        if let Some(entity) = compound_mut(entity, key) {
            walk_entity(entity, f);
        }
    }
    if let Some(vehicle) =
        compound_mut(entity, "RootVehicle").and_then(|vehicle| compound_mut(vehicle, "Entity"))
    {
        walk_entity(vehicle, f);
    }
}

fn walk_block_entity(data: &mut NbtCompound, f: &mut Visitor<'_>) {
    f(Node::BlockEntity(data));

    if let Some(components) = compound_mut(data, "components") {
        walk_components(components, f);
    }
    walk_texts(data, &["CustomName", "custom_name", "LastOutput"], f);
    for key in ["front_text", "back_text"] {
        if let Some(side) = compound_mut(data, key) {
            walk_text_list(side, "messages", f);
            walk_text_list(side, "filtered_messages", f);
        }
    }
    for stack in compounds_mut(data, "Items") {
        walk_item_stack(stack, f);
    }
    walk_items(data, &["item", "RecordItem", "Book"], f);
    if let Some(sherds) = compound_mut(data, "sherds") {
        walk_items(sherds, &POT_SIDES, f);
    }
    // Vaults
    for (key, item) in [("config", "key_item"), ("shared_data", "display_item")] {
        if let Some(data) = compound_mut(data, key) {
            walk_items(data, &[item], f);
        }
    }
    if let Some(data) = compound_mut(data, "server_data") {
        for stack in compounds_mut(data, "items_to_eject") {
            walk_item_stack(stack, f);
        }
    }
    walk_block_states(data, &["blockState"], f);

    walk_spawner(data, "SpawnData", "SpawnPotentials", f);
    walk_spawner(data, "spawn_data", "spawn_potentials", f);
    walk_bees(data, "Bees", "EntityData", f);
    walk_bees(data, "bees", "entity_data", f);
}

fn walk_item_stack(stack: &mut NbtCompound, f: &mut Visitor<'_>) {
    f(Node::ItemStack(stack));

    if let Some(components) = compound_mut(stack, "components") {
        walk_components(components, f);
    }
    // Before 1.20.5
    if stack.has("tag") {
        let item = namespaced_id(stack);
        if let Some(tag) = compound_mut(stack, "tag") {
            add_names(&item, tag);
            for key in ["Items", "ChargedProjectiles"] {
                for stack in compounds_mut(tag, key) {
                    walk_item_stack(stack, f);
                }
            }
            if let Some(data) = compound_mut(tag, "BlockEntityTag") {
                walk_block_entity(data, f);
            }
            if let Some(entity) = compound_mut(tag, "EntityTag") {
                walk_entity(entity, f);
            }
        }
    }
}

fn walk_components(components: &mut NbtCompound, f: &mut Visitor<'_>) {
    f(Node::Components(components));

    walk_texts(
        components,
        &["minecraft:custom_name", "minecraft:item_name"],
        f,
    );
    walk_text_list(components, "minecraft:lore", f);
    if let Some(book) = compound_mut(components, "minecraft:written_book_content")
        && let Some(NbtTag::List(pages)) = book.child_tags.get_mut("pages")
    {
        for page in pages {
            match page {
                NbtTag::Compound(page) if page.has("raw") || page.has("filtered") => {
                    walk_texts(page, &["raw", "filtered"], f);
                }
                page => f(Node::Text(page)),
            }
        }
    }
    for key in ["minecraft:bundle_contents", "minecraft:charged_projectiles"] {
        for stack in compounds_mut(components, key) {
            walk_item_stack(stack, f);
        }
    }
    for slot in compounds_mut(components, "minecraft:container") {
        walk_items(slot, &["item"], f);
    }
    walk_items(
        components,
        &["minecraft:use_remainder", "minecraft:sulfur_cube_content"],
        f,
    );
    if let Some(food) = compound_mut(components, "minecraft:food") {
        walk_items(food, &["using_converts_to"], f);
    }
    if let Some(sherds) = compound_mut(components, "minecraft:pot_decorations") {
        walk_items(sherds, &POT_SIDES, f);
    }
    if let Some(data) = compound_mut(components, "minecraft:block_entity_data") {
        walk_block_entity(data, f);
    }
    if let Some(entity) = compound_mut(components, "minecraft:entity_data") {
        walk_entity(entity, f);
    }
    walk_bees(components, "minecraft:bees", "entity_data", f);
}

fn walk_items(nbt: &mut NbtCompound, keys: &[&str], f: &mut Visitor<'_>) {
    for key in keys {
        if let Some(stack) = compound_mut(nbt, key) {
            walk_item_stack(stack, f);
        }
    }
}

fn walk_block_states(nbt: &mut NbtCompound, keys: &[&str], f: &mut Visitor<'_>) {
    for key in keys {
        if let Some(state) = compound_mut(nbt, key) {
            f(Node::BlockState(state));
        }
    }
}

fn walk_texts(nbt: &mut NbtCompound, keys: &[&str], f: &mut Visitor<'_>) {
    for key in keys {
        if let Some(text) = nbt.child_tags.get_mut(*key) {
            f(Node::Text(text));
        }
    }
}

fn walk_text_list(nbt: &mut NbtCompound, key: &str, f: &mut Visitor<'_>) {
    if let Some(NbtTag::List(texts)) = nbt.child_tags.get_mut(key) {
        for text in texts {
            f(Node::Text(text));
        }
    }
}

/// Vanilla `References.UNTAGGED_SPAWNER`.
fn walk_spawner(nbt: &mut NbtCompound, data: &str, potentials: &str, f: &mut Visitor<'_>) {
    if let Some(entity) =
        compound_mut(nbt, data).and_then(|spawn_data| compound_mut(spawn_data, "entity"))
    {
        walk_entity(entity, f);
    }
    for potential in compounds_mut(nbt, potentials) {
        if let Some(entity) =
            compound_mut(potential, "data").and_then(|data| compound_mut(data, "entity"))
        {
            walk_entity(entity, f);
        }
    }
}

fn walk_bees(nbt: &mut NbtCompound, bees: &str, entity: &str, f: &mut Visitor<'_>) {
    for bee in compounds_mut(nbt, bees) {
        if let Some(entity) = compound_mut(bee, entity) {
            walk_entity(entity, f);
        }
    }
}

/// Names the block entity and entity in the tag of an item, which may leave that to the item.
/// Mirrors vanilla `V99.addNames`.
pub fn add_names(item: &str, tag: &mut NbtCompound) {
    let item = item.strip_prefix("minecraft:").unwrap_or(item);
    if let Some(data) = compound_mut(tag, "BlockEntityTag")
        && let Some(kind) = block_entity_of(item)
    {
        data.put_string("id", format!("minecraft:{kind}"));
    }
    if let Some(entity) = compound_mut(tag, "EntityTag")
        && !entity.has("id")
        && let kind = item.strip_suffix("_spawn_egg").unwrap_or(item)
        && EntityType::from_name(kind).is_some()
    {
        entity.put_string("id", format!("minecraft:{kind}"));
    }
}

/// The type of block entity an item places.
fn block_entity_of(item: &str) -> Option<&'static str> {
    if item == "shield" {
        return Some("banner");
    }
    let block = Block::from_registry_key(item)?;
    BLOCK_ENTITY_TYPES
        .get(usize::from(block.block_entity_type))
        .copied()
}

/// Visits every block entity compound reachable from `nbt` according to `fix_type`.
pub fn visit_block_entities(
    fix_type: DataFixType,
    nbt: &mut NbtCompound,
    f: &mut impl FnMut(&mut NbtCompound),
) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::BlockEntity(data) = node {
            f(data);
        }
    });
}

/// Visits every block entity of one type reachable from `nbt`.
pub fn visit_block_entity(
    fix_type: DataFixType,
    nbt: &mut NbtCompound,
    id: &str,
    f: &mut impl FnMut(&mut NbtCompound),
) {
    visit_block_entities(fix_type, nbt, &mut |data| {
        if has_namespaced_id(data, id) {
            f(data);
        }
    });
}

/// Visits every item stack compound reachable from `nbt` (including nested containers,
/// block entities, entities, passengers, and player inventories).
pub fn visit_item_stacks(
    fix_type: DataFixType,
    nbt: &mut NbtCompound,
    f: &mut impl FnMut(&mut NbtCompound),
) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::ItemStack(stack) = node {
            f(stack);
        }
    });
}

/// Visits every item data components compound reachable from `nbt`.
pub fn visit_data_components(
    fix_type: DataFixType,
    nbt: &mut NbtCompound,
    f: &mut impl FnMut(&mut NbtCompound),
) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::Components(components) = node {
            f(components);
        }
    });
}

/// Visits every entity compound reachable from `nbt` (including passengers).
pub fn visit_entities(
    fix_type: DataFixType,
    nbt: &mut NbtCompound,
    f: &mut impl FnMut(&mut NbtCompound),
) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::Entity(entity) = node {
            f(entity);
        }
    });
}

/// Visits every entity of one type reachable from `nbt`.
pub fn visit_entity(
    fix_type: DataFixType,
    nbt: &mut NbtCompound,
    id: &str,
    f: &mut impl FnMut(&mut NbtCompound),
) {
    visit_entities(fix_type, nbt, &mut |entity| {
        if has_namespaced_id(entity, id) {
            f(entity);
        }
    });
}

/// Visits every text reachable from `nbt`, without the ones nested in it.
pub fn visit_texts(fix_type: DataFixType, nbt: &mut NbtCompound, f: &mut impl FnMut(&mut NbtTag)) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::Text(text) = node {
            f(text);
        }
    });
}

/// Renames an item wherever it is named: stacks and the sherds of decorated pots.
pub fn rename_item(fix_type: DataFixType, nbt: &mut NbtCompound, from: &str, to: &str) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::ItemStack(stack) => rename_id(stack, "id", from, to),
        Node::BlockEntity(data) => rename_in_list(data, "sherds", from, to),
        Node::Components(components) => {
            rename_in_list(components, "minecraft:pot_decorations", from, to);
        }
        _ => {}
    });
}

/// Renames a block in block states with a `Name` and in what adventure mode players may touch.
pub fn rename_block(fix_type: DataFixType, nbt: &mut NbtCompound, from: &str, to: &str) {
    walk(fix_type, nbt, &mut |node| match node {
        Node::BlockState(state) => rename_id(state, "Name", from, to),
        Node::ItemStack(stack) => {
            if let Some(tag) = compound_mut(stack, "tag") {
                rename_in_list(tag, "CanDestroy", from, to);
                rename_in_list(tag, "CanPlaceOn", from, to);
            }
        }
        Node::Components(components) => {
            for key in ["minecraft:can_break", "minecraft:can_place_on"] {
                if let Some(predicate) = compound_mut(components, key) {
                    rename_id(predicate, "blocks", from, to);
                    rename_in_list(predicate, "blocks", from, to);
                    for predicate in compounds_mut(predicate, "predicates") {
                        rename_id(predicate, "blocks", from, to);
                        rename_in_list(predicate, "blocks", from, to);
                    }
                }
                for predicate in compounds_mut(components, key) {
                    rename_id(predicate, "blocks", from, to);
                    rename_in_list(predicate, "blocks", from, to);
                }
            }
        }
        _ => {}
    });
}

/// Renames an id in the named string.
pub fn rename_id(nbt: &mut NbtCompound, key: &str, from: &str, to: &str) {
    if let Some(value) = nbt.child_tags.get_mut(key) {
        rename_id_tag(value, from, to);
    }
}

fn rename_in_list(nbt: &mut NbtCompound, key: &str, from: &str, to: &str) {
    if let Some(NbtTag::List(ids)) = nbt.child_tags.get_mut(key) {
        for id in ids {
            rename_id_tag(id, from, to);
        }
    }
}

fn rename_id_tag(tag: &mut NbtTag, from: &str, to: &str) {
    if let NbtTag::String(id) = tag
        && ensure_namespaced(id) == from
    {
        *id = to.into();
    }
}
