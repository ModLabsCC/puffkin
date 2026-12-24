//! Joins the files of the plugin interface to the one text that `Interface` reads.

use std::{env, error::Error, fmt::Write, fs, path::Path};

const INTERFACE: &str = "../puffkin-plugin-wit/v0.2";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={INTERFACE}");
    let mut files = Vec::new();
    for entry in fs::read_dir(INTERFACE)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "wit") {
            files.push(path);
        }
    }
    files.sort();
    let mut package = None;
    let mut all = String::new();
    for path in files {
        for line in fs::read_to_string(&path)?.lines() {
            if line.starts_with("package ") {
                package.get_or_insert_with(|| line.to_owned());
            } else if !line.trim_start().starts_with("//") {
                writeln!(all, "{line}")?;
            }
        }
    }
    let package = package.ok_or("the interface names no package")?;
    let out = env::var("OUT_DIR")?;
    fs::write(
        Path::new(&out).join("interface.wit"),
        format!("{package}\n{all}"),
    )?;
    Ok(())
}
