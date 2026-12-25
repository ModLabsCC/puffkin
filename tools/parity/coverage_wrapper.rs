//! A `RUSTC_WORKSPACE_WRAPPER` that measures coverage only in the crates with game logic.
//!
//! `coverage.py` compiles it with plain `rustc`. Instrumenting everything would also cover
//! the generated tables of `puffkin-data`, which take gigabytes to compile as it is.

use std::process::{Command, exit};

const GAME_CRATES: [&str; 9] = [
    "puffkin_blocks",
    "puffkin_command",
    "puffkin_commands",
    "puffkin_core",
    "puffkin_inventory",
    "puffkin_items",
    "puffkin_mobs",
    "puffkin_scheduler",
    "puffkin_world",
];

fn main() {
    let mut args = std::env::args().skip(1);
    let mut rustc = Command::new(args.next().unwrap_or_else(|| "rustc".into()));
    let args: Vec<_> = args.collect();
    // Cargo puts arguments that are too long for Windows into a file, one per line.
    let expanded: Vec<String> = args
        .iter()
        .flat_map(|arg| match arg.strip_prefix('@') {
            Some(file) => std::fs::read_to_string(file)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect(),
            None => vec![arg.clone()],
        })
        .collect();
    let game = expanded
        .windows(2)
        .any(|pair| pair[0] == "--crate-name" && GAME_CRATES.contains(&pair[1].as_str()));
    rustc.args(&args);
    if game {
        rustc.arg("-Cinstrument-coverage");
    }
    exit(rustc.status().ok().and_then(|s| s.code()).unwrap_or(1));
}
