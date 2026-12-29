use puffkin_plugin_runtime::{failure_message, failure_reason};
use std::{
    any::Any,
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::Duration,
};
use thiserror::Error;

use crate::{
    concurrent_store::{CallProgress, LegacyCall, LegacyStore},
    scheduler::TaskScheduler,
};

/// How long the server stands still for a callback that only waits for something outside it.
const OUTSIDE_WAIT_LIMIT: Duration = Duration::from_secs(1);

/// The same for a handler that cannot change its event. It only has to be longer than the short
/// waits inside the server, such as for a lock.
const NOTIFICATION_WAIT_LIMIT: Duration = Duration::from_millis(50);

#[derive(Error, Debug)]
pub enum PluginInitError {
    #[error("Engine creation failed: {0}")]
    EngineCreationFailed(wasmtime::Error),
    #[error("Failed to setup linker: {0}")]
    LinkerSetupFailed(wasmtime::Error),
    #[error("Could not identify the plugin API version (does not export puffkin:plugin/metadata?)")]
    UnknownApiVersion(),
    #[error("Plugin is built against an unsupported version of the API: {0}")]
    UnsupportedApiVersion(String),
    #[error("Plugin was built against a different iteration of the API: {0}")]
    ApiMismatch(wasmtime::Error),
    #[error("Failed to read plugin file: {0}")]
    FileReadFailed(std::io::Error),
    #[error("Failed to load plugin as component: {0}")]
    ComponentNewFailed(wasmtime::Error),
    #[error("Failed to create cache data for plugin: {0}")]
    ComponentCacheSerializeFailed(wasmtime::Error),
    #[error("Failed to write cache file for plugin: {0}")]
    ComponentCacheWriteFailed(std::io::Error),
    #[error("Failed to instantiate plugin: {0}")]
    InstantiationFailed(wasmtime::Error),
    #[error("Calling `init_plugin` failed: {}", failure_message(.0))]
    CallInitPluginFailed(wasmtime::Error),
    #[error("Calling `get_metadata` failed: {}", failure_message(.0))]
    CallGetMetadataFailed(wasmtime::Error),
    #[error(
        "Invalid plugin name {0:?}: only ASCII letters, digits, '_' and '-' are allowed (max 64)"
    )]
    InvalidPluginName(String),
    #[error("Failed to get absolute path: {0}")]
    PathResolutionFailed(std::io::Error),
    #[error("Failed to create cache: {0}")]
    CacheCreationFailed(wasmtime::Error),
}

/// What a plugin component declares at its top level, read without compiling it.
///
/// The metadata interface identifies the API version before the component is compiled.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct ComponentNames {
    /// The version of the exported `puffkin:plugin/metadata` interface, such as `0.2.1`.
    pub metadata_version: Option<String>,
    /// The guest binding language inferred from the WebAssembly `producers` custom section.
    pub binding_language: Option<String>,
}

/// Scans the top-level imports and exports of a component binary, along with any `producers`
/// custom sections used to identify the guest binding language.
///
/// # Errors
/// Returns [`PluginInitError::ComponentNewFailed`] when the bytes are not a valid component.
pub fn scan_component_names(wasm_bytes: &[u8]) -> Result<ComponentNames, PluginInitError> {
    let malformed = |error: wasmparser::BinaryReaderError| {
        PluginInitError::ComponentNewFailed(wasmtime::Error::msg(error.to_string()))
    };
    let mut names = ComponentNames::default();
    let mut language_detector = LanguageDetector::default();
    // Nested components and modules repeat the same section kinds; only depth 0 is the plugin.
    let mut depth = 0usize;
    for payload in wasmparser::Parser::new(0).parse_all(wasm_bytes) {
        match payload.map_err(malformed)? {
            wasmparser::Payload::ModuleSection { .. }
            | wasmparser::Payload::ComponentSection { .. } => depth += 1,
            wasmparser::Payload::End(_) => depth = depth.saturating_sub(1),
            wasmparser::Payload::ComponentExportSection(exports) if depth == 0 => {
                for export in exports {
                    let name = export.map_err(malformed)?.name.full_name();
                    if let Some(version) = name.strip_prefix("puffkin:plugin/metadata@") {
                        names.metadata_version = Some(version.to_owned());
                    }
                }
            }
            wasmparser::Payload::CustomSection(section) => {
                if let wasmparser::KnownCustom::Producers(producers) = section.as_known() {
                    language_detector.observe_section(producers);
                }
            }
            _ => {}
        }
    }
    names.binding_language = language_detector.finish();
    Ok(names)
}

/// The custom section that holds a plugin's data pack as a ZIP file.
const DATA_PACK_SECTION: &str = "puffkin:datapack";

/// The zipped data pack in a plugin component, wherever a toolchain placed the section.
#[must_use]
pub fn data_pack(wasm_bytes: &[u8]) -> Option<&[u8]> {
    wasmparser::Parser::new(0)
        .parse_all(wasm_bytes)
        .find_map(|payload| match payload {
            Ok(wasmparser::Payload::CustomSection(section))
                if section.name() == DATA_PACK_SECTION =>
            {
                Some(section.data())
            }
            _ => None,
        })
}

#[derive(Default)]
struct LanguageDetector {
    best: Option<(u8, String)>,
    saw_cpp: bool,
}

impl LanguageDetector {
    fn observe_section(&mut self, producers: wasmparser::ProducersSectionReader<'_>) {
        let mut section_has_rust = false;
        let mut section_candidates: Vec<(u8, String)> = Vec::new();

        for field in producers.into_iter().flatten() {
            for value in field.values.into_iter().flatten() {
                match field.name {
                    "processed-by" | "sdk" => {
                        if let Some((priority, lang)) = Self::classify_tool(value.name) {
                            if lang == "rust" {
                                section_has_rust = true;
                            } else if lang == "cpp" {
                                self.saw_cpp = true;
                            }
                            section_candidates.push((priority, lang.to_owned()));
                        }
                    }
                    "language" => {
                        if let Some((priority, lang)) = Self::classify_language(value.name) {
                            if lang == "rust" {
                                section_has_rust = true;
                            } else if lang == "cpp" {
                                self.saw_cpp = true;
                            }
                            section_candidates.push((priority, lang));
                        }
                    }
                    _ => {}
                }
            }
        }

        for (priority, lang) in section_candidates {
            // Rust on WASI links `wasi-libc` (compiled in C) into the same core module, so a C entry
            // inside a section that also declares Rust is from libc rather than a C guest plugin.
            if section_has_rust && lang == "c" && priority < 3 {
                continue;
            }
            if self.best.as_ref().is_none_or(|(p, _)| priority > *p) {
                self.best = Some((priority, lang));
            }
        }
    }

    fn classify_tool(tool: &str) -> Option<(u8, &'static str)> {
        let lower = tool.trim().to_ascii_lowercase();
        if lower.contains("componentize-py") {
            Some((4, "python"))
        } else if lower.contains("componentize-js")
            || lower.contains("componentizejs")
            || lower == "jco"
            || lower.contains("starlingmonkey")
        {
            Some((4, "javascript"))
        } else if lower.contains("componentize-dotnet") || lower.contains("wit-bindgen-csharp") {
            Some((4, "csharp"))
        } else if lower.contains("wit-bindgen-go") || lower == "tinygo" {
            Some((4, "go"))
        } else if lower.contains("wit-bindgen-moonbit") {
            Some((4, "moonbit"))
        } else if lower.contains("wit-bindgen-teavm-java") {
            Some((4, "java"))
        } else if lower.contains("wit-bindgen-c") {
            Some((3, "c"))
        } else if lower.contains("wit-bindgen-rust") || lower.contains("cargo-component") {
            Some((3, "rust"))
        } else if lower == "clang++" {
            Some((2, "cpp"))
        } else if lower == "clang" {
            Some((1, "c"))
        } else if lower == "rustc" {
            Some((1, "rust"))
        } else {
            None
        }
    }

    fn classify_language(language: &str) -> Option<(u8, String)> {
        let lower = language.trim().to_ascii_lowercase();
        match lower.as_str() {
            "" | "wat" => None,
            "rust" => Some((1, "rust".to_owned())),
            "c_plus_plus" | "c++" | "cpp" => Some((2, "cpp".to_owned())),
            "c" => Some((2, "c".to_owned())),
            "c#" | "csharp" => Some((4, "csharp".to_owned())),
            "javascript" | "js" => Some((4, "javascript".to_owned())),
            "typescript" | "ts" => Some((4, "typescript".to_owned())),
            "python" | "py" => Some((4, "python".to_owned())),
            "go" | "golang" => Some((4, "go".to_owned())),
            other => Some((4, other.to_owned())),
        }
    }

    fn finish(self) -> Option<String> {
        self.best.map(|(_, lang)| {
            if lang == "c" && self.saw_cpp {
                "cpp".to_owned()
            } else {
                lang
            }
        })
    }
}

/// A callback of a plugin that server code waits for, with its handler id.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Callback {
    Event(u32, &'static str),
    /// An event handler that cannot change the event.
    Notification(u32, &'static str),
    Command(u32),
    CommandSuggestion(u32),
    MobGoal(u32),
}

impl fmt::Display for Callback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Event(_, event) | Self::Notification(_, event) => {
                write!(f, "its handler of {event}")
            }
            Self::Command(_) => f.write_str("a command"),
            Self::CommandSuggestion(_) => f.write_str("a command suggestion"),
            Self::MobGoal(_) => f.write_str("a mob goal"),
        }
    }
}

pub struct WasmPlugin {
    /// Set when the plugin loads.
    pub name: OnceLock<String>,
    /// The guest exports of the plugin, as generated for `api_version`.
    pub plugin_instance: Arc<dyn Any + Send + Sync>,
    pub api_version: String,
    pub binding_language: Option<String>,
    pub store: LegacyStore,
    pub task_scheduler: Arc<TaskScheduler>,
    /// The latest call of each callback that the server went on without.
    pub left_behind: Mutex<HashMap<Callback, CallProgress>>,
}

impl WasmPlugin {
    /// Waits for `call`, but not for long if it only waits for something outside the server.
    /// Returns nothing if the server has to go on without it. Its result then goes to `late`.
    ///
    /// A callback whose last call still waits gets no more time, so one that always waits does
    /// not hold up the server again and again.
    pub async fn finish_in_time<R: Send + 'static>(
        &self,
        callback: Callback,
        call: LegacyCall<R>,
        late: impl FnOnce(wasmtime::Result<R>) + Send + 'static,
    ) -> Option<wasmtime::Result<R>> {
        let still_waits = self
            .left_behind()
            .get(&callback)
            .is_some_and(|earlier| !earlier.has_ended());
        let is_notification = matches!(callback, Callback::Notification(..));
        let limit = if still_waits {
            Duration::ZERO
        } else if is_notification {
            NOTIFICATION_WAIT_LIMIT
        } else {
            OUTSIDE_WAIT_LIMIT
        };
        let progress = call.progress();
        let call = match call.result_within(limit).await {
            Ok(result) => return Some(result),
            Err(call) => call,
        };
        self.left_behind().insert(callback, progress);
        if !still_waits && !is_notification {
            let name = self.display_name();
            tracing::warn!(
                "Plugin {name} waits for something outside the server in {callback}, going on without it"
            );
        }
        drop(tokio::spawn(async move { late(call.result().await) }));
        None
    }

    /// Logs that a call failed. `callback` tells what the plugin was doing.
    pub fn log_failure(&self, callback: impl fmt::Display, error: &wasmtime::Error) {
        let name = self.display_name();
        let reason = failure_reason(error);
        tracing::error!("Plugin {name} failed in {callback}: {reason}");
    }

    fn display_name(&self) -> &str {
        self.name.get().map_or("unknown", String::as_str)
    }

    fn left_behind(&self) -> std::sync::MutexGuard<'_, HashMap<Callback, CallProgress>> {
        self.left_behind
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The guest exports of this plugin.
    ///
    /// # Panics
    /// Panics when `T` is not the type generated for this plugin's API version.
    #[must_use]
    pub fn instance<T: 'static>(&self) -> &T {
        self.plugin_instance
            .downcast_ref()
            .unwrap_or_else(|| panic!("Unexpected plugin version in host path."))
    }
}

impl Drop for WasmPlugin {
    fn drop(&mut self) {
        self.store.discard();
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex, OnceLock},
    };

    use tokio::{
        sync::{Semaphore, mpsc},
        time::Instant,
    };
    use wasm_encoder::{ComponentBuilder, CustomSection, Module, ProducersField, ProducersSection};
    use wasmtime::{
        Config, Engine, Store,
        component::{Component, Linker, TypedFunc},
    };

    use super::{
        Callback, NOTIFICATION_WAIT_LIMIT, OUTSIDE_WAIT_LIMIT, WasmPlugin, data_pack,
        scan_component_names,
    };
    use crate::{
        concurrent_store::{LegacyCall, LegacySyncReentry, TokioSpawner, start_legacy_store},
        scheduler::TaskScheduler,
        state::PluginHostState,
    };

    /// A plugin whose `run` waits for one permit of `answers`.
    async fn waiting_plugin(answers: Arc<Semaphore>) -> (WasmPlugin, TypedFunc<(), ()>) {
        const GUEST: &str = r#"
            (component
                (import "host" (func $host async))
                (core func $lowered (canon lower (func $host)))
                (core module $guest
                    (import "" "host" (func $host))
                    (func (export "run") call $host))
                (core instance $instance (instantiate $guest
                    (with "" (instance (export "host" (func $lowered))))))
                (func (export "run") async (canon lift (core func $instance "run"))))
        "#;
        let mut config = Config::new();
        config.wasm_component_model_async(true);
        config.concurrency_support(true);
        let engine = Engine::new(&config).unwrap();
        let mut linker = Linker::<PluginHostState>::new(&engine);
        linker
            .root()
            .func_wrap_concurrent("host", move |_, ()| {
                let answers = Arc::clone(&answers);
                Box::pin(async move {
                    answers.acquire().await?.forget();
                    Ok(())
                })
            })
            .unwrap();
        let mut store = Store::new(&engine, PluginHostState::new());
        let instance = linker
            .instantiate_async(&mut store, &Component::new(&engine, GUEST).unwrap())
            .await
            .unwrap();
        let run = instance.get_typed_func(&mut store, "run").unwrap();
        let spawner = Arc::new(TokioSpawner::new(tokio::runtime::Handle::current()));
        let store = start_legacy_store(store, LegacySyncReentry::new(), spawner)
            .await
            .unwrap();
        let plugin = WasmPlugin {
            name: OnceLock::new(),
            plugin_instance: Arc::new(()),
            api_version: String::new(),
            binding_language: None,
            store,
            task_scheduler: Arc::new(TaskScheduler::new()),
            left_behind: Mutex::new(HashMap::new()),
        };
        (plugin, run)
    }

    async fn call(plugin: &WasmPlugin, run: TypedFunc<(), ()>) -> LegacyCall<()> {
        plugin
            .store
            .start_guest_call(None, move |mut guest| {
                Box::pin(async move { guest.call(run, ()).await })
            })
            .await
            .unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn a_callback_that_still_waits_holds_up_the_server_only_once() {
        let answers = Arc::new(Semaphore::new(0));
        let (plugin, run) = waiting_plugin(Arc::clone(&answers)).await;
        let (late_sender, mut late) = mpsc::unbounded_channel();
        let finish = async |callback| {
            let late_sender = late_sender.clone();
            let started = Instant::now();
            let result = plugin
                .finish_in_time(callback, call(&plugin, run).await, move |result| {
                    let _ = late_sender.send(result);
                })
                .await;
            (result.map(|result| result.is_ok()), started.elapsed())
        };

        let (result, waited) = finish(Callback::Command(1)).await;
        assert_eq!(result, None);
        assert!(waited >= OUTSIDE_WAIT_LIMIT);
        let (result, waited) = finish(Callback::Command(1)).await;
        assert_eq!(result, None);
        assert!(waited < NOTIFICATION_WAIT_LIMIT);
        let (result, waited) = finish(Callback::Command(2)).await;
        assert_eq!(result, None);
        assert!(waited >= OUTSIDE_WAIT_LIMIT);
        let (result, waited) = finish(Callback::Notification(3, "")).await;
        assert_eq!(result, None);
        assert!(waited >= NOTIFICATION_WAIT_LIMIT && waited < OUTSIDE_WAIT_LIMIT);

        answers.add_permits(4);
        for _ in 0..4 {
            assert!(late.recv().await.unwrap().is_ok());
        }
        answers.add_permits(1);
        assert_eq!(finish(Callback::Command(1)).await.0, Some(true));
    }

    fn module_with_producers(languages: &[&str], tools: &[&str]) -> Module {
        let mut producers = ProducersSection::new();
        if !languages.is_empty() {
            let mut field = ProducersField::new();
            for &lang in languages {
                field.value(lang, "1.0");
            }
            producers.field("language", &field);
        }
        if !tools.is_empty() {
            let mut field = ProducersField::new();
            for &tool in tools {
                field.value(tool, "1.0");
            }
            producers.field("processed-by", &field);
        }
        let mut module = Module::new();
        module.section(&producers);
        module
    }

    fn component_with_modules(modules: &[Module]) -> Vec<u8> {
        let mut component = ComponentBuilder::default();
        for module in modules {
            component.core_module(None, module);
        }
        component.finish()
    }

    #[test]
    fn data_pack_is_found_in_a_nested_module() {
        let mut module = module_with_producers(&["Rust"], &[]);
        assert_eq!(
            data_pack(&component_with_modules(std::slice::from_ref(&module))),
            None
        );
        module.section(&CustomSection {
            name: "puffkin:datapack".into(),
            data: b"zip".as_slice().into(),
        });
        let component = component_with_modules(&[Module::new(), module]);
        assert_eq!(data_pack(&component), Some(b"zip".as_slice()));
    }

    #[test]
    fn scan_detects_binding_languages_from_producers_sections() {
        // Rust module linking wasi-libc (which adds C alongside Rust in the same module)
        let rust_module =
            module_with_producers(&["C", "Rust"], &["clang", "rustc", "wit-bindgen-rust"]);
        let bytes = component_with_modules(&[rust_module]);
        assert_eq!(
            scan_component_names(&bytes)
                .unwrap()
                .binding_language
                .as_deref(),
            Some("rust")
        );

        // Go guest module paired with a Rust WASI preview1 adapter module
        let go_module = module_with_producers(&["Go"], &["tinygo", "wit-bindgen-go"]);
        let adapter_module = module_with_producers(&["C", "Rust"], &["rustc"]);
        let bytes = component_with_modules(&[go_module, adapter_module.clone()]);
        assert_eq!(
            scan_component_names(&bytes)
                .unwrap()
                .binding_language
                .as_deref(),
            Some("go")
        );

        // Python guest componentized with CPython (C) and a Rust adapter
        let py_module = module_with_producers(&["C"], &["clang", "componentize-py"]);
        let bytes = component_with_modules(&[py_module, adapter_module.clone()]);
        assert_eq!(
            scan_component_names(&bytes)
                .unwrap()
                .binding_language
                .as_deref(),
            Some("python")
        );

        // JavaScript guest componentized with StarlingMonkey (C++) and a Rust adapter
        let js_module = module_with_producers(&["C_plus_plus"], &["ComponentizeJS"]);
        let bytes = component_with_modules(&[js_module, adapter_module.clone()]);
        assert_eq!(
            scan_component_names(&bytes)
                .unwrap()
                .binding_language
                .as_deref(),
            Some("javascript")
        );

        // C++ guest using wit-bindgen-c paired with a Rust WASI adapter
        let cpp_module = module_with_producers(&["C_plus_plus"], &["clang++", "wit-bindgen-c"]);
        let bytes = component_with_modules(&[cpp_module, adapter_module]);
        assert_eq!(
            scan_component_names(&bytes)
                .unwrap()
                .binding_language
                .as_deref(),
            Some("cpp")
        );
    }

    #[test]
    fn scan_rejects_bytes_that_are_not_a_component() {
        assert!(scan_component_names(b"not wasm").is_err());
    }
}
