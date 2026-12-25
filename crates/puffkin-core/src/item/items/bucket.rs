use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::block::registry::BlockActionResult;
use crate::{
    block::fluid::place_source_water,
    entity::{EntityBase, player::Player, r#type::from_type},
    item::{ItemBehaviour, ItemMetadata},
};
use puffkin_data::{
    Block, BlockDirection, BlockId, BlockState, BlockStateId,
    block_properties::SlabType,
    data_component_impl::{
        BucketEntityDataImpl, CustomNameImpl, EquipmentSlot, SulfurCubeContentImpl,
    },
    entity::EntityType,
    fluid::Fluid,
    game_event::GameEvent,
    item::Item,
    item_stack::ItemStack,
    sound::{Sound, SoundCategory},
    statistic::StatisticCategory,
    tag::{self, Taggable},
};
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::ScreenHandler;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{
    GameMode, Hand,
    math::{position::BlockPos, vector3::Vector3, wrap_degrees},
};
use puffkin_world::world::BlockFlags;
use uuid::Uuid;

use crate::world::World;

type SlabProperties = puffkin_data::block_properties::WhiteWoolSlabLikeProperties;

pub struct EmptyBucketItem;
pub struct FilledBucketItem;
pub struct MilkBucketItem;

impl ItemMetadata for EmptyBucketItem {
    fn ids() -> Box<[u16]> {
        [Item::BUCKET.id].into()
    }
}

impl ItemMetadata for FilledBucketItem {
    fn ids() -> Box<[u16]> {
        [
            Item::WATER_BUCKET.id,
            Item::LAVA_BUCKET.id,
            Item::POWDER_SNOW_BUCKET.id,
            Item::AXOLOTL_BUCKET.id,
            Item::COD_BUCKET.id,
            Item::SALMON_BUCKET.id,
            Item::TROPICAL_FISH_BUCKET.id,
            Item::PUFFERFISH_BUCKET.id,
            Item::TADPOLE_BUCKET.id,
            Item::SULFUR_CUBE_BUCKET.id,
        ]
        .into()
    }
}

impl ItemMetadata for MilkBucketItem {
    fn ids() -> Box<[u16]> {
        [Item::MILK_BUCKET.id].into()
    }
}

const fn get_mob_for_bucket(item: &Item) -> Option<(&'static EntityType, Sound)> {
    if item.id == Item::AXOLOTL_BUCKET.id {
        Some((&EntityType::AXOLOTL, Sound::ItemBucketEmptyAxolotl))
    } else if item.id == Item::COD_BUCKET.id {
        Some((&EntityType::COD, Sound::ItemBucketEmptyFish))
    } else if item.id == Item::SALMON_BUCKET.id {
        Some((&EntityType::SALMON, Sound::ItemBucketEmptyFish))
    } else if item.id == Item::TROPICAL_FISH_BUCKET.id {
        Some((&EntityType::TROPICAL_FISH, Sound::ItemBucketEmptyFish))
    } else if item.id == Item::PUFFERFISH_BUCKET.id {
        Some((&EntityType::PUFFERFISH, Sound::ItemBucketEmptyFish))
    } else if item.id == Item::TADPOLE_BUCKET.id {
        Some((&EntityType::TADPOLE, Sound::ItemBucketEmptyTadpole))
    } else if item.id == Item::SULFUR_CUBE_BUCKET.id {
        Some((&EntityType::SULFUR_CUBE, Sound::ItemBucketEmptySulfurCube))
    } else {
        None
    }
}

const fn get_empty_sound(item: &Item) -> Sound {
    if let Some((_, sound)) = get_mob_for_bucket(item) {
        sound
    } else if item.id == Item::LAVA_BUCKET.id {
        Sound::ItemBucketEmptyLava
    } else if item.id == Item::POWDER_SNOW_BUCKET.id {
        Sound::ItemBucketEmptyPowderSnow
    } else {
        Sound::ItemBucketEmpty
    }
}

const fn get_fill_sound(item: &Item) -> Sound {
    if item.id == Item::LAVA_BUCKET.id {
        Sound::ItemBucketFillLava
    } else if item.id == Item::POWDER_SNOW_BUCKET.id {
        Sound::ItemBucketFillPowderSnow
    } else {
        Sound::ItemBucketFill
    }
}

fn give_filled_bucket_stack(
    stack: &mut ItemStack,
    player: &Player,
    filled: ItemStack,
    limit_creative_stack_size: bool,
) {
    player.trigger_advancement(
        crate::entity::player::advancement::trigger::AdvancementTrigger::FilledBucket {
            item_id: filled.item.registry_key.to_string(),
        },
    );
    create_filled_result(stack, player, filled, limit_creative_stack_size);
}

pub(crate) fn create_filled_result(
    stack: &mut ItemStack,
    player: &Player,
    mut filled: ItemStack,
    limit_creative_stack_size: bool,
) {
    if limit_creative_stack_size && player.gamemode.load() == GameMode::Creative {
        let has_item = {
            let inv = player
                .inventory
                .main_inventory
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inv.iter().any(|s| s.are_equal(&filled))
        };
        if has_item {
            return;
        }
        if player.inventory.insert_stack_anywhere(&mut filled) {
            player.sync_inventory_to_client();
        }
    } else if stack.item_count == 1 && player.gamemode.load() != GameMode::Creative {
        *stack = filled;
    } else {
        stack.decrement_unless_creative(player.gamemode.load(), 1);
        let was_added = player.inventory.insert_stack_anywhere(&mut filled);
        if was_added {
            player.sync_inventory_to_client();
        }
        if !was_added && !filled.is_empty() {
            player
                .world()
                .drop_stack(&player.position().to_block_pos(), filled);
        }
    }
}

pub(crate) fn give_filled_mob_bucket(stack: &mut ItemStack, player: &Player, bucket: ItemStack) {
    give_filled_bucket_stack(stack, player, bucket, false);
}

pub(crate) fn fill_bucket_stack(stack: &mut ItemStack, player: &Player, item: &'static Item) {
    give_filled_bucket_stack(stack, player, ItemStack::new(1, item), true);
}

fn fill_mob_bucket_stack(
    stack: &mut ItemStack,
    player: &Player,
    item: &'static Item,
    entity: &dyn EntityBase,
) {
    let mut bucket_stack = ItemStack::new(1, item);
    if let Some(custom_name) = entity.get_entity().custom_name.load().as_ref() {
        bucket_stack.set_data_component(CustomNameImpl {
            name: custom_name.clone(),
        });
    }
    if entity.get_entity().entity_type == &EntityType::SULFUR_CUBE
        && let Some(living) = entity.get_living_entity()
    {
        let body_stack = living
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&EquipmentSlot::BODY);
        if !body_stack.is_empty() {
            bucket_stack.set_data_component(SulfurCubeContentImpl { item: body_stack });
        }
    }
    let mut nbt = NbtCompound::new();
    entity.write_nbt(&mut nbt);
    for key in [
        "id",
        "UUID",
        "Pos",
        "Motion",
        "Rotation",
        "FallDistance",
        "Dimension",
        "PortalCooldown",
    ] {
        nbt.child_tags.remove(key);
    }
    bucket_stack.set_data_component(BucketEntityDataImpl { nbt: Some(nbt) });
    give_filled_bucket_stack(stack, player, bucket_stack, true);
}

fn apply_mob_bucket_components(
    bucket_stack: &ItemStack,
    mob: &dyn EntityBase,
    player: Option<&Player>,
) {
    crate::item::items::spawn_egg::apply_entity_variant(bucket_stack, mob, player);
    if let Some(custom_name) = bucket_stack.get_data_component::<CustomNameImpl>() {
        mob.get_entity().set_custom_name(custom_name.name.clone());
    }
    if let Some(bucketable) = mob.get_mob().and_then(|mob| mob.as_bucketable()) {
        if let Some(data) = bucket_stack.get_data_component::<BucketEntityDataImpl>()
            && let Some(nbt) = &data.nbt
        {
            bucketable.load_from_bucket_tag(nbt);
        }
        bucketable.set_from_bucket(true);
        apply_sulfur_cube_content(bucket_stack, mob);
        return;
    }
    if let Some(bucket_data) = bucket_stack.get_data_component::<BucketEntityDataImpl>()
        && let Some(ref raw_nbt) = bucket_data.nbt
        && !raw_nbt.is_empty()
    {
        let mut nbt = raw_nbt.clone();
        for key in ["id", "UUID", "Pos"] {
            nbt.child_tags.remove(key);
        }
        if !nbt.is_empty() {
            let mut merged = NbtCompound::new();
            mob.write_nbt(&mut merged);
            merged.merge(&nbt);
            mob.read_nbt_non_mut(&merged);
        }
    }
    apply_sulfur_cube_content(bucket_stack, mob);
    if let Some(mob_trait) = mob.get_mob() {
        mob_trait
            .get_mob_entity()
            .persistence_required
            .store(true, Ordering::Relaxed);
    }
}

fn apply_sulfur_cube_content(bucket_stack: &ItemStack, mob: &dyn EntityBase) {
    if let Some(sulfur_content) = bucket_stack.get_data_component::<SulfurCubeContentImpl>()
        && !sulfur_content.item.is_empty()
        && let Some(living) = mob.get_living_entity()
    {
        living
            .entity_equipment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put(&EquipmentSlot::BODY, sulfur_content.item.clone());
        if let Some(sulfur_cube) = mob
            .cast_any()
            .downcast_ref::<crate::entity::mob::sulfur_cube::SulfurCubeEntity>()
        {
            sulfur_cube.detect_body_item_change();
        }
    }
}

fn give_player_bucket_item(player: &Player, hand: Hand, item: &'static Item) {
    let mut held_stack = player.inventory.get_stack_in_hand(hand);
    fill_bucket_stack(&mut held_stack, player, item);
    player.inventory.set_stack_in_hand(hand, held_stack);
}

fn resync_bucket_hand(player: &Player, hand: Hand) {
    let slot_index = match hand {
        Hand::Right => player.inventory.get_selected_slot() as usize,
        Hand::Left => PlayerInventory::OFF_HAND_SLOT,
    };
    let stack = player.inventory.get_stack_in_hand(hand);
    player.sync_hand_slot(slot_index, stack);
    // The client may have predicted a filled bucket in another slot; overwrite predictions.
    if let Ok(mut handler) = player.player_screen_handler.lock() {
        handler.sync_state();
    }
}

#[derive(Clone, Copy)]
enum FluidPickup {
    PowderSnow,
    BubbleColumn,
    Waterlogged,
    WaterSource,
    LavaSource,
}

impl FluidPickup {
    const fn item(self) -> &'static Item {
        match self {
            Self::PowderSnow => &Item::POWDER_SNOW_BUCKET,
            Self::BubbleColumn | Self::Waterlogged | Self::WaterSource => &Item::WATER_BUCKET,
            Self::LavaSource => &Item::LAVA_BUCKET,
        }
    }
}

/// Identifies a pickup target without changing the world.
fn identify_fluid_pickup(
    world: &Arc<World>,
    block_pos: BlockPos,
) -> Option<(FluidPickup, BlockStateId)> {
    let (block, state) = world.get_block_and_state_id(&block_pos);

    if block == &Block::POWDER_SNOW {
        return Some((FluidPickup::PowderSnow, state));
    }
    // Vanilla `BubbleColumnBlock.pickupBlock`.
    if block == &Block::BUBBLE_COLUMN {
        return Some((FluidPickup::BubbleColumn, state));
    }
    if block.is_waterlogged(state) {
        return Some((FluidPickup::Waterlogged, state));
    }
    if state == Block::LAVA.default_state.id {
        return Some((FluidPickup::LavaSource, state));
    }
    if state == Block::WATER.default_state.id {
        return Some((FluidPickup::WaterSource, state));
    }
    None
}

/// Removes `pickup` only if the target still has `target_state_id`; returns the bucket item.
/// The state check and the write are one conditional write, so a parallel pickup or a block
/// placed meanwhile is not overwritten.
fn remove_fluid_pickup(
    world: &Arc<World>,
    block_pos: BlockPos,
    pickup: FluidPickup,
    target_state_id: BlockStateId,
) -> Option<&'static Item> {
    let removed = match pickup {
        FluidPickup::PowderSnow => world
            .break_block_if_state(
                &block_pos,
                target_state_id,
                BlockFlags::NOTIFY_ALL | BlockFlags::SKIP_DROPS,
                None,
            )
            .is_some(),
        FluidPickup::BubbleColumn | FluidPickup::WaterSource | FluidPickup::LavaSource => world
            .set_block_state_if(
                &block_pos,
                Block::AIR.default_state.id,
                BlockFlags::NOTIFY_ALL,
                |state_id| state_id == target_state_id,
            )
            .is_some(),
        FluidPickup::Waterlogged => {
            let block = Block::from_state_id(target_state_id);
            let drained_state_id = block
                .set_waterlogged(target_state_id, false)
                .unwrap_or(target_state_id);
            world.set_block_state_if(
                &block_pos,
                drained_state_id,
                BlockFlags::NOTIFY_ALL,
                |state_id| state_id == target_state_id,
            )?;
            // SimpleWaterloggedBlock checks survival after the water is gone.
            if block.has_tag(&tag::Block::MINECRAFT_ALL_SIGNS)
                && !world.block_registry.can_place_at(
                    None,
                    Some(world),
                    world.as_ref(),
                    None,
                    block,
                    BlockState::from_id(target_state_id),
                    &block_pos,
                    None,
                    None,
                )
            {
                let _ = world.break_block_if_state(
                    &block_pos,
                    drained_state_id,
                    BlockFlags::NOTIFY_ALL,
                    None,
                );
            }
            true
        }
    };
    removed.then_some(pickup.item())
}

/// Vanilla `BucketPickup.pickupBlock` without a user.
pub(crate) fn take_fluid_at(world: &Arc<World>, block_pos: BlockPos) -> Option<&'static Item> {
    let (pickup, target_state_id) = identify_fluid_pickup(world, block_pos)?;
    // Only a creative player's bucket empties a barrier.
    if target_state_id.to_block() == &Block::BARRIER {
        return None;
    }
    remove_fluid_pickup(world, block_pos, pickup, target_state_id)
}

pub(crate) fn try_pickup_fluid_at(
    world: &Arc<World>,
    block_pos: BlockPos,
) -> Option<&'static Item> {
    let filled = take_fluid_at(world, block_pos)?;
    world.play_block_sound(get_fill_sound(filled), SoundCategory::Blocks, block_pos);
    world.emit_game_event(GameEvent::FluidPickup.name(), block_pos.to_centered_f64());
    Some(filled)
}

/// `BucketItem.content`; mob buckets hold water except the sulfur cube.
const fn bucket_content(item: &Item) -> &'static Fluid {
    match item.id {
        id if id == Item::LAVA_BUCKET.id => &Fluid::LAVA,
        id if id == Item::SULFUR_CUBE_BUCKET.id => &Fluid::EMPTY,
        id if id == Item::WATER_BUCKET.id => &Fluid::WATER,
        _ if get_mob_for_bucket(item).is_some() => &Fluid::WATER,
        _ => &Fluid::EMPTY,
    }
}

/// `BucketItem.emptyContents`: water evaporates at `pos`.
fn bucket_evaporates(item: &Item, world: &World, pos: &BlockPos) -> bool {
    bucket_content(item).has_tag(&tag::Fluid::MINECRAFT_WATER) && world.water_evaporates(pos)
}

fn play_bucket_evaporation(world: &Arc<World>, position: &Vector3<f64>) {
    world.play_sound_raw(
        Sound::BlockFireExtinguish as u16,
        SoundCategory::Blocks,
        position,
        0.5,
        2.6 + (world.random().next_f32() - world.random().next_f32()) * 0.8,
    );
}

fn can_be_replaced_by_fluid(block: &Block, state: &BlockState) -> bool {
    block.id != Block::END_PORTAL.id
        && block.id != Block::END_GATEWAY.id
        && (state.replaceable() || !state.is_solid())
}

/// Whether vanilla's block class is a `LiquidBlockContainer`.
fn is_liquid_container(block: &Block) -> bool {
    block.is_waterloggable()
        || matches!(
            block.id,
            BlockId::SEAGRASS | BlockId::TALL_SEAGRASS | BlockId::KELP | BlockId::KELP_PLANT
        )
}

/// Vanilla `LiquidBlockContainer.canPlaceLiquid` for source water.
fn can_place_water(player: Option<&Player>, block: &Block, state: &BlockState) -> bool {
    if block == &Block::BARRIER {
        return player.is_some_and(|player| player.gamemode.load() == GameMode::Creative);
    }
    if block.has_tag(&tag::Block::MINECRAFT_SLABS) {
        return SlabProperties::from_state_id(state.id).r#type != SlabType::Double;
    }
    block.is_waterloggable()
}

fn allow_player_bucket_empty(
    world: &Arc<World>,
    player: Option<&Player>,
    pos: BlockPos,
    item: &Item,
) -> bool {
    let Some(player) = player else {
        return true;
    };
    let Some(server) = world.server.upgrade() else {
        return true;
    };
    let Some(player_arc) = world.get_player_by_uuid(player.gameprofile.id) else {
        return true;
    };
    let mut event = crate::plugin::api::events::player::player_bucket::PlayerBucketEmptyEvent::new(
        world.clone(),
        player_arc,
        pos,
        item.registry_key.to_string(),
    );
    event = server.plugin_manager.fire_blocking(&server, event);
    !event.cancelled
}

fn try_place_powder_snow(
    world: &Arc<World>,
    item: &Item,
    pos: BlockPos,
    direction: BlockDirection,
    player: Option<&Player>,
) -> Option<BlockPos> {
    let state = world.get_block_state(&pos);
    let target_pos = if state.replaceable() {
        pos
    } else {
        pos.offset(direction.to_offset())
    };
    let target_state = world.get_block_state(&target_pos);
    if !target_state.is_air() && !target_state.is_liquid() && !target_state.replaceable() {
        return None;
    }
    if !allow_player_bucket_empty(world, player, target_pos, item) {
        return None;
    }
    let target_state = world.get_block_state(&target_pos);
    if !target_state.is_air() && !target_state.is_liquid() && !target_state.replaceable() {
        return None;
    }
    if !target_state.is_air() && !target_state.is_liquid() {
        world.break_block(&target_pos, None, BlockFlags::NOTIFY_ALL);
    }
    world.set_block_state(
        &target_pos,
        Block::POWDER_SNOW.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.play_sound(
        Sound::ItemBucketEmptyPowderSnow,
        SoundCategory::Blocks,
        &target_pos.to_f64(),
    );
    world.emit_game_event(GameEvent::FluidPlace.name(), target_pos.to_f64());
    Some(target_pos)
}

fn try_place_liquid(
    world: &Arc<World>,
    item: &Item,
    pos: BlockPos,
    direction: BlockDirection,
    is_sneaking: bool,
    player: Option<&Player>,
) -> Option<BlockPos> {
    if item.id == Item::SULFUR_CUBE_BUCKET.id {
        let place_pos = pos.offset(direction.to_offset());
        return allow_player_bucket_empty(world, player, place_pos, item).then_some(place_pos);
    }
    if item.id == Item::POWDER_SNOW_BUCKET.id {
        return try_place_powder_snow(world, item, pos, direction, player);
    }

    let is_water = *bucket_content(item) == Fluid::WATER;
    let accepts_content = |pos: &BlockPos| {
        let (block, state) = world.get_block_and_state(pos);
        can_be_replaced_by_fluid(block, state)
            || (is_water && can_place_water(player, block, state))
    };
    let fits_clicked = is_water
        && !is_sneaking
        && is_liquid_container(world.get_block(&pos))
        && accepts_content(&pos);
    let place_pos = if fits_clicked {
        pos
    } else {
        pos.offset(direction.to_offset())
    };

    if !accepts_content(&place_pos)
        || !allow_player_bucket_empty(world, player, place_pos, item)
        || !accepts_content(&place_pos)
    {
        return None;
    }
    let (target_block, target_state) = world.get_block_and_state(&place_pos);

    if bucket_evaporates(item, world, &place_pos) {
        play_bucket_evaporation(world, &place_pos.to_f64());
        return Some(place_pos);
    }

    // Seagrass, kelp and blocks that already hold water use up the bucket without a change.
    if is_water && is_liquid_container(target_block) {
        place_source_water(world, &place_pos, target_state);
        return Some(place_pos);
    }

    if !target_state.is_air() && !target_state.is_liquid() {
        world.break_block(&place_pos, None, BlockFlags::NOTIFY_ALL);
    }
    world.set_block_state(
        &place_pos,
        if item.id == Item::LAVA_BUCKET.id {
            Block::LAVA.default_state.id
        } else {
            Block::WATER.default_state.id
        },
        BlockFlags::NOTIFY_ALL,
    );
    Some(place_pos)
}

fn finish_empty_filled_bucket(
    world: &Arc<World>,
    bucket_stack: &ItemStack,
    place_pos: BlockPos,
    player: Option<&Player>,
) {
    let item = bucket_stack.item;
    let evaporated = bucket_evaporates(item, world, &place_pos);
    if item.id == Item::SULFUR_CUBE_BUCKET.id {
        world.play_sound(
            get_empty_sound(item),
            SoundCategory::Neutral,
            &place_pos.to_f64(),
        );
    } else if item.id != Item::POWDER_SNOW_BUCKET.id && !evaporated {
        let sound_category = if get_mob_for_bucket(item).is_some() {
            SoundCategory::Neutral
        } else {
            SoundCategory::Blocks
        };

        world.play_sound(get_empty_sound(item), sound_category, &place_pos.to_f64());
        world.emit_game_event(GameEvent::FluidPlace.name(), place_pos.to_f64());
    } else if get_mob_for_bucket(item).is_some() && evaporated {
        world.play_sound(
            get_empty_sound(item),
            SoundCategory::Neutral,
            &place_pos.to_f64(),
        );
    }

    if let Some((entity_type, _)) = get_mob_for_bucket(item) {
        let spawn_coord = Vector3::new(
            f64::from(place_pos.0.x) + 0.5,
            f64::from(place_pos.0.y),
            f64::from(place_pos.0.z) + 0.5,
        );
        let mob = from_type(entity_type, spawn_coord, world, Uuid::new_v4());
        let yaw = wrap_degrees(world.random().next_f32() * 360.0);
        mob.get_entity().set_rotation(yaw, 0.0);
        if mob.get_mob().and_then(|mob| mob.as_bucketable()).is_some() {
            crate::entity::mob::spawn::finalize_spawn(
                &mob,
                world,
                crate::entity::mob::spawn::EntitySpawnReason::Bucket,
                None,
            );
            apply_mob_bucket_components(bucket_stack, mob.as_ref(), player);
            let player_arc = player.and_then(|p| world.get_player_by_uuid(p.gameprofile.id));
            if world.spawn_creature(
                mob.clone(),
                crate::plugin::api::events::entity::creature_spawn::CreatureSpawnReason::Bucket,
                player_arc,
            ) && let Some(fish) = mob.get_mob().and_then(|mob| mob.as_fish())
            {
                fish.play_ambient_sound();
            }
        } else {
            apply_mob_bucket_components(bucket_stack, mob.as_ref(), player);
            world.spawn_entity(mob);
        }
        world.emit_game_event(GameEvent::EntityPlace.name(), place_pos.to_f64());
    }
}

pub(crate) fn dispense_filled_bucket_at(
    world: &Arc<World>,
    dispenser_pos: BlockPos,
    direction: BlockDirection,
    bucket_stack: &ItemStack,
) -> bool {
    let Some(place_pos) = try_place_liquid(
        world,
        bucket_stack.item,
        dispenser_pos,
        direction,
        false,
        None,
    ) else {
        return false;
    };
    finish_empty_filled_bucket(world, bucket_stack, place_pos, None);
    true
}

impl ItemBehaviour for EmptyBucketItem {
    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_rotation(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
    ) -> BlockActionResult {
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let world = player.world();
        let (start_pos, end_pos) = self.get_start_and_end_pos_with_rotation(player, yaw, pitch);

        let hit = world.clip(&puffkin_world::clip::ClipContext::new(
            start_pos,
            end_pos,
            puffkin_world::clip::ClipBlock::Outline,
            puffkin_world::clip::ClipFluid::SourceOnly,
        ));
        if hit.is_miss {
            return BlockActionResult::Pass;
        }

        let block_pos = hit.block_pos;
        let Some((pickup, target_state_id)) = identify_fluid_pickup(&world, block_pos) else {
            return BlockActionResult::Fail;
        };
        if world.is_in_spawn_protection(player, &block_pos) {
            player.sync_block_state(&world, block_pos);
            resync_bucket_hand(player, hand);
            return BlockActionResult::Fail;
        }
        let filled_item = pickup.item();

        if let Some(server) = world.server.upgrade()
            && let Some(player_arc) = world.get_player_by_uuid(player.gameprofile.id)
        {
            let mut event =
                crate::plugin::api::events::player::player_bucket::PlayerBucketFillEvent::new(
                    world.clone(),
                    player_arc,
                    block_pos,
                    filled_item.registry_key.to_string(),
                );
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled || !Arc::ptr_eq(&player.world(), &world) {
                resync_bucket_hand(player, hand);
                return BlockActionResult::Fail;
            }
        }

        let Some(filled_item) = remove_fluid_pickup(&world, block_pos, pickup, target_state_id)
        else {
            resync_bucket_hand(player, hand);
            return BlockActionResult::Fail;
        };

        world.play_sound(
            get_fill_sound(filled_item),
            SoundCategory::Blocks,
            &block_pos.to_f64(),
        );
        world.emit_game_event(GameEvent::FluidPickup.name(), block_pos.to_f64());
        player.increment_stat(StatisticCategory::Used, i32::from(item.id), 1);

        give_player_bucket_item(player, hand, filled_item);
        BlockActionResult::Success
    }

    fn use_on_entity(
        &self,
        item: &mut ItemStack,
        player: &Player,
        entity: Arc<dyn EntityBase>,
    ) -> bool {
        let ent = entity.get_entity();
        let entity_type = ent.entity_type;
        if entity_type == &EntityType::SULFUR_CUBE && ent.age.load(Ordering::Relaxed) >= 0 {
            let world = ent.world.load();
            world.play_sound(
                Sound::ItemBucketFillSulfurCube,
                SoundCategory::Neutral,
                &ent.pos.load(),
            );
            fill_mob_bucket_stack(item, player, &Item::SULFUR_CUBE_BUCKET, entity.as_ref());
            ent.remove();
            true
        } else {
            false
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl ItemBehaviour for FilledBucketItem {
    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_rotation(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
    ) -> BlockActionResult {
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let world = player.world();
        let (start_pos, end_pos) = self.get_start_and_end_pos_with_rotation(player, yaw, pitch);
        let hit = world.clip(&puffkin_world::clip::ClipContext::new(
            start_pos,
            end_pos,
            puffkin_world::clip::ClipBlock::Outline,
            puffkin_world::clip::ClipFluid::None,
        ));
        if hit.is_miss {
            return BlockActionResult::Pass;
        }

        let pos = hit.block_pos;
        if world.is_in_spawn_protection(player, &pos) {
            resync_bucket_hand(player, hand);
            return BlockActionResult::Fail;
        }
        let direction = hit.direction;
        let is_sneaking = player.get_entity().is_sneaking();

        let Some(place_pos) =
            try_place_liquid(&world, item, pos, direction, is_sneaking, Some(player))
        else {
            // The client may already show the empty bucket.
            resync_bucket_hand(player, hand);
            return BlockActionResult::Fail;
        };

        let bucket_stack = player.inventory.get_stack_in_hand(hand);
        finish_empty_filled_bucket(&world, &bucket_stack, place_pos, Some(player));

        player.increment_stat(StatisticCategory::Used, i32::from(item.id), 1);

        if player.gamemode.load() != GameMode::Creative {
            let mut updated_stack = bucket_stack;
            give_filled_bucket_stack(
                &mut updated_stack,
                player,
                ItemStack::new(1, &Item::BUCKET),
                false,
            );
            player.inventory.set_stack_in_hand(hand, updated_stack);
        }
        BlockActionResult::Success
    }

    fn use_on_entity(
        &self,
        item: &mut ItemStack,
        player: &Player,
        entity: Arc<dyn EntityBase>,
    ) -> bool {
        if entity
            .get_mob()
            .and_then(|mob| mob.as_bucketable())
            .is_some()
        {
            return false;
        }
        if item.item.id == Item::WATER_BUCKET.id {
            let entity_type = entity.get_entity().entity_type;
            let result_item = (entity_type == &EntityType::AXOLOTL)
                .then_some((&Item::AXOLOTL_BUCKET, Sound::ItemBucketFillAxolotl));

            if let Some((mob_bucket, sound)) = result_item {
                let ent = entity.get_entity();
                let world = ent.world.load();
                world.play_sound(sound, SoundCategory::Neutral, &ent.pos.load());
                fill_mob_bucket_stack(item, player, mob_bucket, entity.as_ref());
                ent.remove();
                return true;
            }
        }
        false
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl ItemBehaviour for MilkBucketItem {
    fn normal_use(&self, _item: &Item, _player: &Player) -> BlockActionResult {
        // Drinking is handled by the consumable flow in the server (active hand + consumption tick).
        BlockActionResult::Pass
    }

    fn get_use_duration(&self) -> i32 {
        32
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::ai::test_support;
    use puffkin_data::dimension::Dimension;
    use puffkin_world::chunk::ChunkData;

    #[tokio::test]
    async fn water_buckets_treat_containers_like_vanilla() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(5, 64, 5);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
        let mut double = SlabProperties::default(&Block::OAK_SLAB);
        double.r#type = SlabType::Double;
        let double = double.to_state_id(&Block::OAK_SLAB);
        let seagrass = Block::SEAGRASS.default_state.id;
        world.set_block_state(
            &pos.down(),
            Block::SAND.default_state.id,
            BlockFlags::empty(),
        );
        for (clicked, sneaking, expected) in [
            (seagrass, false, pos),
            (seagrass, true, pos.up()),
            (double, false, pos.up()),
        ] {
            world.set_block_state(&pos.up(), BlockStateId::AIR, BlockFlags::empty());
            world.set_block_state(&pos, clicked, BlockFlags::empty());
            let placed = try_place_liquid(
                &world,
                &Item::COD_BUCKET,
                pos,
                BlockDirection::Up,
                sneaking,
                None,
            );
            assert_eq!(placed, Some(expected));
            assert_eq!(world.get_block_state_id(&pos), clicked);
        }
        Ok(())
    }

    #[tokio::test]
    async fn sign_bucket_pickup_rechecks_support() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let pos = BlockPos::new(5, 64, 5);
        world
            .level
            .loaded_chunks
            .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
        for (sign, support) in [
            (&Block::OAK_SIGN, pos.down()),
            (&Block::BIRCH_WALL_SIGN, pos.add(0, 0, 1)),
            (&Block::POPLAR_HANGING_SIGN, pos.up()),
            (&Block::WARPED_WALL_HANGING_SIGN, pos.add(1, 0, 0)),
        ] {
            world.set_block_state(&support, Block::STONE.default_state.id, BlockFlags::empty());
            world.set_block_state(&pos, sign.default_state.id, BlockFlags::empty());
            let fill = || {
                try_place_liquid(
                    &world,
                    &Item::WATER_BUCKET,
                    pos,
                    BlockDirection::Up,
                    false,
                    None,
                )
            };
            assert_eq!(fill(), Some(pos));
            assert!(world.get_block_state_id(&pos).is_waterlogged());
            assert_eq!(try_pickup_fluid_at(&world, pos), Some(&Item::WATER_BUCKET));
            assert_eq!(world.get_block_state_id(&pos), sign.default_state.id);
            assert_eq!(fill(), Some(pos));
            // Suppress shape updates so pickup sees an unsupported sign.
            world.set_block_state(
                &support,
                Block::AIR.default_state.id,
                BlockFlags::UPDATE_KNOWN_SHAPE,
            );
            assert!(world.get_block_state_id(&pos).is_waterlogged());
            assert_eq!(try_pickup_fluid_at(&world, pos), Some(&Item::WATER_BUCKET));
            if sign == &Block::WARPED_WALL_HANGING_SIGN {
                assert_eq!(world.get_block_state_id(&pos), sign.default_state.id);
            } else {
                assert!(world.get_block_state(&pos).is_air(), "{}", sign.name);
            }
        }
        let edge = BlockPos::new(5, 64, 15);
        let wall = &Block::OAK_WALL_SIGN;
        let wet = wall
            .set_waterlogged(wall.default_state.id, true)
            .ok_or("missing waterlogged state")?;
        world.set_block_state(&edge, wet, BlockFlags::UPDATE_KNOWN_SHAPE);
        assert!(!world.is_loaded(&edge.add(0, 0, 1)));
        assert_eq!(try_pickup_fluid_at(&world, edge), Some(&Item::WATER_BUCKET));
        assert_eq!(world.get_block_state_id(&edge), wall.default_state.id);
        Ok(())
    }
}
