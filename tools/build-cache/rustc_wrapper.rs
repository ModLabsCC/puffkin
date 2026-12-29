//! Cargo starts this instead of rustc and Clippy. It adds unstable options that make unoptimized
//! builds of Puffkin's crates faster.

use std::{
    env,
    ffi::OsString,
    fs,
    process::{Command, exit},
};

const OPTIONS: [&str; 2] = [
    // Check on several threads.
    "-Zthreads=8",
    // Leave the folder out of the incremental data. Otherwise rustc throws the data away when
    // build_cache.py has copied it to another checkout.
    "-Zremap-cwd-prefix=.",
];

fn main() {
    let mut args = env::args_os().skip(1);
    let Some(compiler) = args.next() else {
        eprintln!("usage: rustc-wrapper <compiler> [arguments]");
        exit(1);
    };
    let args: Vec<OsString> = args.collect();

    let mut command = Command::new(&compiler);
    command.args(&args);
    let options = read_options(&args);
    if is_puffkin_crate(&options) && !is_optimized(&options) {
        command.args(OPTIONS).env("RUSTC_BOOTSTRAP", "1");
    }
    match command.status() {
        Ok(status) => exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("could not start {}: {error}", compiler.display());
            exit(1);
        }
    }
}

/// Cargo puts the arguments into a file when they are too long for a command line, as they are for
/// the largest crates. The file has one argument per line and is passed as `@path`.
fn read_options(args: &[OsString]) -> Vec<String> {
    let mut options = Vec::new();
    for arg in args {
        let arg = arg.to_string_lossy();
        match arg.strip_prefix('@').map(fs::read_to_string) {
            Some(Ok(file)) => options.extend(file.lines().map(str::to_owned)),
            _ => options.push(arg.into_owned()),
        }
    }
    options
}

fn is_puffkin_crate(options: &[String]) -> bool {
    options
        .windows(2)
        .any(|pair| pair[0] == "--crate-name" && pair[1].starts_with("puffkin"))
}

fn is_optimized(options: &[String]) -> bool {
    options.iter().any(|option| option.contains("opt-level="))
}
