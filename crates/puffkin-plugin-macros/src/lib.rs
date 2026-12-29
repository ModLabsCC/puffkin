//! Macros of `puffkin-plugin-api`, which exports them.

use std::{
    env, fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

mod settings;

use proc_macro::TokenStream;
use proc_macro2::Literal;
use quote::quote;
use syn::{DeriveInput, Error, LitStr, parse_macro_input};
use zip::{ZipWriter, write::SimpleFileOptions};

const NOT_UNICODE: &str = "a file name is not valid Unicode";

/// Puts the data pack in a folder of the plugin's project into the plugin file.
///
/// The path starts at the folder of the plugin's `Cargo.toml`. Call it once, at the top level of
/// the plugin crate:
///
/// ```rust,ignore
/// puffkin_plugin_api::data_pack!("datapack");
/// ```
///
/// The folder holds a normal data pack: a `data` folder and, if you like, a `pack.mcmeta`. The
/// server loads it before the worlds open, and drops it when the plugin stops. Packs in the
/// world's own `datapacks` folder win over it.
///
/// Changes to a file rebuild the plugin. Cargo does not notice new files, so save a source file
/// after adding one, or put `println!("cargo::rerun-if-changed=datapack");` in a `build.rs`.
///
/// Only plugins built for `wasm32-wasip3` carry a data pack. On other targets this does nothing.
#[proc_macro]
pub fn data_pack(input: TokenStream) -> TokenStream {
    let folder = parse_macro_input!(input as LitStr);
    embed(&folder)
        .unwrap_or_else(|message| Error::new(folder.span(), message).into_compile_error())
        .into()
}

/// The languages in a folder of the plugin's project, for `Messages::new`.
///
/// The path starts at the folder of the plugin's `Cargo.toml`. Every `.toml` file in the folder is
/// a language and has its name, such as `en_us.toml`.
///
/// Changes to a file rebuild the plugin. Cargo does not notice new files, so save a source file
/// after adding one.
#[proc_macro]
pub fn languages(input: TokenStream) -> TokenStream {
    let folder = parse_macro_input!(input as LitStr);
    embed_languages(&folder)
        .unwrap_or_else(|message| Error::new(folder.span(), message).into_compile_error())
        .into()
}

fn embed_languages(folder: &LitStr) -> Result<proc_macro2::TokenStream, String> {
    let root = in_project(folder)?;
    let mut files = Vec::new();
    collect_files(&root, &mut files).map_err(|error| format!("{}: {error}", root.display()))?;
    files.retain(|file| {
        file.extension()
            .is_some_and(|extension| extension == "toml")
    });
    if files.is_empty() {
        return Err(format!("there is no language in {}", root.display()));
    }
    files.sort();
    let names = files.iter().map(|file| file.file_stem()?.to_str());
    let names = names.collect::<Option<Vec<_>>>().ok_or(NOT_UNICODE)?;
    let paths = files.iter().map(|file| file.to_str());
    let paths = paths.collect::<Option<Vec<_>>>().ok_or(NOT_UNICODE)?;
    Ok(quote!(&[#((#names, ::core::include_str!(#paths))),*]))
}

fn in_project(folder: &LitStr) -> Result<PathBuf, String> {
    let project = env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is not set")?;
    Ok(Path::new(&project).join(folder.value()))
}

/// Makes a file with settings out of a struct, see the module `settings`.
///
/// `#[default(...)]` on a field says what it starts with, and `#[settings(file = "...")]` on the
/// struct which file it is in. An enum becomes a value for such a file.
#[proc_macro_derive(Settings, attributes(default, settings))]
pub fn derive_settings(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    settings::derive(&input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn embed(folder: &LitStr) -> Result<proc_macro2::TokenStream, String> {
    let root = in_project(folder)?;
    if !root.join("data").is_dir() {
        return Err(format!("there is no data folder in {}", root.display()));
    }
    let mut files = Vec::new();
    collect_files(&root, &mut files).map_err(|error| format!("{}: {error}", root.display()))?;
    files.sort();
    let zip = zip_files(&root, &files)?;
    let length = zip.len();
    let zip = Literal::byte_string(&zip);
    let paths = files
        .iter()
        .map(|file| file.to_str().ok_or(NOT_UNICODE))
        .collect::<Result<Vec<_>, _>>()?;
    // Cargo rebuilds the plugin when an included file changes. The constant has a name so a second
    // pack does not compile: the linker would join the two.
    Ok(quote! {
        #[doc(hidden)]
        #[allow(dead_code)]
        const PUFFKIN_DATA_PACK: () = {
            #(const _: &[u8] = ::core::include_bytes!(#paths);)*

            #[cfg(target_family = "wasm")]
            #[unsafe(link_section = "puffkin:datapack")]
            static DATA_PACK: [u8; #length] = *#zip;
        };
    })
}

/// The files of a pack in `folder`, without hidden ones like `.git`.
fn collect_files(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

fn zip_files(root: &Path, files: &[PathBuf]) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for file in files {
        let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
        let name = file
            .strip_prefix(root)
            .map_err(|error| failed(&error))?
            .to_string_lossy()
            .replace('\\', "/");
        let contents = fs::read(file).map_err(|error| failed(&error))?;
        zip.start_file(name, SimpleFileOptions::default())
            .map_err(|error| failed(&error))?;
        zip.write_all(&contents).map_err(|error| failed(&error))?;
    }
    let zip = zip.finish().map_err(|error| error.to_string())?;
    Ok(zip.into_inner())
}
