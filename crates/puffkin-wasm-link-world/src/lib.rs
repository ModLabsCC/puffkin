//! Links the world and block entity interfaces to Wasm plugins.
//!
//! A crate of its own because of [`LinkFn`](puffkin_wasm_host::LinkFn).

puffkin_wasm_host::link_interfaces!(block_entity, world);
