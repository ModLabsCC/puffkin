use std::sync::Arc;

use crate::plant::{
    PlantBlockBase,
    crop::{CropBlockBase, MIN_GROWTH_LIGHT},
};
use puffkin_core::{
    block::{
        BlockBehaviour, CanPlaceAtArgs, GetStateForNeighborUpdateArgs, NormalUseArgs,
        OnEntityCollisionArgs, RandomTickArgs, UseWithItemArgs, registry::BlockActionResult,
    },
    world::World,
};
use puffkin_data::{
    Block, BlockStateId,
    block_properties::NetherWartLikeProperties,
    damage::DamageType,
    entity::EntityType,
    item::Item,
    item_stack::ItemStack,
    sound::{Sound, SoundCategory},
};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::RandomSource;
use puffkin_world::world::{BlockAccessor, BlockFlags};

const STUCK_SPEED: Vector3<f64> = Vector3::new(0.8f32 as f64, 0.75, 0.8f32 as f64);
/// Slower entities are not hurt by the thorns.
const MIN_HURTING_MOVEMENT: f64 = 0.003f32 as f64;

#[puffkin_block("minecraft:sweet_berry_bush")]
pub struct SweetBerryBushBlock;

impl BlockBehaviour for SweetBerryBushBlock {
    fn is_valid_bonemeal_target(&self, args: puffkin_core::block::BonemealArgs<'_>) -> bool {
        <Self as CropBlockBase>::is_valid_bonemeal_target(self, args.world, args.position)
    }

    fn perform_bonemeal(&self, args: puffkin_core::block::BonemealArgs<'_>) {
        <Self as CropBlockBase>::perform_bonemeal(self, args.world, args.position);
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        let state_id = args.world.get_block_state_id(args.position);
        let mut props = NetherWartLikeProperties::from_state_id(state_id);
        match props.age {
            2 | 3 => {
                let mut drops = args
                    .world
                    .get_loot_table("minecraft:harvest/sweet_berry_bush")
                    .map_or_else(
                        || {
                            let index = i32::from(props.age);
                            let count = args.world.random().next_inbetween_i32(index - 1, index);
                            vec![ItemStack::new(count as u8, &Item::SWEET_BERRIES)]
                        },
                        |handle| {
                            let params = puffkin_core::world::loot::LootContextParameters {
                                world: Some(args.world),
                                position: Some(args.position.to_centered_f64()),
                                block_state: Some(puffkin_data::BlockState::from_id(state_id)),
                                this_entity: Some(
                                    args.player.as_ref() as &dyn puffkin_core::entity::EntityBase
                                ),
                                ..Default::default()
                            };
                            puffkin_core::world::loot::generate_loot_from_handle(
                                &handle, 0, &params,
                            )
                        },
                    );
                let Some(player_arc) = args.world.get_player_by_uuid(args.player.gameprofile.id)
                else {
                    return BlockActionResult::Pass;
                };
                let event = puffkin_core::plugin::api::events::player::player_harvest_block::PlayerHarvestBlockEvent {
                    player: player_arc,
                    block_pos: *args.position,
                    harvested_items: drops.clone(),
                    cancelled: false,
                };
                let Some(event) =
                    args.world
                        .fire_block_event(args.position, &Block::SWEET_BERRY_BUSH, event)
                else {
                    return BlockActionResult::Pass;
                };
                // handlers may move the player
                if !Arc::ptr_eq(&args.player.world(), args.world) {
                    return BlockActionResult::Pass;
                }
                drops = event.harvested_items;
                props.age = 1;
                // Vanilla drops first; resetting first keeps a drop listener's change to the
                // bush.
                if args
                    .world
                    .set_block_state_if(
                        args.position,
                        props.to_state_id(&Block::SWEET_BERRY_BUSH),
                        BlockFlags::NOTIFY_LISTENERS,
                        |id| id == state_id,
                    )
                    .is_none()
                {
                    return BlockActionResult::Pass;
                }
                for stack in drops {
                    args.world.drop_stack(args.position, stack);
                }
                let pitch = 0.8 + args.world.random().next_f32() * 0.4;
                args.world.play_sound_fine(
                    Sound::BlockSweetBerryBushPickBerries,
                    SoundCategory::Blocks,
                    &args.position.to_centered_f64(),
                    1.0,
                    pitch,
                );
                BlockActionResult::SuccessServer
            }
            _ => BlockActionResult::Pass,
        }
    }

    fn use_with_item(&self, args: UseWithItemArgs<'_>) -> BlockActionResult {
        let state_id = args.world.get_block_state_id(args.position);
        let props = NetherWartLikeProperties::from_state_id(state_id);
        if props.age != 3 && args.item_stack.get_item() == &Item::BONE_MEAL {
            BlockActionResult::Pass
        } else {
            BlockActionResult::PassToDefaultBlockAction
        }
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        <Self as PlantBlockBase>::can_place_at(self, args.block_accessor, args.position)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        <Self as PlantBlockBase>::get_state_for_neighbor_update(
            self,
            args.world,
            args.position,
            args.state_id,
        )
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let entity = args.entity.get_entity();

        if args.entity.get_living_entity().is_none()
            || entity.entity_type == &EntityType::FOX
            || entity.entity_type == &EntityType::BEE
        {
            return;
        }
        entity.slow_movement(args.state, STUCK_SPEED);
        if NetherWartLikeProperties::from_state_id(args.state.id).age == 0 {
            return;
        }

        let movement = if args.entity.is_client_authoritative() {
            args.entity.known_movement()
        } else {
            entity.last_pos.load() - entity.pos.load()
        };
        if movement.x.abs() >= MIN_HURTING_MOVEMENT || movement.z.abs() >= MIN_HURTING_MOVEMENT {
            args.entity
                .damage(args.entity, 1.0, DamageType::SWEET_BERRY_BUSH);
        }
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        <Self as CropBlockBase>::random_tick(self, args.world, args.position);
    }
}

impl PlantBlockBase for SweetBerryBushBlock {
    fn get_state_for_neighbor_update(
        &self,
        block_accessor: &dyn BlockAccessor,
        block_pos: &BlockPos,
        block_state: BlockStateId,
    ) -> BlockStateId {
        if !<Self as PlantBlockBase>::can_place_at(self, block_accessor, block_pos) {
            return Block::AIR.default_state.id;
        }
        block_state
    }

    fn can_place_at(&self, block_accessor: &dyn BlockAccessor, block_pos: &BlockPos) -> bool {
        <Self as PlantBlockBase>::can_plant_on_top(self, block_accessor, &block_pos.down())
    }
}

impl CropBlockBase for SweetBerryBushBlock {
    fn bonemeal_age_increase(&self, _random: &RandomSource) -> i32 {
        1
    }

    fn max_age(&self) -> i32 {
        3
    }

    fn get_age(&self, state: BlockStateId, _block: &Block) -> i32 {
        let props = NetherWartLikeProperties::from_state_id(state);
        i32::from(props.age)
    }

    fn state_with_age(&self, block: &Block, state: BlockStateId, age: i32) -> BlockStateId {
        let mut props = NetherWartLikeProperties::from_state_id(state);
        props.age = age as u8;
        props.to_state_id(block)
    }

    fn random_tick(&self, world: &Arc<World>, pos: &BlockPos) {
        let (block, state) = world.get_block_and_state_id(pos);
        let age = self.get_age(state, block);
        if age < self.max_age()
            && world.random().next_bounded_i32(5) == 0
            && world.get_raw_brightness(&pos.up(), 0) >= MIN_GROWTH_LIGHT
        {
            world.set_block_state(
                pos,
                self.state_with_age(block, state, age + 1),
                BlockFlags::NOTIFY_LISTENERS,
            );
        }
    }
}
