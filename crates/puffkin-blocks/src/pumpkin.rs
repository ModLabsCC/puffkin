use puffkin_core::block::UseWithItemArgs;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::Entity;
use puffkin_core::entity::item::ItemEntity;
use puffkin_data::Block;
use puffkin_data::block_properties::WallTorchLikeProperties;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_macros::puffkin_block;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

#[puffkin_block("minecraft:pumpkin")]
pub struct PumpkinBlock;

impl puffkin_core::block::BlockBehaviour for PumpkinBlock {
    fn use_with_item(&self, args: UseWithItemArgs<'_>) -> BlockActionResult {
        if !args.item_stack.item.works_like(&Item::SHEARS) {
            return BlockActionResult::PassToDefaultBlockAction;
        }
        let mut props = WallTorchLikeProperties::default(&Block::CARVED_PUMPKIN);
        props.facing = args.hit.face.to_horizontal_facing().unwrap_or_else(|| {
            args.player
                .living_entity
                .entity
                .get_horizontal_facing()
                .opposite()
        });
        args.world.play_sound(
            puffkin_data::sound::Sound::BlockPumpkinCarve,
            puffkin_data::sound::SoundCategory::Blocks,
            &args.position.to_f64(),
        );
        args.world.set_block_state(
            args.position,
            props.to_state_id(&Block::CARVED_PUMPKIN),
            BlockFlags::NOTIFY_ALL,
        );
        let drop_pos = args.position.to_centered_f64();
        let drops = args
            .world
            .get_loot_table("minecraft:carve/pumpkin")
            .map_or_else(
                || vec![ItemStack::new(4, &Item::PUMPKIN_SEEDS)],
                |handle| {
                    let params = puffkin_core::world::loot::LootContextParameters {
                        world: Some(args.world),
                        position: Some(drop_pos),
                        this_entity: Some(
                            args.player.as_ref() as &dyn puffkin_core::entity::EntityBase
                        ),
                        tool: Some(args.item_stack.clone()),
                        ..Default::default()
                    };
                    puffkin_core::world::loot::generate_loot_from_handle(&handle, 0, &params)
                },
            );
        for drop_stack in drops {
            let entity = Entity::new(args.world.clone(), drop_pos, &EntityType::ITEM);
            let item_entity = Arc::new(ItemEntity::new(entity, drop_stack));
            let step = props.facing.to_offset();
            let random = args.world.random();
            item_entity.get_entity().velocity.store(Vector3::new(
                0.05 * f64::from(step.x) + random.next_f64() * 0.02,
                0.05,
                0.05 * f64::from(step.z) + random.next_f64() * 0.02,
            ));
            args.world.spawn_entity(item_entity);
        }
        args.player.damage_item_in_slot(args.equipment_slot, 1);
        args.world.emit_game_event(
            puffkin_data::game_event::GameEvent::Shear.name(),
            args.position.to_centered_f64(),
        );
        args.player.increment_stat(
            puffkin_data::statistic::StatisticCategory::Used,
            i32::from(Item::SHEARS.id),
            1,
        );
        BlockActionResult::Success
    }
}
