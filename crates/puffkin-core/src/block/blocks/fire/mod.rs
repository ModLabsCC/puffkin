use std::sync::Arc;

use puffkin_data::block_properties::HorizontalAxis;
use puffkin_data::dimension::Dimension;
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockDirection, BlockStateId, tag};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use soul_fire::SoulFireBlock;

use crate::block::blocks::fire::fire::FireBlock;
use crate::block::{BlockBehaviour, CanPlaceAtArgs, OnEntityCollisionArgs, PlacedArgs};
use crate::entity::EntityBase;
use crate::entity::block_effects::InsideBlockEffectType;
use crate::world::World;
use crate::world::portal::nether::NetherPortal;
use puffkin_data::damage::DamageType;
use std::sync::atomic::Ordering;

#[expect(clippy::module_inception)]
pub mod fire;
pub mod soul_fire;

pub struct FireBlockBase;

impl FireBlockBase {
    /// Vanilla `BaseFireBlock.getState`: the fire that burns at this position.
    #[must_use]
    pub fn get_state(world: &World, pos: &BlockPos) -> BlockStateId {
        if SoulFireBlock::is_soul_base(world.get_block(&pos.down())) {
            Block::SOUL_FIRE.default_state.id
        } else {
            FireBlock.get_state_for_position(world, &Block::FIRE, pos)
        }
    }

    /// Vanilla `BaseFireBlock.onPlace`: new fire lights a portal, or goes out where it can't burn.
    pub fn on_place(args: &PlacedArgs<'_>) {
        let PlacedArgs {
            world, position, ..
        } = args;
        if args.old_state_id.to_block() == args.block {
            return;
        }
        if (world.dimension == Dimension::OVERWORLD || world.dimension == Dimension::THE_NETHER)
            && let Some(portal) = NetherPortal::get_new_portal(world, position, HorizontalAxis::X)
        {
            portal.create(world);
            return;
        }
        let state = args.state_id.to_state();
        if !world.block_registry.can_place_at(
            None,
            Some(world),
            world.as_ref(),
            None,
            args.block,
            state,
            position,
            None,
            None,
        ) {
            world.set_block_state(
                position,
                Block::AIR.default_state.id,
                BlockFlags::NOTIFY_ALL,
            );
        }
    }

    #[must_use]
    pub fn can_place_on(block: &Block) -> bool {
        // Make sure the block below is not a fire block or fluid block
        block != &Block::SOUL_FIRE
            && block != &Block::FIRE
            && block != &Block::WATER
            && block != &Block::LAVA
    }

    pub fn is_soul_fire(world: &Arc<World>, block_pos: &BlockPos) -> bool {
        let block = world.get_block(&block_pos.down());
        block.has_tag(&tag::Block::MINECRAFT_SOUL_FIRE_BASE_BLOCKS)
    }

    /// Vanilla `BaseFireBlock.canBePlacedAt`.
    pub fn can_place_at(
        world: &Arc<World>,
        block_pos: &BlockPos,
        forward_direction: BlockDirection,
    ) -> bool {
        world.get_block_state(block_pos).is_air()
            && (Self::can_survive_at(world, block_pos)
                || Self::should_light_portal_at(world, block_pos, forward_direction))
    }

    /// Whether the fire that burns at this position can survive there.
    pub fn can_survive_at(world: &Arc<World>, block_pos: &BlockPos) -> bool {
        if Self::is_soul_fire(world, block_pos) {
            SoulFireBlock.can_place_at(CanPlaceAtArgs {
                server: None,
                world: Some(world),
                block_accessor: world.as_ref(),
                block: &Block::SOUL_FIRE,
                state: Block::SOUL_FIRE.default_state,
                position: block_pos,
                direction: None,
                player: None,
                place_context: None,
            })
        } else {
            FireBlock.can_place_at(CanPlaceAtArgs {
                server: None,
                world: Some(world),
                block_accessor: world.as_ref(),
                block: &Block::FIRE,
                state: Block::FIRE.default_state,
                position: block_pos,
                direction: None,
                player: None,
                place_context: None,
            })
        }
    }

    pub fn should_light_portal_at(
        world: &Arc<World>,
        block_pos: &BlockPos,
        direction: BlockDirection,
    ) -> bool {
        let dimension = &world.dimension;
        if dimension != &Dimension::OVERWORLD && dimension != &Dimension::THE_NETHER {
            return false;
        }
        let mut found = false;

        for dir in BlockDirection::all() {
            if world.get_block(&block_pos.offset(dir.to_offset())) == &Block::OBSIDIAN {
                found = true;
                break;
            }
        }

        if !found {
            return false;
        }

        let dir = if direction.is_horizontal() {
            direction
                .rotate_counter_clockwise()
                .to_horizontal_axis()
                .unwrap_or(HorizontalAxis::X)
        } else {
            [HorizontalAxis::X, HorizontalAxis::Z][world.random().next_index(2)]
        };
        NetherPortal::get_new_portal(world, block_pos, dir).is_some()
    }

    /// Shared fire collision behavior used by `fire` and `soul_fire`.
    /// Vanilla `BaseFireBlock.entityInside`.
    pub fn apply_fire_collision(args: OnEntityCollisionArgs<'_>, damage: f32) {
        let effects = args.effects;
        effects.apply(InsideBlockEffectType::ClearFreeze);
        effects.apply(InsideBlockEffectType::FireIgnite);
        effects.run_after(InsideBlockEffectType::FireIgnite, move |entity| {
            if !entity.get_entity().is_fire_immune() {
                entity.damage(entity, damage, DamageType::IN_FIRE);
            }
        });
    }

    /// Vanilla `BaseFireBlock.fireIgnite`.
    pub fn fire_ignite(entity: &dyn EntityBase) {
        let base = entity.get_entity();
        if base.is_fire_immune() {
            return;
        }
        let ticks = base.fire_ticks.load(Ordering::Relaxed);
        if ticks < 0 {
            base.fire_ticks.store(ticks + 1, Ordering::Relaxed);
        } else if entity.get_player().is_some() {
            let added = base
                .world
                .load()
                .random()
                .next_inbetween_i32_exclusive(1, 3);
            base.fire_ticks.store(ticks + added, Ordering::Relaxed);
        }
        if base.fire_ticks.load(Ordering::Relaxed) >= 0 {
            entity.set_on_fire_for(8.0);
        }
    }
}
