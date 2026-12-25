use puffkin_data::Block;
use puffkin_data::block_properties::HorizontalAxis;
use puffkin_data::dimension::Dimension;
use puffkin_world::world::BlockFlags;

use puffkin_core::block::{OnEntityCollisionArgs, PlacedArgs};
use puffkin_core::entity::block_effects::InsideBlockEffectType;
use puffkin_core::world::portal::nether::NetherPortal;
use puffkin_data::damage::DamageType;

#[expect(clippy::module_inception)]
pub mod fire;
pub mod soul_fire;

pub struct FireBlockBase;

impl FireBlockBase {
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
}
