use std::sync::Arc;
use std::sync::Mutex;

use puffkin_core::block::entities::{
    PropertyDelegate, furnace_like_block_entity::ExperienceContainer,
};
use puffkin_data::{
    BlockStateId, block_properties::FurnaceLikeProperties, screen::WindowType, translation,
};
use puffkin_inventory::Inventory;
use puffkin_inventory::{
    furnace_like::furnace_like_screen_handler::FurnaceLikeScreenHandler,
    player::player_inventory::PlayerInventory,
    screen_handler::{InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler},
};
use puffkin_macros::puffkin_block;

use puffkin_core::{
    block::{
        BlockBehaviour, BrokenArgs, GetComparatorOutputArgs, GetScreenHandlerFactoryArgs,
        NormalUseArgs, OnPlaceArgs, registry::BlockActionResult,
    },
    entity::experience_orb::ExperienceOrbEntity,
};

struct BlastingFurnaceScreenFactory {
    inventory: Arc<dyn Inventory>,
    property_delegate: Arc<dyn PropertyDelegate>,
    experience_container: Arc<dyn ExperienceContainer>,
}

impl BlastingFurnaceScreenFactory {
    fn new(
        inventory: Arc<dyn Inventory>,
        property_delegate: Arc<dyn PropertyDelegate>,
        experience_container: Arc<dyn ExperienceContainer>,
    ) -> Self {
        Self {
            inventory,
            property_delegate,
            experience_container,
        }
    }
}

impl ScreenHandlerFactory for BlastingFurnaceScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        _player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        let concrete_handler = FurnaceLikeScreenHandler::new(
            sync_id,
            player_inventory,
            self.inventory.clone(),
            &self.property_delegate,
            self.experience_container.clone(),
            WindowType::BlastFurnace,
        );

        let concrete_arc = Arc::new(Mutex::new(concrete_handler));

        Some(concrete_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> puffkin_util::text::TextComponent {
        puffkin_macros::translate_cross!(
            translation::java::CONTAINER_BLAST_FURNACE,
            translation::bedrock::TILE_BLAST_FURNACE_NAME
        )
    }
}

#[puffkin_block("minecraft:blast_furnace")]
pub struct BlastFurnaceBlock;

impl BlockBehaviour for BlastFurnaceBlock {
    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if let Some(factory) = self.get_screen_handler_factory(GetScreenHandlerFactoryArgs {
            server: args.server,
            world: args.world,
            block: args.block,
            position: args.position,
            player: args.player,
        }) {
            args.player.increment_stat(
                puffkin_data::statistic::StatisticCategory::Custom,
                puffkin_data::statistic::CustomStatistic::InteractWithBlastFurnace as i32,
                1,
            );
            args.player
                .open_handled_screen(factory.as_ref(), Some(*args.position));
        }
        puffkin_core::block::registry::BlockActionResult::Success
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        let block_entity = args.world.get_block_entity(args.position)?;
        let inventory = block_entity.clone().get_inventory()?;
        let property_delegate = block_entity.clone().to_property_delegate()?;
        let experience_container = block_entity.to_experience_container()?;
        Some(Box::new(BlastingFurnaceScreenFactory::new(
            inventory,
            property_delegate,
            experience_container,
        )))
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = FurnaceLikeProperties::default(args.block);
        props.facing = args
            .player
            .living_entity
            .entity
            .get_horizontal_facing()
            .opposite();

        props.to_state_id(args.block)
    }

    fn broken(&self, args: BrokenArgs<'_>) {
        // Extract and drop accumulated XP as orbs before removing the block entity
        if let Some(block_entity) = args.world.get_block_entity(args.position)
            && let Some(experience_container) = block_entity.to_experience_container()
        {
            let xp = experience_container.extract_experience(args.world.random());
            if xp > 0 {
                ExperienceOrbEntity::spawn(args.world, args.position.to_centered_f64(), xp as u32);
            }
        }
        args.world.remove_block_entity(args.position);
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        puffkin_core::block::container_comparator_output(&args)
    }
}
