use std::sync::Arc;

use puffkin_core::{entity::EntityBase, world::solid_boxes::SolidBoxes};
use puffkin_util::math::boundingbox::BoundingBox;
use wasmtime::component::Resource;

use crate::{
    events::{from_wasm_position, to_wasm_position},
    puffkin::plugin::{
        common::Position,
        solid_boxes::{Host, HostSolidBoxes, SolidBox, SolidBoxes as WitBoxes},
        world::World as WitWorld,
    },
    state::PluginHostState,
};

fn from_wit(boxes: Vec<SolidBox>) -> Vec<BoundingBox> {
    let boxes = boxes.into_iter();
    boxes
        .map(|SolidBox { low, high }| {
            BoundingBox::new(from_wasm_position(low), from_wasm_position(high))
        })
        .collect()
}

impl Host for PluginHostState {}

impl HostSolidBoxes for PluginHostState {
    fn add(
        &mut self,
        world: Resource<WitWorld>,
        place: Position,
        boxes: Vec<SolidBox>,
    ) -> wasmtime::Result<Result<Resource<WitBoxes>, String>> {
        let world = self.get(&world)?;
        let added = match world.add_solid_boxes(from_wasm_position(place), from_wit(boxes)) {
            Ok(added) => added,
            Err(error) => return Ok(Err(error.to_string())),
        };
        let entity: Arc<dyn EntityBase> = added.clone();
        self.views.add_shown_entity(&entity);
        Ok(Ok(self.add(added)?))
    }

    fn get_place(&mut self, this: Resource<WitBoxes>) -> wasmtime::Result<Position> {
        Ok(to_wasm_position(self.get(&this)?.place()))
    }

    fn move_to(
        &mut self,
        this: Resource<WitBoxes>,
        place: Position,
    ) -> wasmtime::Result<Result<(), String>> {
        let moved = self.get(&this)?.move_to(from_wasm_position(place));
        Ok(moved.map_err(|error| error.to_string()))
    }

    fn set_boxes(
        &mut self,
        this: Resource<WitBoxes>,
        boxes: Vec<SolidBox>,
    ) -> wasmtime::Result<Result<(), String>> {
        let changed = self.get(&this)?.set_boxes(from_wit(boxes));
        Ok(changed.map_err(|error| error.to_string()))
    }

    fn remove(&mut self, this: Resource<WitBoxes>) -> wasmtime::Result<()> {
        let boxes: &Arc<SolidBoxes> = self.get(&this)?;
        boxes.get_entity().remove();
        Ok(())
    }

    fn find_box(
        &mut self,
        this: Resource<WitBoxes>,
        entity_id: i32,
    ) -> wasmtime::Result<Option<u32>> {
        let index = self.get(&this)?.find_box(entity_id);
        Ok(index.map(|index| index as u32))
    }

    /// The boxes stay solid, `Views` removes them at the end.
    fn drop(&mut self, this: Resource<WitBoxes>) -> wasmtime::Result<()> {
        self.drop(this)
    }
}
