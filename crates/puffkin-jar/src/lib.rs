//! Converts Java plugins to WebAssembly.
//!
//! Only a plugin that is certain to behave the same is converted. Everything else is refused with
//! the reason, and runs on the Bukkit layer instead.
//!
//! The converter knows nothing about Bukkit itself. `java/` has the part of the Java and Bukkit
//! classes a plugin can use, written on the plugin interface. It is compiled together with the
//! plugin, and what is not in it makes the plugin refused.

mod bytecode;
mod class;
mod constants;
mod dynamic;
mod flow;
mod function;
mod glue;
mod module;
mod native;
mod plugin;
mod program;
#[cfg(test)]
mod tests;
mod types;
mod wit;
mod yaml;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
};

// `zip` leaves the choice of a backend to us
use flate2 as _;
use module::{Import, Links, Module};
pub use plugin::Plugin;
pub use program::Files;
use program::{HELPERS, Program, VM};
use wit::{ENTRY, Interface, Native, PACKAGE};

/// Why a plugin cannot be converted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal(pub String);

impl Refusal {
    pub fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// The compiled classes of `java/`, and [`ABSENT`].
const LIBRARY: &[u8] = include_bytes!("../library.jar");
/// The file in the library that names what Bukkit's classes have and the library's do not. A
/// plugin that overrides one of these would never be asked.
const ABSENT: &str = "absent.txt";

/// The Java classes that stand for the plugin interface, by the name of their file. The library
/// is compiled with them.
pub fn interface_sources() -> Result<BTreeMap<String, String>, Refusal> {
    Ok(Interface::current()?.sources())
}

/// Converts plugins for this version of the server.
pub struct Converter {
    interface: Interface,
    library: Files,
    absent: BTreeSet<String>,
}

impl Converter {
    pub fn new() -> Result<Self, Refusal> {
        let broken =
            |error: &dyn std::fmt::Display| Refusal::new(format!("a broken library: {error}"));
        let mut archive =
            zip::ZipArchive::new(Cursor::new(LIBRARY)).map_err(|error| broken(&error))?;
        let mut library = Files::new();
        let mut absent = BTreeSet::new();
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).map_err(|error| broken(&error))?;
            let name = file.name().map_err(|error| broken(&error))?.into_owned();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|error| broken(&error))?;
            if let Some(class) = name.strip_suffix(".class") {
                library.insert(class.to_owned(), bytes);
            } else if name == ABSENT {
                let text = String::from_utf8(bytes).map_err(|error| broken(&error))?;
                absent = text.lines().map(str::to_owned).collect();
            }
        }
        Ok(Self {
            interface: Interface::current()?,
            library,
            absent,
        })
    }

    /// The plugin as a component for the server's own plugin interface.
    pub fn convert(&self, plugin: &Plugin) -> Result<Vec<u8>, Refusal> {
        self.convert_with(plugin, |_| Ok(()))
    }

    /// Converts a plugin, and what else `reach_more` asks for.
    fn convert_with(
        &self,
        plugin: &Plugin,
        reach_more: impl FnOnce(&mut Program<'_>) -> Result<(), Refusal>,
    ) -> Result<Vec<u8>, Refusal> {
        let interface = &self.interface;
        let mut program = Program::new(
            &self.library,
            &plugin.classes,
            &self.absent,
            Some(interface),
        );
        program.description = Some(&plugin.description);
        for (name, desc) in HELPERS {
            program.reach_member(VM, name, desc)?;
        }
        plugin::reach_main(&mut program, &plugin.description)?;
        let entry = program.class(ENTRY)?;
        let methods = program.info(entry).class.clone();
        let mut exports = Vec::new();
        for export in interface.exports() {
            let mut methods = methods.methods.iter();
            let method = match methods.find(|method| *method.name == *export.method) {
                Some(method) if *method.desc == *interface.signature(export.function)? => {
                    glue::reach_function(&mut program, interface, export.function, true)?;
                    Some(program.reach(entry, &method.name, &method.desc)?)
                }
                Some(_) => return Err(glue::unfit(&export)),
                None => None,
            };
            exports.push((export, method));
        }
        program.initialize(entry)?;
        reach_more(&mut program)?;
        program.follow()?;

        let mut imports = Vec::new();
        let mut import = |(module, name): (String, String), kind: module::FunctionType| {
            imports.push(Import {
                module,
                name,
                parameters: kind.0,
                results: kind.1,
            });
            imports.len() as u32 - 1
        };
        let mut links = Links::default();
        for (index, method) in program.methods.iter().enumerate() {
            let class = program.info(method.class).name();
            if class.starts_with(PACKAGE)
                && method.body.is_none()
                && let Native::Function(function) =
                    interface.native(class, &method.name, &method.desc)?
            {
                let name = interface.import_name(class, function);
                let place = import(name, glue::import_type(interface, function)?);
                links.functions.insert(program::MethodId(index), place);
            }
        }
        for resource in &program.resources {
            let kind = (vec![wasm_encoder::ValType::I32], vec![]);
            links
                .drops
                .push(import(interface.drop_name(*resource), kind));
        }
        let mut returns = Vec::new();
        for (export, _) in &exports {
            let (_, kind) = glue::export_types(interface, export)?;
            returns.push(kind.map(|kind| import(interface.return_name(export), kind)));
        }

        let mut module = Module::new(program, imports);
        module.links = links;
        let reallocate = module.method_of(glue::MEMORY, "reallocate")?;
        let mut functions = vec![("cabi_realloc".to_owned(), reallocate)];
        for ((export, method), give_result) in exports.iter().zip(returns) {
            let (kind, _) = glue::export_types(interface, export)?;
            let code = glue::write_export(&mut module, interface, export, *method, give_result)?;
            functions.push((interface.export_name(export), module.add(kind, Some(code))));
        }
        module.write_functions()?;
        let mut wasm = module.encode(&functions, |_| {})?;
        component(interface, &mut wasm)
    }
}

fn component(interface: &Interface, wasm: &mut Vec<u8>) -> Result<Vec<u8>, Refusal> {
    let failed =
        |error: &dyn std::fmt::Display| Refusal::new(format!("no valid component: {error:#}"));
    wit_component::embed_component_metadata(
        wasm,
        &interface.resolve,
        interface.world,
        wit_component::StringEncoding::UTF16,
        false,
    )
    .map_err(|error| failed(&error))?;
    let mut encoder = wit_component::ComponentEncoder::default();
    encoder.validate(cfg!(debug_assertions));
    let encoder = encoder.module(wasm).map_err(|error| failed(&error))?;
    encoder.encode().map_err(|error| failed(&error))
}
