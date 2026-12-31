//! Builds the plugins in `puffkin-plugin-api/tests/fixture` for the tests of the host.

use std::{
    error::Error,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
};

use puffkin_wasm_host::LinkFn;

pub const LINKS: &[LinkFn] = &[
    puffkin_wasm_link_events::link,
    puffkin_wasm_link_player::link,
    puffkin_wasm_link_world::link,
];

/// Builds a plugin and copies it to `to`.
pub fn build(name: &str, to: &Path) -> Result<(), Box<dyn Error>> {
    let target_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("component-fixture");
    // Cargo may replace the file even when nothing changed, and other tests build at the same time.
    fs::create_dir_all(&target_dir)?;
    let lock = File::create(target_dir.join("tests.lock"))?;
    lock.lock()?;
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
    let built = target_dir.join(format!("wasm32-wasip3/debug/examples/{name}.wasm"));
    fs::copy(built, to)?;
    Ok(())
}
