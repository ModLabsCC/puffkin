use std::sync::Arc;

use puffkin_core::entity::{
    EntityBase,
    decoration::mannequin::{
        MannequinEntity,
        walking::{Destination, WalkEnd, WalkOrder},
    },
};
use puffkin_util::math::position::BlockPos;
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::{
    AccessorExt,
    events::from_wasm_position,
    in_active_context,
    puffkin::plugin::{
        common::Position,
        walking::{Host, HostWithStore, WalkEnd as WitWalkEnd, WalkOptions},
        world::Entity as WitEntity,
    },
    state::PluginHostState,
};

type Ended = wasmtime::Result<Result<WitWalkEnd, String>>;

impl HostWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn walk_to(
        accessor: &Accessor<PluginHostState, Self>,
        entity: Resource<WitEntity>,
        destination: Position,
        options: WalkOptions,
    ) -> Ended {
        let destination = Destination::Place(from_wasm_position(destination));
        walk(accessor, &entity, destination, options).await
    }

    async fn follow(
        accessor: &Accessor<PluginHostState, Self>,
        entity: Resource<WitEntity>,
        followed: Resource<WitEntity>,
        distance: f64,
        options: WalkOptions,
    ) -> Ended {
        let destination = Destination::Entity(accessor.get_res(&followed)?, distance);
        walk(accessor, &entity, destination, options).await
    }
}

impl Host for PluginHostState {
    fn set_paused(&mut self, entity: Resource<WitEntity>, paused: bool) -> wasmtime::Result<()> {
        if let Some(mannequin) = mannequin(self.get(&entity)?) {
            mannequin.pause_walking(paused);
        }
        Ok(())
    }

    fn stop(&mut self, entity: Resource<WitEntity>) -> wasmtime::Result<()> {
        if let Some(mannequin) = mannequin(self.get(&entity)?) {
            mannequin.stop_walking();
        }
        Ok(())
    }
}

fn mannequin(entity: &Arc<dyn EntityBase>) -> Option<&MannequinEntity> {
    entity.cast_any().downcast_ref()
}

async fn walk(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    entity: &Resource<WitEntity>,
    destination: Destination,
    options: WalkOptions,
) -> Ended {
    let mut numbers = vec![options.speed];
    match &destination {
        Destination::Place(place) => numbers.extend([place.x.abs(), place.y.abs(), place.z.abs()]),
        Destination::Entity(_, distance) => numbers.push(*distance),
    }
    numbers.extend(options.area.map(|area| area.radius));
    if !(numbers.iter()).all(|number| number.is_finite() && *number >= 0.0) {
        return Ok(Err(
            "A place, distance or speed is not a valid number".to_owned()
        ));
    }
    let ended = {
        let entity = accessor.get_res(entity)?;
        let Some(mannequin) = mannequin(&entity) else {
            return Ok(Err("Only mannequins can walk this way".to_owned()));
        };
        mannequin.walk(WalkOrder {
            destination,
            speed: options.speed,
            is_paused: options.paused,
            area: (options.area).map(|area| {
                (
                    BlockPos::floored_v(from_wasm_position(area.center)),
                    area.radius,
                )
            }),
        })
    };
    // Nobody says how it ended if the entity is gone.
    let end = in_active_context(accessor, ended).await?;
    Ok(Ok(match end.unwrap_or(WalkEnd::Stopped) {
        WalkEnd::Arrived => WitWalkEnd::Arrived,
        WalkEnd::Blocked => WitWalkEnd::Blocked,
        WalkEnd::Stopped => WitWalkEnd::Stopped,
    }))
}
