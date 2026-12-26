//! Single blocks, which builder tools and capabilities such as replace mode place.

use std::sync::Arc;

use puffkin_core::{
    block::placement::{apply_item_block_entity_data, can_replace_with_other_block},
    net::ClientPlatform,
    plugin::{
        block::{block_multi_place::BlockMultiPlaceEvent, block_place::BlockPlaceEvent},
        player::player_interact_event::{InteractAction, PlayerInteractEvent},
    },
    world::World,
};
use puffkin_data::{BlockDirection, BlockStateId, Property};
use puffkin_protocol::ser::{NetworkReadExt, ReadingError};
use puffkin_util::{Hand, math::position::BlockPos, version::JavaMinecraftVersion};
use puffkin_world::world::BlockFlags;
use rustc_hash::FxHashSet;
use tracing::info;

use crate::{
    context::Context,
    permission::Permission,
    protocol::Protocol,
    wire::{ClientBlocks, read_list},
};

/// `SetBlockPacketListener.REASON_REPLACEMODE` and `REASON_ANGEL`, which don't click a block.
const REASON_REPLACE_MODE: i32 = 1;
const REASON_ANGEL: i32 = 128;

/// Changes of more blocks are logged.
const LARGE_CHANGE: usize = 64;

/// Vanilla `UPDATE_CLIENTS | UPDATE_KNOWN_SHAPE`.
const KEEP_NEIGHBOURS: BlockFlags =
    BlockFlags::NOTIFY_LISTENERS.union(BlockFlags::UPDATE_KNOWN_SHAPE);

/// Only the block itself changes and clients see it.
pub const WITHOUT_UPDATES: BlockFlags = KEEP_NEIGHBOURS
    .union(BlockFlags::SKIP_DROPS)
    .union(BlockFlags::SKIP_REDSTONE_WIRE_STATE_REPLACEMENT)
    .union(BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK)
    .union(BlockFlags::SKIP_BLOCK_ADDED_CALLBACK);

/// The block the player clicked on.
#[derive(Debug, PartialEq, Eq)]
struct Click {
    position: BlockPos,
    face: BlockDirection,
    hand: Hand,
    breaking: bool,
}

type Blocks = Vec<(BlockPos, BlockStateId)>;

/// `SetBlockPacketListener`.
struct Placement {
    /// `None` stands for blocks that can't be placed.
    blocks: Vec<(BlockPos, Option<BlockStateId>)>,
    update_neighbours: bool,
    keep: Vec<BlockPos>,
    reason: i32,
    click: Click,
    sequence: i32,
}

fn read_position(reader: &mut &[u8]) -> Result<BlockPos, ReadingError> {
    reader.get_i64_be().map(BlockPos::from_i64)
}

impl Placement {
    fn read(reader: &mut &[u8], ids: &ClientBlocks, limit: usize) -> Result<Self, ReadingError> {
        let read_block =
            |reader: &mut &[u8]| Ok((read_position(reader)?, ids.state(reader.get_var_int()?.0)?));
        if ids.protocol() == Protocol::V5 {
            // One block, without what was clicked.
            let (position, state) = read_block(reader)?;
            return Ok(Self {
                blocks: vec![(position, state)],
                update_neighbours: reader.get_bool()?,
                keep: Vec::new(),
                reason: 0,
                click: Click {
                    position,
                    face: BlockDirection::Up,
                    hand: Hand::Right,
                    breaking: state.is_some_and(|state| state.to_state().is_air()),
                },
                sequence: reader.get_i32_be()?,
            });
        }
        let blocks = read_list(reader, limit, read_block)?;
        let update_neighbours = reader.get_bool()?;
        let keep = if update_neighbours && ids.protocol() >= Protocol::V9 {
            read_list(reader, limit, read_position)?
        } else {
            Vec::new()
        };
        let reason = reader.get_var_int()?.0;
        let breaking = reader.get_bool()?;
        let position = read_position(reader)?;
        let face = reader.get_u8()?;
        for _ in 0..3 {
            reader.get_f32_be()?; // Where exactly the block was hit
        }
        reader.get_bool()?; // Whether the player is inside of the block
        if ids.version() >= JavaMinecraftVersion::V_1_21_2 {
            reader.get_bool()?; // Whether the world border was hit
        }
        let hand = if reader.get_var_int()?.0 == 0 {
            Hand::Right
        } else {
            Hand::Left
        };
        Ok(Self {
            blocks,
            update_neighbours,
            keep,
            reason,
            click: Click {
                position,
                face: BlockDirection::from_index(face % 6).unwrap_or(BlockDirection::Up),
                hand,
                breaking,
            },
            sequence: reader.get_var_int()?.0,
        })
    }
}

pub fn set_blocks(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let Some(ids) = context.blocks() else {
        return Ok(());
    };
    let Placement {
        blocks,
        update_neighbours,
        keep,
        reason,
        click,
        sequence,
    } = Placement::read(reader, &ids, context.list_limit())?;

    // Also without permission: the client then takes back what it placed.
    if sequence >= 0
        && let ClientPlatform::Java(client) = context.player.client.as_ref()
    {
        client.update_sequence(sequence);
    }
    let world = context.player.world();
    if !context.may(Permission::BuildPlace) || !context.may_modify(&world, world.world_key()) {
        return Ok(());
    }
    if context.axiom.config.log_large_changes && blocks.len() > LARGE_CHANGE {
        info!(
            "{} modified {} individual blocks with Axiom",
            context.player.gameprofile.name,
            blocks.len()
        );
    }
    let blocks: Blocks = blocks
        .into_iter()
        .filter_map(|(position, state)| Some((position, state?)))
        .filter(|(position, _)| world.level.is_chunk_loaded(&position.chunk_position()))
        .collect();
    if reason & (REASON_REPLACE_MODE | REASON_ANGEL) == 0
        && !ask_plugins(context, &world, &blocks, &click)
    {
        return Ok(());
    }
    let placed = click.placed_position(&world, &blocks);
    if update_neighbours {
        place_with_updates(&world, &blocks, &keep.into_iter().collect());
    } else {
        for (position, state) in &blocks {
            world.set_block_state(position, *state, WITHOUT_UPDATES);
        }
    }
    if let Some((position, state)) = placed {
        finish_placement(context, &world, &click, position, state);
    }
    Ok(())
}

/// Fires the events of a usual click. Returns false if a plugin doesn't want it.
fn ask_plugins(context: Context, world: &Arc<World>, blocks: &Blocks, click: &Click) -> bool {
    let events = &context.server.plugin_manager;
    let clicked = world.get_block(&click.position);
    let action = if click.breaking {
        InteractAction::LeftClickBlock
    } else {
        InteractAction::RightClickBlock
    };
    let event = PlayerInteractEvent::new(
        context.player,
        action,
        clicked,
        Some(click.position),
        Some(click.face),
        click.hand,
    );
    if events.fire_blocking(context.server, event).cancelled {
        return false;
    }
    if click.breaking {
        return true;
    }
    let placed: Blocks = blocks
        .iter()
        .copied()
        .filter(|(position, _)| {
            let (block, state) = world.get_block_and_state(position);
            can_replace_with_other_block(block, state)
        })
        .collect();
    match placed[..] {
        [] => true,
        [(position, state)] => {
            let event = BlockPlaceEvent::new(
                context.player.clone(),
                state.to_block(),
                clicked,
                position,
                true,
            );
            !events.fire_blocking(context.server, event).cancelled
        }
        _ => {
            let event = BlockMultiPlaceEvent::new(context.player.clone(), world.clone(), placed);
            !events.fire_blocking(context.server, event).cancelled
        }
    }
}

/// Places blocks without touching the ones at `keep`.
fn place_with_updates(world: &Arc<World>, blocks: &Blocks, keep: &FxHashSet<BlockPos>) {
    let mut kept = Vec::new();
    for (position, state) in blocks {
        // This also leaves out the other neighbours, which is rare enough not to matter.
        let has_kept_neighbour = !keep.is_empty()
            && BlockDirection::all()
                .iter()
                .any(|direction| keep.contains(&position.offset(direction.to_offset())));
        if keep.contains(position) {
            kept.push((position, *state));
            if has_kept_neighbour {
                continue;
            }
        }
        let flags = if has_kept_neighbour {
            KEEP_NEIGHBOURS
        } else {
            BlockFlags::NOTIFY_ALL
        };
        world.set_block_state(position, *state, flags);
    }
    for (position, state) in kept {
        world.set_block_state(position, state, WITHOUT_UPDATES);
    }
}

impl Click {
    /// The block that the held item placed. Vanilla `BlockPlaceContext.getClickedPos`.
    fn placed_position(&self, world: &World, blocks: &Blocks) -> Option<(BlockPos, BlockStateId)> {
        if self.breaking {
            return None;
        }
        let find = |wanted: BlockPos| blocks.iter().find(|(position, _)| *position == wanted);
        let (block, state) = world.get_block_and_state(&self.position);
        let next = self.position.offset(self.face.to_offset());
        let placed = if can_replace_with_other_block(block, state) {
            find(self.position)
        } else {
            // Blocks such as slabs are placed into the block that was clicked.
            find(next).or_else(|| find(self.position))
        };
        placed.copied()
    }
}

/// What a held item adds to the block it placed.
fn finish_placement(
    context: Context,
    world: &Arc<World>,
    click: &Click,
    position: BlockPos,
    wanted: BlockStateId,
) {
    let state = world.get_block_state_id(&position);
    let block = state.to_block();
    if state.to_state().is_air() || block != wanted.to_block() {
        return;
    }
    let player = context.player;
    let stack = player.inventory().get_stack_in_hand(click.hand);
    apply_item_block_entity_data(world, player, block, &position, &stack);
    // Their other half is part of the edit.
    if !has_second_half(state) {
        world
            .block_registry
            .player_placed(world, block, state, &position, click.face, player);
    }
}

/// Vanilla `BedBlock`, `DoorBlock` and `DoublePlantBlock`.
fn has_second_half(state: BlockStateId) -> bool {
    state
        .to_block()
        .properties(state)
        .is_some_and(|properties| {
            properties.to_props().iter().any(|property| {
                matches!(property, Property::DoubleBlockHalf(_) | Property::Part(_))
            })
        })
}
