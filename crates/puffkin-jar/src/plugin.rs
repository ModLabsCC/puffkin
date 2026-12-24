//! The plugin around the classes: its `plugin.yml`, its main class and what handles its events.

use std::io::{Cursor, Read};

use wasm_encoder::{Function, HeapType, Instruction as W};

use crate::{
    Files, Refusal,
    class::{INTERFACE, Result, SYNTHETIC, broken},
    function::Builder,
    module::{Aux, Module, OBJECT_TYPE, array_type, raw_type},
    program::{ClassId, MethodId, Program},
    types::{Element, class_of_desc},
    yaml::{self, Value},
};

/// The class whose native methods tell the library about the plugin.
pub const PLUGIN_CODE: &str = "puffkin/PluginCode";
const JAVA_PLUGIN: &str = "org/bukkit/plugin/java/JavaPlugin";
const LISTENER: &str = "org/bukkit/event/Listener";
const PRIORITIES: [&str; 6] = ["LOWEST", "LOW", "NORMAL", "HIGH", "HIGHEST", "MONITOR"];
/// No class file is anywhere near as large.
const LARGEST_FILE: u64 = 16 << 20;
/// What a text starts with in the constants of a class.
const UTF8_CONSTANT: u8 = 1;

/// A plugin's jar.
pub struct Plugin {
    pub classes: Files,
    pub description: Description,
}

pub struct Description {
    pub name: String,
    pub version: String,
    pub main: String,
    /// The plugins that start before or after this one if they are there.
    neighbours: Vec<String>,
    /// All that the library needs, as texts that each end with a zero.
    text: String,
}

/// A method with `@EventHandler`.
pub struct Handler {
    class: ClassId,
    name: String,
    desc: String,
    /// Set for a method that is not looked up by the listener's class.
    method: Option<MethodId>,
    bridge: ClassId,
    make_bridge: MethodId,
    priority: i32,
    ignores_cancelled: bool,
}

fn refused(what: impl std::fmt::Display) -> Refusal {
    Refusal::new(what.to_string())
}

impl Plugin {
    pub fn read(jar: &[u8]) -> Result<Self> {
        let broken = |_| refused("a broken jar");
        let mut archive = zip::ZipArchive::new(Cursor::new(jar)).map_err(broken)?;
        if archive.index_for_name("paper-plugin.yml").is_some() {
            return Err(refused("a paper-plugin.yml"));
        }
        let file = archive.by_name("plugin.yml");
        let text = String::from_utf8(contents(file.map_err(|_| refused("no plugin.yml"))?)?);
        let text = text.map_err(|_| refused("letters in the plugin.yml"))?;
        let description = Description::read(&text)?;
        let mut classes = Files::new();
        for index in 0..archive.len() {
            let file = archive.by_index(index).map_err(broken)?;
            let name = file.name().map_err(broken)?.into_owned();
            let Some(class) = name.strip_suffix(".class") else {
                continue;
            };
            if name.starts_with("META-INF/versions/") {
                return Err(refused("classes for several Java versions"));
            }
            if class != "module-info" {
                classes.insert(class.to_owned(), contents(file)?);
            }
        }
        Ok(Self {
            classes,
            description,
        })
    }

    /// Whether this plugin could notice that `other` runs apart from it.
    #[must_use]
    pub fn knows(&self, other: &Self) -> bool {
        let name = &other.description.name;
        self.description.neighbours.contains(name)
            || self.has_constant(name)
            || self.has_constant("getPluginCommand")
            // The server has one priority for both
            || self.has_constant("MONITOR") && other.has_constant("HIGHEST")
    }

    fn has_constant(&self, text: &str) -> bool {
        let Ok(length) = u16::try_from(text.len()) else {
            return false;
        };
        let mut constant = vec![UTF8_CONSTANT];
        constant.extend(length.to_be_bytes());
        constant.extend(text.bytes());
        let mut classes = self.classes.values();
        classes.any(|class| class.windows(constant.len()).any(|part| part == constant))
    }
}

fn contents<R: Read>(file: zip::read::ZipFile<'_, R>) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let read = file.take(LARGEST_FILE + 1).read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > LARGEST_FILE {
        return Err(refused("a file that cannot be read"));
    }
    Ok(bytes)
}

/// What a `plugin.yml` can have without changing how the plugin runs.
const HARMLESS: [&str; 8] = [
    "website",
    "contributors",
    "softdepend",
    "loadbefore",
    "folia-supported",
    "provides",
    "awareness",
    "depend",
];

impl Description {
    pub fn read(text: &str) -> Result<Self> {
        let file = yaml::parse(text)?;
        let Value::Map(entries) = &file else {
            return Err(refused("no names in the plugin.yml"));
        };
        for (key, value) in entries {
            let is_known = matches!(
                &**key,
                "name"
                    | "version"
                    | "main"
                    | "description"
                    | "author"
                    | "authors"
                    | "commands"
                    | "api-version"
                    | "load"
                    | "prefix"
            ) || HARMLESS.contains(&&**key);
            if !is_known && *value != Value::Null {
                return Err(refused(format_args!("{key} in the plugin.yml")));
            }
        }
        let get = |key: &str| file.get(key).map_or(Ok(None), Value::text);
        let need = |key: &str| {
            get(key)?.ok_or_else(|| refused(format_args!("no {key} in the plugin.yml")))
        };
        let (name, version, main) = (need("name")?, need("version")?, need("main")?);
        let is_simple = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
        if name.is_empty() || !name.chars().all(is_simple) {
            return Err(refused("the name of the plugin"));
        }
        if !list(file.get("depend"))?.is_empty() {
            return Err(refused("another plugin it depends on"));
        }
        if get("load")?.is_some_and(|load| load != "POSTWORLD") {
            return Err(refused("a start before the worlds are loaded"));
        }
        // Without one, Bukkit changes the names of blocks and items for the plugin
        let api = need("api-version")?;
        let mut numbers = api.split('.').map(str::parse::<u32>);
        match (numbers.next(), numbers.next()) {
            (Some(Ok(1)), Some(Ok(13..))) | (Some(Ok(26..)), _) => {}
            _ => return Err(refused(format_args!("the api-version {api}"))),
        }

        let mut neighbours = Vec::new();
        for key in ["softdepend", "loadbefore"] {
            neighbours.extend(list(file.get(key))?);
        }

        let mut texts = Texts::default();
        for text in [&name, &version, &main] {
            texts.add(Some(text));
        }
        texts.add(get("description")?.as_deref());
        texts.add(get("prefix")?.as_deref());
        let mut authors: Vec<String> = get("author")?.into_iter().collect();
        authors.extend(list(file.get("authors"))?);
        texts.add_list(&authors);
        let commands = match file.get("commands") {
            None | Some(Value::Null) => &[],
            Some(Value::Map(commands)) => &**commands,
            Some(_) => return Err(refused("the commands in the plugin.yml")),
        };
        texts.add(Some(&commands.len().to_string()));
        for (name, command) in commands {
            if name.contains(':') || *name != name.to_lowercase() {
                return Err(refused(format_args!("the command {name}")));
            }
            if let Value::Map(entries) = command {
                for (key, _) in entries {
                    if !matches!(&**key, "description" | "usage" | "aliases") {
                        return Err(refused(format_args!("{key} of the command {name}")));
                    }
                }
            } else if *command != Value::Null {
                return Err(refused(format_args!("the command {name}")));
            }
            texts.add(Some(name));
            for key in ["description", "usage"] {
                let text = command.get(key).map_or(Ok(None), Value::text)?;
                texts.add(text.as_deref());
            }
            let aliases = list(command.get("aliases"))?;
            if aliases.iter().any(|alias| alias.contains([':', ' '])) {
                return Err(refused(format_args!("the aliases of the command {name}")));
            }
            texts.add_list(&aliases);
        }
        Ok(Self {
            name,
            version,
            main,
            neighbours,
            text: texts.finish()?,
        })
    }
}

/// A list, which can be a single text too.
fn list(value: Option<&Value>) -> Result<Vec<String>> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::List(items)) => {
            let texts = items.iter().map(|item| {
                item.text()?
                    .ok_or_else(|| refused("an empty place in a list"))
            });
            texts.collect()
        }
        Some(value) => Ok(value.text()?.into_iter().collect()),
    }
}

#[derive(Default)]
struct Texts {
    all: String,
    is_broken: bool,
}

impl Texts {
    fn add(&mut self, text: Option<&str>) {
        let text = text.unwrap_or("\u{1}");
        self.is_broken |= text.contains('\0');
        self.all.push_str(text);
        self.all.push('\0');
    }

    fn add_list(&mut self, texts: &[String]) {
        self.add(Some(&texts.len().to_string()));
        for text in texts {
            self.add(Some(text));
        }
    }

    fn finish(self) -> Result<String> {
        if self.is_broken {
            return Err(refused("special letters in the plugin.yml"));
        }
        Ok(self.all)
    }
}

/// Marks the main class, which the library makes one of.
pub fn reach_main(program: &mut Program<'_>, description: &Description) -> Result<()> {
    let name = description.main.replace('.', "/");
    let main = program.class(&name)?;
    let base = program.class(JAVA_PLUGIN)?;
    if program.info(main).known || !program.is_subclass(main, base) {
        return Err(refused("a main class that is no JavaPlugin"));
    }
    program.reach(main, "<init>", "()V")?;
    program.initialize(main)?;
    program.create(main)?;
    let numbers = program.class("[I")?;
    program.create(numbers)
}

/// Finds what handles events in a class that is created somewhere.
pub fn reach_listener(program: &mut Program<'_>, id: ClassId) -> Result<()> {
    let Some(listener) = program.known_class(LISTENER) else {
        return Ok(());
    };
    if program.info(id).known || !program.is_subclass(id, listener) {
        return Ok(());
    }
    let mut found: Vec<Handler> = Vec::new();
    let mut seen = Vec::new();
    for ancestor in program.ancestors(id) {
        let class = program.info(ancestor).class.clone();
        for method in &class.methods {
            let key = (method.name.clone(), method.desc.clone());
            let is_hidden = seen.contains(&key);
            seen.push(key);
            let Some(settings) = &method.event_handler else {
                continue;
            };
            // Bukkit looks at all methods of the class itself, and at what else is public
            if is_hidden
                || method.access & SYNTHETIC != 0
                || (ancestor != id && !method.is_public())
            {
                continue;
            }
            let place = format!("{}.{}", class.name.replace('/', "."), method.name);
            if class.access & INTERFACE != 0 || method.is_static() || method.is_abstract() {
                return Err(refused(format_args!("the event handler {place}")));
            }
            let event = method
                .desc
                .strip_prefix('(')
                .and_then(|desc| desc.strip_suffix(")V"));
            let event = event
                .map(class_of_desc)
                .filter(|event| !event.contains([';', '[']));
            let event = event.ok_or_else(|| refused(format_args!("the event handler {place}")))?;
            let (bridge, make_bridge) = bridge(program, event)?;
            let priority = PRIORITIES
                .iter()
                .position(|name| **name == *settings.priority);
            let priority = priority.ok_or_else(|| broken())? as i32;
            // Their order is that of a hash table in Bukkit
            if found
                .iter()
                .any(|other| other.bridge == bridge && other.priority == priority)
            {
                return Err(refused(format_args!(
                    "two handlers in one place, like {place}"
                )));
            }
            let method_id = if method.is_private() {
                Some(program.reach(ancestor, &method.name, &method.desc)?)
            } else {
                program.call(id, &method.name, &method.desc)?;
                None
            };
            found.push(Handler {
                class: id,
                name: method.name.to_string(),
                desc: method.desc.to_string(),
                method: method_id,
                bridge,
                make_bridge,
                priority,
                ignores_cancelled: settings.ignore_cancelled,
            });
        }
    }
    let first = program.handlers.len();
    program.handlers.extend(found);
    program.listeners.push((id, first..program.handlers.len()));
    Ok(())
}

/// The class of the library that knows an event, and what makes one of it.
fn bridge(program: &mut Program<'_>, event: &str) -> Result<(ClassId, MethodId)> {
    let unknown = || refused(format_args!("the event {}", event.replace('/', ".")));
    program.class(event)?;
    let name = event
        .rsplit('/')
        .next()
        .and_then(|name| name.strip_suffix("Event"));
    let name = format!("puffkin/event/{}Bridge", name.ok_or_else(unknown)?);
    let bridge = program.class(&name).map_err(|_| unknown())?;
    program.initialize(bridge)?;
    program.create(bridge)?;
    Ok((bridge, program.reach(bridge, "<init>", "()V")?))
}

/// Writes a native method of [`PLUGIN_CODE`].
pub fn write_native(mut builder: Builder<'_, '_>, name: &str) -> Result<Function> {
    let description = builder.module.program.description.ok_or_else(|| broken())?;
    let handlers = std::mem::take(&mut builder.module.program.handlers);
    let written = write_code(&mut builder, name, description, &handlers);
    builder.module.program.handlers = handlers;
    written?;
    Ok(builder.finish())
}

fn write_code(
    builder: &mut Builder<'_, '_>,
    name: &str,
    description: &Description,
    handlers: &[Handler],
) -> Result<()> {
    let by_handler = |value: fn(&Handler) -> i32| {
        let numbers = handlers.iter().enumerate();
        numbers
            .map(|(number, handler)| (vec![number as i32], value(handler)))
            .collect::<Vec<_>>()
    };
    let constants = match name {
        "description" => return builder.call(Aux::Text(description.text.as_str().into())),
        "create" => {
            let main = builder
                .module
                .program
                .class(&description.main.replace('.', "/"))?;
            let made = builder.local(crate::module::reference());
            builder.initialize(main)?;
            builder.new_object(main, made);
            builder.put([W::LocalGet(made)]);
            let make = builder.module.program.method_id(main, "<init>", "()V");
            builder.call(Aux::Method(make.ok_or_else(|| broken())?))?;
            builder.put([W::LocalGet(made)]);
            return Ok(());
        }
        "handlers" => return write_handlers(builder),
        "bridge" => {
            let cases = handlers.iter().enumerate();
            let cases = cases
                .map(|(number, handler)| (vec![number as i32], handler))
                .collect();
            Module::by_class(builder, &[W::LocalGet(0)], cases, |builder, handler| {
                let made = builder.local(crate::module::reference());
                builder.initialize(handler.bridge)?;
                builder.new_object(handler.bridge, made);
                builder.put([W::LocalGet(made)]);
                builder.call(Aux::Method(handler.make_bridge))?;
                builder.put([W::LocalGet(made), W::Return]);
                Ok(())
            })?;
            builder.put([W::RefNull(HeapType::Concrete(OBJECT_TYPE))]);
            return Ok(());
        }
        "handle" => {
            let cases = handlers.iter().enumerate();
            let cases = cases
                .map(|(number, handler)| (vec![number as i32], handler))
                .collect();
            return Module::by_class(builder, &[W::LocalGet(0)], cases, |builder, handler| {
                builder.put([W::LocalGet(1), W::LocalGet(2)]);
                let (name, desc) = (handler.name.as_str(), handler.desc.as_str());
                let call = (handler.class, name.into(), desc.into());
                builder.call(handler.method.map_or(Aux::Call(call), Aux::Method))?;
                builder.put([W::Return]);
                Ok(())
            });
        }
        "priority" => by_handler(|handler| handler.priority),
        "ignoresCancelled" => by_handler(|handler| i32::from(handler.ignores_cancelled)),
        _ => return Err(broken()),
    };
    Module::by_class(builder, &[W::LocalGet(0)], constants, |builder, value| {
        builder.put([W::I32Const(value), W::Return]);
        Ok(())
    })?;
    builder.put([W::I32Const(0)]);
    Ok(())
}

/// Gives the numbers of a listener's handlers as an array.
fn write_handlers(builder: &mut Builder<'_, '_>) -> Result<()> {
    let array = builder.module.program.class("[I")?;
    let array = builder.module.number(array);
    let make = |builder: &mut Builder<'_, '_>, numbers: std::ops::Range<usize>| {
        builder.put([W::I32Const(array), W::I32Const(0)]);
        let array_size = numbers.len() as u32;
        builder.put(numbers.map(|number| W::I32Const(number as i32)));
        builder.put([
            W::ArrayNewFixed {
                array_type_index: raw_type(Element::Int),
                array_size,
            },
            W::StructNew(array_type(Element::Int)),
        ]);
    };
    let listeners = builder.module.program.listeners.clone().into_iter();
    let cases = listeners
        .map(|(id, numbers)| (vec![builder.module.number(id)], numbers))
        .collect();
    Module::by_class(builder, &Module::number_of(0), cases, |builder, numbers| {
        make(builder, numbers);
        builder.put([W::Return]);
        Ok(())
    })?;
    make(builder, 0..0);
    Ok(())
}
