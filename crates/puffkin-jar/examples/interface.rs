//! Writes the Java classes that stand for the plugin interface, to compile the library with.

use std::{env, error::Error, fs, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    let folder = env::args().nth(1).ok_or("name the folder to write to")?;
    for (name, text) in puffkin_jar::interface_sources()? {
        let path = Path::new(&folder).join(name);
        fs::create_dir_all(path.parent().ok_or("a class without a folder")?)?;
        fs::write(path, text)?;
    }
    Ok(())
}
