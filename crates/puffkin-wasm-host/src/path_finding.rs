use puffkin_core::entity::ai::pathfinder::found_path::{FoundPath, Walker};
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::{
    AccessorExt,
    events::{from_wasm_position, to_wasm_position},
    puffkin::plugin::{
        common::Position,
        path_finding::{FoundPath as WitPath, Host, HostWithStore, PathOptions},
        world::World as WitWorld,
    },
    run_blocking,
    state::PluginHostState,
};

/// Nothing that walks is larger, and each block of its size is looked at for every step.
const LARGEST: f64 = 16.0;

impl Host for PluginHostState {}

impl HostWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn find_path(
        accessor: &Accessor<PluginHostState, Self>,
        world: Resource<WitWorld>,
        start: Position,
        destination: Position,
        options: PathOptions,
    ) -> wasmtime::Result<Option<WitPath>> {
        let world = accessor.get_res(&world)?;
        let (start, destination) = (from_wasm_position(start), from_wasm_position(destination));
        let numbers = [
            start.x,
            start.y,
            start.z,
            destination.x,
            destination.y,
            destination.z,
        ];
        if !(numbers.iter()).all(|number| number.abs() < f64::from(i32::MAX / 2)) {
            return Ok(None);
        }
        let size = |blocks: f64| {
            if blocks.is_nan() {
                1.0
            } else {
                blocks.clamp(0.1, LARGEST) as f32
            }
        };
        let walker = Walker {
            width: size(options.width),
            height: size(options.height),
            max_fall: options.max_fall as f32,
            opens_doors: options.opens_doors,
            swims: options.swims,
        };
        let path = run_blocking(accessor, move || {
            let most_blocks = options.most_blocks as usize;
            FoundPath::find(
                &world,
                start,
                destination,
                &walker,
                options.reach,
                most_blocks,
            )
        });
        Ok(path.await?.map(|path| WitPath {
            places: path.places.into_iter().map(to_wasm_position).collect(),
            arrives: path.arrives,
        }))
    }
}
