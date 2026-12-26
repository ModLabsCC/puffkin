//! Links the event interface to Wasm plugins.
//!
//! A crate of its own because of [`LinkFn`](puffkin_wasm_host::LinkFn).

puffkin_wasm_host::link_interfaces!(event);
