//! Builds the plugins in `puffkin-plugin-api/tests/fixture` for the tests of the host.

use std::{error::Error, path::PathBuf, process::Command};

use puffkin_wasm_host::LinkFn;

pub const LINKS: &[LinkFn] = &[
    puffkin_wasm_link_events::link,
    puffkin_wasm_link_player::link,
    puffkin_wasm_link_world::link,
];

pub fn build(name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let target_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("component-fixture");
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--package",
            "puffkin-plugin-api",
            "--locked",
            "--example",
            name,
            "--target",
            "wasm32-wasip3",
            "--target-dir",
        ])
        .arg(&target_dir)
        .status()?;
    if !status.success() {
        return Err("building the fixture failed".into());
    }
    Ok(target_dir.join(format!("wasm32-wasip3/debug/examples/{name}.wasm")))
}
