use puffkin_core::entity::ai::brain::sensing::{ITEM_SEARCH_RANGE, Sensor};
use puffkin_core::entity::ai::brain::{
    BrainTick,
    memory::{MemoryModuleId, types},
};
use puffkin_core::entity::item::ItemEntity;
use puffkin_data::entity::EntityType;

const Y_RANGE: f64 = 16.0;
const MAX_DISTANCE_TO_WANTED_ITEM: f64 = 32.0;

const REQUIRES: [MemoryModuleId; 1] = [types::NEAREST_VISIBLE_WANTED_ITEM.id()];

pub struct NearestItemSensor;

impl Sensor for NearestItemSensor {
    fn requires(&self) -> &'static [MemoryModuleId] {
        &REQUIRES
    }

    fn do_tick(&mut self, tick: &mut BrainTick<'_>) {
        let entity = tick.mob.get_entity();
        let position = entity.pos.load();
        let mut items = tick.world.get_entities_of_type_at_box(
            &entity
                .bounding_box
                .load()
                .expand(ITEM_SEARCH_RANGE, Y_RANGE, ITEM_SEARCH_RANGE),
            |entity_type| entity_type == &EntityType::ITEM,
        );
        items.sort_by(|a, b| {
            position
                .squared_distance_to_vec(&a.get_entity().pos.load())
                .total_cmp(&position.squared_distance_to_vec(&b.get_entity().pos.load()))
        });
        let target = items.into_iter().find(|candidate| {
            candidate
                .cast_any()
                .downcast_ref::<ItemEntity>()
                .is_some_and(|item| {
                    let stack = item
                        .get_item_stack()
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone();
                    tick.mob.wants_to_pick_up(&stack, Some(tick.state))
                })
                && position.squared_distance_to_vec(&candidate.get_entity().pos.load())
                    < MAX_DISTANCE_TO_WANTED_ITEM * MAX_DISTANCE_TO_WANTED_ITEM
                && tick.mob.has_line_of_sight(candidate.get_entity())
        });
        tick.state
            .set_optional(types::NEAREST_VISIBLE_WANTED_ITEM, target);
    }
}
