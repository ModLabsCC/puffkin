use std::{
    fmt::Write,
    io::{Cursor, Read},
    sync::{Arc, Mutex},
};

use wasmtime::{Config, Engine, Linker, Store};

use super::*;
use crate::module::Aux;

/// `tests/programs`, `tests/bukkit` and `tests/host`, compiled.
const CLASSES: &[u8] = include_bytes!("../tests/classes.jar");
/// The library's class whose native methods the test host has itself.
const HOST: &str = "puffkin/Host";

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn classes() -> Result<Files, Box<dyn std::error::Error>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(CLASSES))?;
    let mut classes = Files::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let name = file.name()?.into_owned();
        if let Some(class) = name.strip_suffix(".class") {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            classes.insert(class.to_owned(), bytes);
        }
    }
    Ok(classes)
}

fn plugin(main: &str) -> Result<Plugin, Box<dyn std::error::Error>> {
    let text = format!("name: Test\nversion: 1\nmain: {main}\napi-version: '26.1'\n");
    Ok(Plugin {
        classes: classes()?,
        description: plugin::Description::read(&text)?,
    })
}
/// Converts a program to a plain module that exports its `main`.
fn compile(converter: &mut Converter, main: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut classes = classes()?;
    let host = classes.remove(HOST).ok_or("no host")?;
    converter.library.insert(HOST.to_owned(), host);
    let mut program = Program::new(&converter.library, &classes, &converter.absent, None);
    for (name, desc) in HELPERS {
        program.reach_member(VM, name, desc)?;
    }
    let main_method = program.reach_member(main, "main", "()V")?;
    let class = program.class(main)?;
    program.initialize(class)?;
    program.follow()?;
    let mut imports = Vec::new();
    let mut natives = Vec::new();
    for (index, method) in program.methods.iter().enumerate() {
        if &**program.info(method.class).name() == HOST {
            let result = method.signature.result_kind();
            natives.push((program::MethodId(index), imports.len() as u32));
            imports.push(Import {
                module: "host".to_owned(),
                name: method.name.to_string(),
                parameters: method
                    .signature
                    .kinds()
                    .into_iter()
                    .map(module::value_type)
                    .collect(),
                results: result.into_iter().map(module::value_type).collect(),
            });
        }
    }
    let mut module = Module::new(program, imports);
    for (method, import) in natives {
        module.bind(Aux::Method(method), import);
    }
    let kind = module.method_type(main_method);
    let mut builder = function::Builder::new(&mut module, 0);
    builder.initialize(class)?;
    builder.call(Aux::Method(main_method))?;
    let function = builder.finish();
    let function = module.add(kind, Some(function));
    module.write_functions()?;
    Ok(module.encode(&[("main".to_owned(), function)], |_| {})?)
}

/// Runs a program of `tests/programs`, whose text file has what it prints on a real Java.
fn check_program(main: &str, expected: &str) -> TestResult {
    let wasm = compile(&mut Converter::new()?, main)?;
    let mut config = Config::new();
    config.wasm_gc(true).wasm_exceptions(true);
    let engine = Engine::new(&config)?;
    let printed = Arc::new(Mutex::new(String::new()));
    let mut linker = Linker::new(&engine);
    let sink = Arc::clone(&printed);
    linker.func_wrap("host", "put", move |letter: i32| {
        let mut sink = sink.lock().map_err(|_| wasmtime::Error::msg("poisoned"))?;
        match u8::try_from(letter) {
            Ok(b'\\') => sink.push_str("\\u005c"),
            Ok(letter @ (b' '..=b'~' | b'\n')) => sink.push(char::from(letter)),
            _ => write!(sink, "\\u{letter:04x}")?,
        }
        Ok(())
    })?;
    linker.func_wrap("host", "random", || 4i64)?;
    let mut store = Store::new(&engine, ());
    let module = wasmtime::Module::new(&engine, &wasm)?;
    let instance = linker.instantiate(&mut store, &module)?;
    let main = instance.get_typed_func::<(), ()>(&mut store, "main")?;
    main.call(&mut store, ())?;
    let printed = printed.lock().map_err(|_| "poisoned")?;
    for (number, (printed, expected)) in printed.lines().zip(expected.lines()).enumerate() {
        assert_eq!(printed, expected, "line {}", number + 1);
    }
    assert_eq!(printed.lines().count(), expected.lines().count());
    Ok(())
}

#[test]
fn basics_run_as_in_java() -> TestResult {
    check_program("First", include_str!("../tests/programs/First.txt"))
}

#[test]
fn language_runs_as_in_java() -> TestResult {
    check_program("Language", include_str!("../tests/programs/Language.txt"))
}

#[test]
fn lists_run_as_in_java() -> TestResult {
    check_program("Lists", include_str!("../tests/programs/Lists.txt"))
}

#[test]
fn maps_run_as_in_java() -> TestResult {
    check_program("Maps", include_str!("../tests/programs/Maps.txt"))
}

#[test]
fn texts_run_as_in_java() -> TestResult {
    check_program("Texts", include_str!("../tests/programs/Texts.txt"))
}

/// Fails when the plugin interface changed in a way the library has to follow.
#[test]
fn whole_library_fits_the_interface() -> TestResult {
    let converter = Converter::new()?;
    let mut names: Vec<&String> = converter.library.keys().collect();
    names.sort();
    converter.convert_with(&plugin("Sample")?, |program| {
        for name in names {
            let id = program.class(name)?;
            let class = program.info(id).class.clone();
            for method in class.methods.iter().filter(|method| method.code.is_some()) {
                program.reach(id, &method.name, &method.desc)?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

#[test]
fn unknown_parts_are_refused() -> TestResult {
    let converter = Converter::new()?;
    for (main, reason) in [
        ("Unfit$Threads", "java.lang.Thread"),
        ("Unfit$Reflection", "java.lang.Class.forName"),
        ("Unfit$Files", "java.io.File"),
        ("Unfit$Events", "PlayerMoveEvent"),
        ("Unfit$Generator", "getDefaultWorldGenerator"),
    ] {
        let refusal = converter.convert(&plugin(main)?).err();
        let refusal = refusal.ok_or_else(|| format!("{main} was converted"))?;
        assert!(refusal.0.contains(reason), "{main}: {refusal}");
    }
    Ok(())
}
