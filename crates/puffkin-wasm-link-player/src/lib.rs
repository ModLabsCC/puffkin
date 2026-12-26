//! Links the player, server and `GameTest` interfaces to Wasm plugins.
//!
//! A crate of its own because of [`LinkFn`](puffkin_wasm_host::LinkFn).

puffkin_wasm_host::link_interfaces!(gametest, player, server);
