use puffkin_macros::puffkin_block;

use puffkin_core::block::entities::end_gateway::EndGatewayBlockEntity;
use puffkin_core::block::{BlockBehaviour, OnEntityCollisionArgs, OnSyncedBlockEventArgs};

#[puffkin_block("minecraft:end_gateway")]
pub struct EndGatewayBlock;

impl BlockBehaviour for EndGatewayBlock {
    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let Some(block_entity) = args.world.get_block_entity(args.position) else {
            return;
        };
        let Some(end_gateway) = block_entity
            .as_any()
            .downcast_ref::<EndGatewayBlockEntity>()
        else {
            return;
        };

        if end_gateway.is_cooling_down() {
            return;
        }

        if args.entity.get_entity().try_use_portal(
            args.entity,
            args.world.clone(),
            *args.position,
            puffkin_core::world::portal::PortalType::EndGateway,
        ) {
            end_gateway.trigger_cooldown(args.world, *args.position);
        }
    }

    fn on_synced_block_event(&self, args: OnSyncedBlockEventArgs<'_>) -> bool {
        if let Some(block_entity) = args.world.get_block_entity(args.position)
            && let Some(end_gateway) = block_entity
                .as_any()
                .downcast_ref::<EndGatewayBlockEntity>()
        {
            end_gateway.trigger_event(args.r#type, args.data)
        } else {
            args.r#type == EndGatewayBlockEntity::EVENT_COOLDOWN
        }
    }
}
