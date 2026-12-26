//! Tests of `puffkin-core` that need the content of the crates built on top of it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The deprecated text helpers and the labels of the event macros
#![allow(unused_labels, deprecated)]

mod block;
mod command;
mod data;
mod entity;
mod item;
mod net;
mod test_support;
mod world;
