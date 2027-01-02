//! Chest rules that containers and entities share with the blocks.

use crate::block::entities::chest::ChestBlockEntity;
use crate::block::entities::{BlockEntity, can_unlock};
use crate::entity::EntityBase;
use crate::entity::mob::Mob;
use crate::entity::passive::tamable::TamableAnimal;
use crate::entity::player::Player;
use crate::plugin::api::events::world::loot_generate::LootGenerateEvent;
use crate::world::World;
use crate::world::loot::{ContainerLoot, LootContextParameters, generate_container_loot};
use puffkin_data::Block;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::{ChestLikeProperties, ChestType, HorizontalFacing};
use puffkin_data::entity::EntityType;
use puffkin_data::sound::Sound;
use puffkin_data::tag::{self, Taggable};
use puffkin_inventory::Inventory;
use puffkin_inventory::double::DoubleInventory;
use puffkin_util::GameMode;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use std::cell::RefCell;
use std::sync::Arc;

/// Direction to the other half of a double chest, `None` for a single chest.
#[must_use]
pub const fn connected_direction(props: ChestLikeProperties) -> Option<HorizontalFacing> {
    match props.r#type {
        ChestType::Single => None,
        ChestType::Left => Some(props.facing.rotate_clockwise()),
        ChestType::Right => Some(props.facing.rotate_counter_clockwise()),
    }
}

/// Vanilla `DoubleBlockCombiner.combineWithNeigbour`: the other half counts only while it is the
/// same block, faces the same way and is the opposite half.
pub fn connected_half(
    world: &World,
    block: &Block,
    position: &BlockPos,
    props: ChestLikeProperties,
) -> Option<BlockPos> {
    let direction = connected_direction(props)?;
    get_chest_properties_if_can_connect(
        world,
        block,
        position,
        props.facing,
        direction,
        props.r#type.opposite(),
    )?;
    Some(position.offset(direction.to_offset()))
}

/// `position`, together with the other half if a double chest is there, in the order of vanilla's
/// `CompoundContainer`.
pub fn halves(
    world: &World,
    block: &Block,
    position: &BlockPos,
    state_id: BlockStateId,
) -> Vec<BlockPos> {
    if !block.works_like(&Block::CHEST)
        && !block.works_like(&Block::TRAPPED_CHEST)
        && !block.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS)
    {
        return vec![*position];
    }
    let props = ChestLikeProperties::from_state_id(state_id);
    match connected_half(world, block, position, props) {
        Some(other) if props.r#type == ChestType::Right => vec![*position, other],
        Some(other) => vec![other, *position],
        None => vec![*position],
    }
}

/// Vanilla `CompoundContainer` order: the `RIGHT` half comes first.
pub fn combine_halves(
    chest_type: ChestType,
    this: Arc<dyn Inventory>,
    other: Arc<dyn Inventory>,
) -> Arc<dyn Inventory> {
    if chest_type == ChestType::Right {
        DoubleInventory::new(this, other)
    } else {
        DoubleInventory::new(other, this)
    }
}

thread_local! {
    /// Chests (world address, position) whose `LootGenerateEvent` is being handled on this thread.
    static LOOT_EVENT_DISPATCH: RefCell<Vec<(usize, BlockPos)>> = const { RefCell::new(Vec::new()) };
}

/// Keeps a chest in [`LOOT_EVENT_DISPATCH`] while its event fires, also if a handler panics.
struct LootEventDispatch;

impl LootEventDispatch {
    fn enter(chest: (usize, BlockPos)) -> Self {
        LOOT_EVENT_DISPATCH.with_borrow_mut(|chests| chests.push(chest));
        Self
    }
}

impl Drop for LootEventDispatch {
    fn drop(&mut self) {
        LOOT_EVENT_DISPATCH.with_borrow_mut(Vec::pop);
    }
}

/// Vanilla `RandomizableContainer.unpackLootTable`: fills the chest from its pending loot table once.
pub fn unpack_loot_table(world: &World, entity: &dyn BlockEntity, player: Option<&Player>) {
    // Fired before the loot lock -> a handler reading this chest would unpack it again.
    // A cancel still clears the key, the chest just stays empty.
    // TODO let `LootGenerateEvent` carry the container, context and generated items so a plugin can edit the loot.
    // TODO concurrent first unpacks on different threads each fire the event, only the one that takes the
    // key decides. One event per unpack needs an "unpacking" loot state that other threads wait on.
    let chest = (std::ptr::from_ref(world) as usize, entity.get_position());
    // A handler reading this chest lands here again: it stays packed, the outer call decides.
    if LOOT_EVENT_DISPATCH.with_borrow(|chests| chests.contains(&chest)) {
        return;
    }
    let cancelled_key = entity.loot_table_key().filter(|key| {
        let _dispatch = LootEventDispatch::enter(chest);
        world.cancelled_by_plugin(|| LootGenerateEvent::new(key.clone()))
    });
    let mut unpacked = None;
    entity.unpack_loot_table_with(&mut |loot_key, seed| {
        // The cancel only covers the key the event saw.
        let loot = if cancelled_key.as_deref() == Some(loot_key.as_str()) {
            ContainerLoot::empty()
        } else {
            generate_chest_loot(world, entity, player, &loot_key, seed)
        };
        unpacked = Some(loot_key);
        loot
    });
    // Outside the loot lock: advancement handlers must not run while it is held.
    // TODO vanilla `CriteriaTriggers.GENERATE_LOOT` runs before `setLootTable(null)` and `LootTable.fill`.
    if let (Some(player), Some(loot_key)) = (player, unpacked) {
        player.trigger_advancement(
            crate::entity::player::advancement::trigger::AdvancementTrigger::PlayerGeneratesContainerLoot {
                loot_table_id: loot_key,
            },
        );
    }
}

/// Vanilla `RandomizableContainerBlockEntity.createMenu`: fills the container for a player that may
/// open it. Returns whether loot is still pending, which keeps the container shut for spectators.
pub fn unpack_loot_table_for_menu(
    world: &World,
    entity: &dyn BlockEntity,
    player: &Player,
) -> bool {
    let unlocked = entity
        .get_lock()
        .is_none_or(|lock| can_unlock(&lock, player.inventory.held_item()));
    if player.gamemode.load() != GameMode::Spectator && unlocked {
        unpack_loot_table(world, entity, Some(player));
    }
    entity.has_loot_table()
}

pub fn generate_chest_loot(
    world: &World,
    entity: &dyn BlockEntity,
    player: Option<&Player>,
    loot_key: &str,
    seed: i64,
) -> ContainerLoot {
    // Vanilla resolves an unknown key to `LootTable.EMPTY`: the key is cleared, nothing is placed.
    let Some(table) = world.get_loot_table(loot_key) else {
        return ContainerLoot::empty();
    };
    let params = LootContextParameters {
        world: Some(world),
        // Vanilla `ORIGIN` is `Vec3.atCenterOf` of the half being unpacked.
        position: Some(entity.get_position().to_centered_f64()),
        this_entity: player.map(|player| player as &dyn EntityBase),
        luck: player.map_or(0.0, |player| {
            player
                .living_entity
                .get_attribute_value(&puffkin_data::attributes::Attributes::LUCK) as f32
        }),
        ..Default::default()
    };
    generate_container_loot(&table, seed, &params)
}

/// Vanilla `ChestBlock.getContainer` with `ignoreBeingBlocked = true`: a double chest is one container.
///
/// Vanilla unpacks a half on its first slot access. every caller reads slots right away, so both
/// halves unpack here.
pub fn chest_container(
    world: &World,
    block: &Block,
    position: &BlockPos,
    state_id: BlockStateId,
    entity: &Arc<dyn BlockEntity>,
) -> Option<Arc<dyn Inventory>> {
    unpack_loot_table(world, entity.as_ref(), None);
    let this = entity.clone().get_container()?;
    let props = ChestLikeProperties::from_state_id(state_id);
    let other = connected_half(world, block, position, props)
        .and_then(|other_pos| world.get_block_entity(&other_pos))
        .and_then(|other| {
            unpack_loot_table(world, other.as_ref(), None);
            other.get_container()
        });
    Some(match other {
        Some(other) => combine_halves(props.r#type, this, other),
        None => this,
    })
}

#[must_use]
pub fn get_hinge_sound(block: &Block, open: bool) -> Sound {
    let (open_sound, close_sound) = if block.works_like(&Block::WEATHERED_COPPER_CHEST)
        || block.works_like(&Block::WAXED_WEATHERED_COPPER_CHEST)
    {
        (
            Sound::BlockCopperChestWeatheredOpen,
            Sound::BlockCopperChestWeatheredClose,
        )
    } else if block.works_like(&Block::OXIDIZED_COPPER_CHEST)
        || block.works_like(&Block::WAXED_OXIDIZED_COPPER_CHEST)
    {
        (
            Sound::BlockCopperChestOxidizedOpen,
            Sound::BlockCopperChestOxidizedClose,
        )
    } else {
        (Sound::BlockCopperChestOpen, Sound::BlockCopperChestClose)
    };

    if open { open_sound } else { close_sound }
}

/// Copper chests connect to copper chests of any age or wax.
#[must_use]
pub fn chest_can_connect_to(block: &Block, neighbor: &Block) -> bool {
    neighbor == block
        || (block.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS)
            && neighbor.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS))
}

pub fn get_chest_properties_if_can_connect(
    world: &World,
    block: &Block,
    block_pos: &BlockPos,
    facing: HorizontalFacing,
    direction: HorizontalFacing,
    wanted_type: ChestType,
) -> Option<ChestLikeProperties> {
    let (neighbor_block, neighbor_block_state) =
        world.get_block_and_state_id(&block_pos.offset(direction.to_offset()));

    if !chest_can_connect_to(block, neighbor_block) {
        return None;
    }

    let neighbor_props = ChestLikeProperties::from_state_id(neighbor_block_state);
    if neighbor_props.facing == facing && neighbor_props.r#type == wanted_type {
        return Some(neighbor_props);
    }

    None
}

/// Chests open below the blocks in this tag, no matter how solid they are. It is empty, unless a data pack fills it.
///
/// A plugin that shows something open or moving in place of a solid block, such as a barrier, can have such a block on
/// top of a chest.
pub const OPENS_BELOW: &str = "puffkin:chests_open_below";

#[must_use]
pub fn is_chest_blocked(world: &World, block_pos: &BlockPos) -> bool {
    has_block_on_top(world, block_pos) || is_cat_sitting_on_chest(world, block_pos)
}

pub fn is_chest_open(block_entity: &dyn BlockEntity) -> bool {
    if let Some(chest) = block_entity.as_any().downcast_ref::<ChestBlockEntity>() {
        return chest.get_viewer_count() > 0;
    }
    if let Some(trapped) = block_entity
        .as_any()
        .downcast_ref::<crate::block::entities::trapped_chest::TrappedChestBlockEntity>(
    ) {
        return trapped.get_viewer_count() > 0;
    }
    false
}

pub fn has_block_on_top(world: &World, block_pos: &BlockPos) -> bool {
    let (above, above_state) = world.get_block_and_state(&block_pos.up());
    above_state.is_solid_block() && above.is_tagged_with(OPENS_BELOW) != Some(true)
}

pub fn is_cat_sitting_on_chest(world: &World, block_pos: &BlockPos) -> bool {
    let search_box = BoundingBox::from_block(&block_pos.up());
    world.get_entities_at_box(&search_box).iter().any(|entity| {
        entity.get_entity().entity_type == &EntityType::CAT
            && entity
                .get_mob()
                .and_then(Mob::as_tamable)
                .is_some_and(TamableAnimal::is_in_sitting_pose)
    })
}

pub trait ChestTypeExt {
    #[must_use]
    fn opposite(&self) -> ChestType;
}

impl ChestTypeExt for ChestType {
    fn opposite(&self) -> Self {
        match self {
            Self::Single => Self::Single,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}
