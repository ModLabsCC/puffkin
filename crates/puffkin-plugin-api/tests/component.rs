//! Builds the fixture in `tests/fixture` into a component and runs it on Wasmtime
//!
//! The fixture is compiled for `wasm32-wasip3`, so the first run needs
//! `rustup target add wasm32-wasip3`

// The Android emulator job has no cargo to build the fixture with
#![cfg(not(target_os = "android"))]
#![expect(
    clippy::expect_used,
    reason = "test setup failures should stop the test"
)]

use std::{
    path::PathBuf,
    process::Command,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use tokio::sync::{Notify, oneshot};
use wasmtime::{
    Config, Engine, Store,
    component::{
        Accessor, Component, Func, Instance, Linker, Resource, ResourceType, Val,
        types::ComponentItem,
    },
};

const METADATA_INSTANCE: &str = "puffkin:plugin/metadata@0.2.1";
const GAMETEST_INSTANCE: &str = "puffkin:plugin/gametest-callbacks@0.2.1";
const IPC_INSTANCE: &str = "puffkin:plugin/ipc@0.2.1";
const SCHEDULER_INSTANCE: &str = "puffkin:plugin/scheduler@0.2.1";

const ASYNC_CALLBACKS: [&str; 13] = [
    "on-load",
    "on-unload",
    "handle-event",
    "handle-command",
    "handle-command-suggestion",
    "handle-task",
    "handle-ipc-message",
    "handle-ai-goal-can-start",
    "handle-ai-goal-should-continue",
    "handle-ai-goal-start",
    "handle-ai-goal-tick",
    "handle-ai-goal-stop",
    "handle-generate-phase",
];

fn fixture_path() -> &'static PathBuf {
    static FIXTURE: OnceLock<PathBuf> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let target_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("component-fixture");
        let status = Command::new(env!("CARGO"))
            .args([
                "build",
                "--package",
                "puffkin-plugin-api",
                "--locked",
                "--example",
                "component_fixture",
                "--target",
                "wasm32-wasip3",
                "--target-dir",
            ])
            .arg(&target_dir)
            .status()
            .expect("failed to run cargo to build the fixture");
        assert!(status.success(), "building the fixture component failed");
        target_dir.join("wasm32-wasip3/debug/examples/component_fixture.wasm")
    })
}

/// Compiled once, because that takes most of the time of these tests
fn fixture() -> &'static (Engine, Component) {
    static COMPILED: OnceLock<(Engine, Component)> = OnceLock::new();
    COMPILED.get_or_init(|| {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.wasm_component_model_async(true);
        config.concurrency_support(true);
        let engine = Engine::new(&config).expect("failed to create the Wasmtime engine");
        let component = Component::from_file(&engine, fixture_path())
            .expect("the built fixture is not a valid component");
        (engine, component)
    })
}

fn instance_funcs(
    engine: &Engine,
    component: &Component,
    instance: &str,
    imports: bool,
) -> Vec<(String, bool)> {
    let ty = component.component_type();
    let mut items: Box<dyn Iterator<Item = (&str, ComponentItem)>> = if imports {
        Box::new(ty.imports(engine).map(|(name, item)| (name, item.ty)))
    } else {
        Box::new(ty.exports(engine).map(|(name, item)| (name, item.ty)))
    };
    let Some((_, ComponentItem::ComponentInstance(instance))) =
        items.find(|(name, _)| *name == instance)
    else {
        return Vec::new();
    };
    instance
        .exports(engine)
        .filter_map(|(name, item)| match item.ty {
            ComponentItem::ComponentFunc(func) => Some((name.to_string(), func.async_())),
            _ => None,
        })
        .collect()
}

/// Each version of Rust brings its own version of WASI, and so do the crates
fn imported_versions(engine: &Engine, component: &Component, interface: &str) -> Vec<String> {
    let ty = component.component_type();
    let is_version = |name: &str| {
        name.strip_prefix(interface)
            .is_some_and(|version| version.starts_with('@'))
    };
    ty.imports(engine)
        .map(|(name, _)| name)
        .filter(|name| is_version(name))
        .map(ToOwned::to_owned)
        .collect()
}

fn is_async(funcs: &[(String, bool)], name: &str) -> bool {
    funcs
        .iter()
        .find(|(candidate, _)| candidate == name)
        .map(|(_, is_async)| *is_async)
        .expect("the function is missing from the component type")
}

#[test]
fn component_declares_the_mixed_v0_2_world() {
    let (engine, component) = fixture();
    let ty = component.component_type();

    for name in ASYNC_CALLBACKS {
        let export = ty.get_export(engine, name).map(|export| export.ty);
        assert!(
            matches!(export, Some(ComponentItem::ComponentFunc(func)) if func.async_()),
            "{name} should be an async export"
        );
    }

    // Edits go through the borrowed event resource, so nothing is returned to the host
    let handle_event = ty
        .get_export(engine, "handle-event")
        .map(|export| export.ty);
    assert!(
        matches!(handle_event, Some(ComponentItem::ComponentFunc(func)) if func.results().len() == 0),
        "handle-event should return nothing"
    );

    let init = ty.get_export(engine, "init-plugin").map(|export| export.ty);
    assert!(
        matches!(init, Some(ComponentItem::ComponentFunc(func)) if !func.async_()),
        "bootstrap initialization should stay synchronous"
    );

    // Metadata and the non-async GameTest callbacks keep their synchronous signatures
    let metadata = instance_funcs(engine, component, METADATA_INSTANCE, false);
    assert!(
        !is_async(&metadata, "get-metadata"),
        "get-metadata should stay synchronous"
    );
    let gametest = instance_funcs(engine, component, GAMETEST_INSTANCE, false);
    assert!(
        is_async(&gametest, "invoke-async-test"),
        "invoke-async-test should be async"
    );
    for sync in [
        "invoke-void",
        "invoke-test",
        "invoke-block-predicate",
        "invoke-entity-predicate",
    ] {
        assert!(!is_async(&gametest, sync), "{sync} should stay synchronous");
    }

    // The fixture imports one async host function and one synchronous one
    let ipc = instance_funcs(engine, component, IPC_INSTANCE, true);
    assert!(
        is_async(&ipc, "send-ipc-message"),
        "send-ipc-message should be an async import"
    );
    let scheduler = instance_funcs(engine, component, SCHEDULER_INSTANCE, true);
    assert!(
        !is_async(&scheduler, "cancel-task"),
        "cancel-task should be a synchronous import"
    );
}

/// Only the bytes: the host's own tests cover how it finds and reads the section.
#[test]
fn component_carries_the_data_pack() {
    let component = std::fs::read(fixture_path()).expect("failed to read the fixture");
    let contains = |needle: &[u8]| {
        component
            .windows(needle.len())
            .filter(|window| *window == needle)
            .count()
    };
    assert_eq!(contains(b"puffkin:datapack"), 1);
    // Once in the local header and once in the central directory of the ZIP
    assert_eq!(contains(b"data/fixture/function/hello.mcfunction"), 2);
}

#[derive(Default)]
struct State {
    ids: std::sync::Mutex<std::collections::BTreeMap<&'static str, Vec<u32>>>,
    // The message of the chat event being dispatched, and how often a handler wrote it back
    chat: std::sync::Mutex<(String, u32)>,
    calls: std::sync::Mutex<Vec<String>>,
    texts: std::sync::Mutex<Vec<String>>,
    custom_data: std::sync::Mutex<Option<Val>>,
    cancelled_tasks: AtomicU32,
    ender_chest_slots: std::sync::Mutex<Vec<(u8, bool)>>,
    items: std::sync::Mutex<Vec<String>>,
    // What the menu test clicks or answers, and whether its player is on Bedrock
    click: std::sync::Mutex<(Option<u64>, &'static str, i16)>,
    answer: std::sync::Mutex<(u32, Option<&'static str>)>,
    is_bedrock: std::sync::atomic::AtomicBool,
    has_left: std::sync::atomic::AtomicBool,
    // The Java version of the player, and the button of a dialog they press with what they typed
    java_version: std::sync::Mutex<&'static str>,
    button: std::sync::Mutex<(String, &'static str)>,
    // Whether the use of an item was cancelled
    is_cancelled: std::sync::atomic::AtomicBool,
    // Signals that the guest entered the host import and is now waiting on it
    entered: Notify,
    // Held by the host import until the test lets the awaited work finish
    release: std::sync::Mutex<Option<oneshot::Receiver<()>>>,
}

impl State {
    fn add_id(&self, kind: &'static str, id: u32) {
        let mut ids = self.ids.lock().expect("ids");
        ids.entry(kind).or_default().push(id);
    }

    fn id(&self, kind: &str, index: usize) -> u32 {
        self.ids.lock().expect("ids")[kind][index]
    }

    fn record(&self, call: impl Into<String>) {
        self.calls.lock().expect("calls").push(call.into());
    }

    fn take_calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().expect("calls"))
    }
}

async fn instantiate(
    engine: &Engine,
    component: &Component,
    state: State,
) -> (Store<Arc<State>>, Instance) {
    let state = Arc::new(state);
    let mut store = Store::new(engine, Arc::clone(&state));
    let mut linker = Linker::<Arc<State>>::new(engine);

    linker
        .instance(SCHEDULER_INSTANCE)
        .expect("failed to define the scheduler import instance")
        .func_wrap("cancel-task", |store, (_task,): (u32,)| {
            store.data().cancelled_tasks.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .expect("failed to define cancel-task");

    // The reply is produced only after the test releases the host side, so the guest has to
    // suspend at its await and resume when the host completes the import
    linker
        .instance(IPC_INSTANCE)
        .expect("failed to define the ipc import instance")
        .func_wrap_concurrent(
            "send-ipc-message",
            |accessor: &Accessor<Arc<State>>, (recipient, mut message): (String, Vec<u8>)| {
                Box::pin(async move {
                    let state = accessor.with(|mut store| Arc::clone(store.data_mut()));
                    if recipient == "closed" {
                        state.record("on_close");
                    }
                    if recipient.starts_with("answers") {
                        state.record(recipient.clone());
                    }
                    if recipient == "slow" {
                        let release = state
                            .release
                            .lock()
                            .expect("release lock was poisoned")
                            .take()
                            .expect("only one send should wait on the release");
                        state.entered.notify_one();
                        release.await.expect(
                            "the test dropped the release sender before the host import finished",
                        );
                    }
                    message.extend_from_slice(b"!");
                    Ok((Ok::<_, ()>(Ok::<_, String>(message)),))
                })
            },
        )
        .expect("failed to define send-ipc-message");

    // Recipe builders use HashMap; a deterministic WASI hash seed keeps the fixture reproducible.
    for name in imported_versions(engine, component, "wasi:random/insecure-seed") {
        linker
            .instance(&name)
            .expect("WASI seed")
            .func_wrap("get-insecure-seed", |_, (): ()| Ok(((1u64, 2u64),)))
            .expect("hash seed");
    }
    // The clock stands still: a click is told from the one before it by the time
    for name in imported_versions(engine, component, "wasi:clocks/monotonic-clock") {
        linker
            .instance(&name)
            .expect("WASI clock")
            .func_wrap("now", |_, (): ()| Ok((1_000_000_000u64,)))
            .expect("time");
    }
    install_sdk_host(&mut linker);
    install_menu_host(&mut linker).expect("menu host");
    install_item_host(&mut linker).expect("item host");
    install_message_host(&mut linker).expect("message host");
    install_question_host(&mut linker).expect("question host");

    linker
        .define_unknown_imports_as_traps(component)
        .expect("failed to stub the remaining imports");
    let instance = linker
        .instantiate_async(&mut store, component)
        .await
        .expect("failed to instantiate the component");
    (store, instance)
}

fn export_func(store: &mut Store<Arc<State>>, instance: &Instance, name: &str) -> Func {
    instance
        .get_func(store, name)
        .expect("the export is missing from the component")
}

fn ipc_params(sender: &str, bytes: &[u8]) -> [Val; 2] {
    [
        Val::String(sender.into()),
        Val::List(bytes.iter().map(|byte| Val::U8(*byte)).collect()),
    ]
}

fn ipc_reply(result: &Val) -> Option<Vec<u8>> {
    let Val::Result(Ok(Some(reply))) = result else {
        return None;
    };
    let Val::List(bytes) = &**reply else {
        return None;
    };
    bytes
        .iter()
        .map(|byte| match byte {
            Val::U8(byte) => Some(*byte),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn async_handler_awaits_a_host_import_while_other_calls_proceed() {
    let (engine, component) = fixture();
    let (release, released) = oneshot::channel();
    let (mut store, instance) = instantiate(
        engine,
        component,
        State {
            cancelled_tasks: AtomicU32::new(0),
            entered: Notify::new(),
            release: std::sync::Mutex::new(Some(released)),
            ..State::default()
        },
    )
    .await;
    let state = Arc::clone(store.data());

    let init = export_func(&mut store, &instance, "init-plugin");
    let handle_ipc = export_func(&mut store, &instance, "handle-ipc-message");
    let metadata_instance = instance
        .get_export_index(&mut store, None, METADATA_INSTANCE)
        .expect("the metadata instance export is missing");
    let get_metadata_index = instance
        .get_export_index(&mut store, Some(&metadata_instance), "get-metadata")
        .expect("the get-metadata export is missing");
    let get_metadata = instance
        .get_func(&mut store, get_metadata_index)
        .expect("failed to look up get-metadata");

    store
        .run_concurrent(async |accessor| {
            init.call_concurrent(accessor, &[], &mut [])
                .await
                .expect("calling init-plugin failed");

            let mut metadata = [Val::Bool(false)];
            get_metadata
                .call_concurrent(accessor, &[], &mut metadata)
                .await
                .expect("calling get-metadata failed");
            let name = ("name".to_string(), Val::String("fixture".into()));
            assert!(
                matches!(&metadata[0], Val::Record(fields) if fields.first() == Some(&name)),
                "metadata should start with the fixture name"
            );

            // The slow call stays suspended in the guest on its host import while a second
            // call into the same instance completes, which a blocking wait could not allow
            let slow_params = ipc_params("slow", b"slow");
            let mut slow_result = [Val::Bool(false)];
            let slow = handle_ipc.call_concurrent(accessor, &slow_params, &mut slow_result);
            let fast = async {
                state.entered.notified().await;
                let params = ipc_params("fast", b"fast");
                let mut result = [Val::Bool(false)];
                handle_ipc
                    .call_concurrent(accessor, &params, &mut result)
                    .await
                    .expect("the fast handle-ipc-message call failed");
                assert_eq!(ipc_reply(&result[0]).as_deref(), Some(&b"fast!"[..]));
                release
                    .send(())
                    .expect("the slow import was no longer waiting for the release");
            };
            let (slow, ()) = tokio::join!(slow, fast);
            slow.expect("the slow handle-ipc-message call failed");
            assert_eq!(ipc_reply(&slow_result[0]).as_deref(), Some(&b"slow!"[..]));
        })
        .await
        .expect("running the guest calls failed");

    // The synchronous import ran once per handled message
    assert_eq!(state.cancelled_tasks.load(Ordering::SeqCst), 2);
}

struct ContextResource;
struct ServerResource;
struct PlayerResource;
struct CommandResource;
struct NodeResource;
struct SenderResource;
struct ArgsResource;
struct EntityResource;
struct ChunkResource;
struct ItemResource;
struct TextResource;
struct RecipeResource;
struct EnchantmentResource;
struct EventResource;
struct GuiResource;
struct InventoryResource;
struct BedrockPlayerResource;
struct JavaPlayerResource;
struct PlayerInventoryResource;

#[expect(
    clippy::too_many_lines,
    reason = "fixture host definitions mirror the interfaces exercised by one component"
)]
fn install_sdk_host(linker: &mut Linker<Arc<State>>) {
    macro_rules! interface {
        ($name:literal, $($resource:literal => $ty:ty),* $(,)?) => {{
            let mut interface = linker.instance(concat!("puffkin:plugin/", $name, "@0.2.1")).expect("interface");
            $(interface.resource($resource, wasmtime::component::ResourceType::host::<$ty>(), |_, _| Ok(())).expect("resource");)*
            interface
        }};
    }
    let mut context = interface!("context", "context" => ContextResource);
    context
        .func_new(
            "[method]context.register-event",
            |mut store, _, params, _| {
                let (Val::U32(id), Val::Bool(blocking)) = (&params[1], &params[4]) else {
                    return Err(wasmtime::Error::msg("expected an id and a flag"));
                };
                let kind = if *blocking { "blocking event" } else { "event" };
                store.data().add_id(kind, *id);
                release_values(&mut store, params)
            },
        )
        .expect("context event registration");
    context
        .func_new_concurrent(
            "[method]context.register-command",
            |accessor, _, params, _| {
                Box::pin(
                    async move { accessor.with(|mut store| release_values(&mut store, params)) },
                )
            },
        )
        .expect("context command registration");
    context
        .func_wrap(
            "[method]context.get-server",
            |_, (_context,): (Resource<ContextResource>,)| {
                Ok((Resource::<ServerResource>::new_own(0),))
            },
        )
        .expect("context server");
    context
        .func_wrap(
            "[method]context.get-data-folder",
            |_, (_context,): (Resource<ContextResource>,)| Ok(("data".to_owned(),)),
        )
        .expect("data folder");
    let mut event = interface!("event", "event" => EventResource);
    event
        .func_new(
            "[method]event.get-player-chat",
            |mut store, _, params, results| {
                let message = store.data().chat.lock().expect("chat").0.clone();
                results[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![
                    ("player".into(), own::<PlayerResource>(&mut store)),
                    ("message".into(), Val::String(message)),
                    ("recipients".into(), Val::List(Vec::new())),
                    ("signature".into(), Val::Option(None)),
                    ("cancelled".into(), Val::Bool(false)),
                ])))));
                release_values(&mut store, params)
            },
        )
        .expect("read chat");
    event
        .func_new(
            "[method]event.set-player-chat",
            |mut store, _, params, results| {
                let Val::Record(fields) = &params[1] else {
                    return Err(wasmtime::Error::msg("expected a chat event"));
                };
                let Val::String(message) = &fields[1].1 else {
                    return Err(wasmtime::Error::msg("expected a message"));
                };
                let writes = store.data().chat.lock().expect("chat").1;
                *store.data().chat.lock().expect("chat") = (message.clone(), writes + 1);
                results[0] = Val::Result(Ok(None));
                release_values(&mut store, params)
            },
        )
        .expect("write chat");
    let mut command = interface!("command", "command" => CommandResource, "command-node" => NodeResource,
        "command-sender" => SenderResource, "consumed-args" => ArgsResource);
    command
        .func_wrap(
            "[constructor]command",
            |_, (_names, _description): (Vec<String>, String)| {
                Ok((Resource::<CommandResource>::new_own(0),))
            },
        )
        .expect("command constructor");
    command
        .func_wrap("[static]command-node.literal", |_, (_name,): (String,)| {
            Ok((Resource::<NodeResource>::new_own(0),))
        })
        .expect("literal node");
    for (name, key) in [
        ("[method]command.execute-with-handler-id", "command"),
        ("[method]command-node.suggest-with-handler-id", "suggestion"),
    ] {
        command
            .func_new(name, move |mut store, _, params, _| {
                let Val::U32(id) = params[1] else {
                    return Err(wasmtime::Error::msg("expected a handler id"));
                };
                store.data().add_id(key, id);
                release_values(&mut store, params)
            })
            .expect("handler registration");
    }
    command
        .func_new("[method]command.then", |mut store, _, params, _| {
            release_values(&mut store, params)
        })
        .expect("command child");
    command
        .func_wrap_concurrent(
            "[method]command-sender.has-permission",
            |_, (_sender, permission): (Resource<SenderResource>, String)| {
                Box::pin(async move {
                    assert_eq!(permission, "fixture.ping");
                    Ok((true,))
                })
            },
        )
        .expect("command permission");
    command
        .func_wrap(
            "[method]command-sender.as-player",
            |_, (_sender,): (Resource<SenderResource>,)| Ok((None::<Resource<PlayerResource>>,)),
        )
        .expect("command player");
    let mut scheduler = linker.instance(SCHEDULER_INSTANCE).expect("scheduler");
    scheduler
        .func_wrap("schedule-delayed-task", |store, (id, delay): (u32, u64)| {
            assert_eq!(delay, 20);
            store.data().add_id("task", id);
            Ok((400 + id,))
        })
        .expect("schedule task");
    scheduler
        .func_wrap(
            "schedule-repeating-task",
            |store, (id, delay, period): (u32, u64, u64)| {
                assert_eq!((delay, period), (20, 40));
                store.data().add_id("repeating", id);
                Ok((400 + id,))
            },
        )
        .expect("schedule repeating task");
    let mut server = interface!("server", "server" => ServerResource);
    server
        .func_wrap(
            "[method]server.get-player-by-name",
            |_, (_server, name): (Resource<ServerResource>, String)| {
                assert_eq!(name, "fixture");
                Ok((Some(Resource::<PlayerResource>::new_own(0)),))
            },
        )
        .expect("fixture player");
    server
        .func_wrap_concurrent(
            "[method]server.broadcast-message",
            |accessor: &Accessor<Arc<State>>,
             (_server, message, _sender): (
                Resource<ServerResource>,
                Resource<TextResource>,
                Resource<TextResource>,
            )| {
                Box::pin(async move {
                    accessor.with(|mut store| {
                        let text = store
                            .data_mut()
                            .texts
                            .lock()
                            .expect("texts")
                            .get(message.rep() as usize)
                            .cloned()
                            .unwrap_or_default();
                        store.data_mut().calls.lock().expect("calls").push(text);
                    });
                    Ok(())
                })
            },
        )
        .expect("broadcast");
    server
        .func_wrap(
            "[method]server.get-recipe-manager",
            |_, (_server,): (Resource<ServerResource>,)| {
                Ok((Resource::<RecipeResource>::new_own(0),))
            },
        )
        .expect("recipe manager");
    server
        .func_wrap(
            "[method]server.get-enchantment-manager",
            |_, (_server,): (Resource<ServerResource>,)| {
                Ok((Resource::<EnchantmentResource>::new_own(0),))
            },
        )
        .expect("enchantment manager");
    let mut player = interface!("player", "player" => PlayerResource);
    player
        .func_wrap(
            "[method]player.get-item-cooldown",
            |_, (_player, item): (Resource<PlayerResource>, String)| {
                assert_eq!(item, "minecraft:diamond");
                Ok((Some(12i32),))
            },
        )
        .expect("get item cooldown");
    player
        .func_new_concurrent(
            "[method]player.set-ender-chest-item",
            |accessor, _, params, _| {
                Box::pin(async move {
                    let Val::U8(slot) = params[1] else {
                        return Err(wasmtime::Error::msg("expected an ender chest slot"));
                    };
                    accessor.with(|mut store| {
                        store
                            .data_mut()
                            .ender_chest_slots
                            .lock()
                            .expect("ender chest")
                            .push((slot, matches!(params[2], Val::Option(Some(_)))));
                        release_values(&mut store, params)
                    })
                })
            },
        )
        .expect("set ender chest item");
    let mut recipes = interface!("recipe", "recipe-manager" => RecipeResource);
    recipes
        .func_new_concurrent(
            "[method]recipe-manager.register-shaped",
            |accessor, _, params, _| {
                Box::pin(async move {
                    assert_eq!(params[1], Val::String("fixture:diamond".into()));
                    let Val::Record(fields) = &params[2] else {
                        return Err(wasmtime::Error::msg("expected a shaped recipe"));
                    };
                    assert_eq!(
                        fields
                            .iter()
                            .find(|(name, _)| name == "pattern")
                            .map(|(_, value)| value),
                        Some(&Val::List(vec![
                            Val::String("D".into()),
                            Val::String("D".into())
                        ]))
                    );
                    accessor.with(|mut store| {
                        store
                            .data_mut()
                            .calls
                            .lock()
                            .expect("calls")
                            .push("recipe".into());
                        release_values(&mut store, params)
                    })
                })
            },
        )
        .expect("register recipe");
    let mut enchantments = interface!("enchantments", "enchantment-manager" => EnchantmentResource);
    enchantments
        .func_new_concurrent(
            "[method]enchantment-manager.register-enchantment",
            |accessor, _, params, results| {
                Box::pin(async move {
                    accessor.with(|mut store| {
                        store
                            .data_mut()
                            .calls
                            .lock()
                            .expect("calls")
                            .push("enchantment".into());
                        release_values(&mut store, params)
                    })?;
                    results[0] = Val::Result(Ok(None));
                    Ok(())
                })
            },
        )
        .expect("register enchantment");
    let mut world =
        interface!("world", "entity" => EntityResource, "chunk-buffer" => ChunkResource);
    world
        .func_wrap(
            "[method]chunk-buffer.get-min-y",
            |_, (_chunk,): (Resource<ChunkResource>,)| Ok((-64i32,)),
        )
        .expect("min y");
    world
        .func_wrap(
            "[method]chunk-buffer.fill-layer",
            |store, (_chunk, y, block): (Resource<ChunkResource>, i32, u16)| {
                assert_eq!((y, block), (-64, 1));
                store
                    .data()
                    .calls
                    .lock()
                    .expect("calls")
                    .push("surface".into());
                Ok(())
            },
        )
        .expect("fill layer");
    let mut display = linker
        .instance("puffkin:plugin/display@0.2.1")
        .expect("display");
    for name in [
        "[static]display-entity.from-entity",
        "[static]interaction-entity.from-entity",
    ] {
        display
            .func_new(name, |mut store, _, params, results| {
                results[0] = Val::Option(None);
                release_values(&mut store, params)
            })
            .expect("display cast");
    }
    let mut text = interface!("text", "text-component" => TextResource);
    text.func_wrap(
        "[static]text-component.text",
        |store: wasmtime::StoreContextMut<'_, Arc<State>>, (value,): (String,)| {
            let mut texts = store.data().texts.lock().expect("texts");
            let id = texts.len() as u32;
            texts.push(value);
            Ok((Resource::<TextResource>::new_own(id),))
        },
    )
    .expect("text constructor");
    let mut items = interface!("item-stack", "item-stack" => ItemResource);
    items
        .func_wrap(
            "[constructor]item-stack",
            |store: wasmtime::StoreContextMut<'_, Arc<State>>, (key, _count): (String, u8)| {
                let mut items = store.data().items.lock().expect("items");
                items.push(key);
                Ok((Resource::<ItemResource>::new_own(items.len() as u32 - 1),))
            },
        )
        .expect("item constructor");
    items
        .func_wrap_concurrent(
            "[method]item-stack.get-registry-key",
            |_, (_item,): (Resource<ItemResource>,)| {
                Box::pin(async { Ok(("minecraft:diamond".to_string(),)) })
            },
        )
        .expect("item key");
    items
        .func_new_concurrent(
            "[method]item-stack.set-custom-data",
            |accessor, _, params, _| {
                Box::pin(async move {
                    accessor.with(|mut store| {
                        *store.data_mut().custom_data.lock().expect("custom data") =
                            Some(params[3].clone());
                        release_values(&mut store, params)
                    })
                })
            },
        )
        .expect("set data");
    items
        .func_new_concurrent(
            "[method]item-stack.get-custom-data",
            |accessor, _, params, results| {
                Box::pin(async move {
                    let data = accessor.with(|mut store| {
                        store
                            .data_mut()
                            .custom_data
                            .lock()
                            .expect("custom data")
                            .clone()
                    });
                    results[0] = Val::Option(data.map(Box::new));
                    accessor.with(|mut store| release_values(&mut store, params))
                })
            },
        )
        .expect("get data");
    let mut logging = linker
        .instance("puffkin:plugin/logging@0.2.1")
        .expect("logging");
    logging
        .func_wrap("log-tracing", |store, (bytes,): (Vec<u8>,)| {
            assert!(!bytes.is_empty());
            store
                .data()
                .calls
                .lock()
                .expect("calls")
                .push("tracing".into());
            Ok(())
        })
        .expect("tracing");
}

/// The part of the host that menus need. It writes down what a player would see.
fn install_menu_host(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    install_menu_events(linker)?;
    install_menu_window(linker)?;
    install_menu_player(linker)?;
    install_menu_texts(linker)
}

type Context<'a> = wasmtime::StoreContextMut<'a, Arc<State>>;

/// The IDs of every menu and form that the plugin opens
const MENU: u64 = 7;
const FORM: u32 = 3;

fn item_name(store: &impl wasmtime::AsContext<Data = Arc<State>>, item: u32) -> String {
    let context = store.as_context();
    let name = context.data().items.lock().expect("items")[item as usize].clone();
    name.trim_start_matches("minecraft:").to_owned()
}

fn install_menu_events(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    let mut event = linker.instance("puffkin:plugin/event@0.2.1")?;
    event.func_new("register-handler", |mut store, _, params, _| {
        let (Val::U32(id), Val::Enum(kind)) = (&params[0], &params[1]) else {
            return Err(wasmtime::Error::msg("expected an id and a kind"));
        };
        let kind = match kind.as_str() {
            "inventory-click" => "click",
            "inventory-close" => "close",
            "bedrock-form-response" => "answer",
            "player-interact" => "use",
            "dialog-click-action" => "button",
            "player-leave" => "leave",
            "player-chat" => "say",
            _ => "other",
        };
        // Only for what they can cancel
        let is_blocking = Val::Bool(["use", "say"].contains(&kind));
        assert_eq!(params[3], is_blocking, "waiting for {kind}");
        store.data_mut().add_id(kind, *id);
        Ok(())
    })?;
    event.func_wrap("unregister-handler", |store: Context<'_>, (id,): (u32,)| {
        store.data().add_id("unregistered", id);
        Ok(())
    })?;
    event.func_wrap(
        "[method]event.menu",
        |store: Context<'_>, (_event,): (Resource<EventResource>,)| {
            Ok((store.data().click.lock().expect("click").0,))
        },
    )?;
    event.func_wrap(
        "[method]event.is-drag-step",
        |store: Context<'_>, (_event,): (Resource<EventResource>,)| {
            Ok((store.data().click.lock().expect("click").1 == "drag",))
        },
    )?;
    event.func_new(
        "[method]event.get-inventory-click",
        |mut store, _, params, results| {
            let (_, kind, slot) = *store.data().click.lock().expect("click");
            let kind = if kind == "drag" { "left" } else { kind };
            results[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![
                ("player".into(), own::<PlayerResource>(&mut store)),
                ("window-type".into(), Val::Option(None)),
                ("click-type".into(), Val::Enum(kind.into())),
                ("slot".into(), Val::S16(slot)),
                ("raw-slot".into(), Val::S16(slot)),
                ("clicked-item".into(), Val::Option(None)),
                ("cursor".into(), Val::Option(None)),
                ("hotbar-button".into(), Val::S32(-1)),
                ("cancelled".into(), Val::Bool(false)),
            ])))));
            release_values(&mut store, params)
        },
    )?;
    event.func_new(
        "[method]event.get-bedrock-form-response",
        |mut store, _, params, results| {
            let (form, answer) = *store.data().answer.lock().expect("answer");
            let answer = answer.map(|answer| Box::new(Val::String(answer.into())));
            results[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![
                ("player".into(), own::<PlayerResource>(&mut store)),
                ("form-id".into(), Val::U32(form)),
                ("response-data".into(), Val::Option(answer)),
            ])))));
            release_values(&mut store, params)
        },
    )?;

    Ok(())
}

fn install_menu_window(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    type Items = Vec<(u32, Option<Resource<ItemResource>>)>;

    let mut gui = linker.instance("puffkin:plugin/gui@0.2.1")?;
    gui.resource("gui", ResourceType::host::<GuiResource>(), |_, _| Ok(()))?;
    gui.func_new("[constructor]gui", |mut store, _, params, results| {
        let Val::Enum(screen) = &params[0] else {
            return Err(wasmtime::Error::msg("expected a screen"));
        };
        store.data().record(screen.clone());
        results[0] = own::<GuiResource>(&mut store);
        release_values(&mut store, params)
    })?;
    for allow in ["grab", "put"] {
        gui.func_wrap_concurrent(
            &format!("[method]gui.set-allow-{allow}-items"),
            |_, (_gui, allow): (Resource<GuiResource>, bool)| {
                assert!(!allow, "players could move the items");
                Box::pin(async { Ok(()) })
            },
        )?;
    }
    gui.func_wrap_concurrent(
        "[method]gui.set-free-slots",
        |accessor, (_gui, slots): (Resource<GuiResource>, Vec<u32>)| {
            accessor.with(|mut store| store.data_mut().record(format!("free {slots:?}")));
            Box::pin(async { Ok(()) })
        },
    )?;
    gui.func_wrap_concurrent(
        "[method]gui.get-id",
        |_, (_gui,): (Resource<GuiResource>,)| Box::pin(async { Ok((MENU,)) }),
    )?;
    gui.func_wrap_concurrent(
        "[method]gui.get-inventory",
        |_, (_gui,): (Resource<GuiResource>,)| {
            Box::pin(async { Ok((Resource::<InventoryResource>::new_own(0),)) })
        },
    )?;

    let mut inventory = linker.instance("puffkin:plugin/inventory@0.2.1")?;
    inventory.resource(
        "inventory",
        ResourceType::host::<InventoryResource>(),
        |_, _| Ok(()),
    )?;
    inventory.func_wrap_concurrent(
        "[method]inventory.set-items",
        move |accessor, (_inventory, items): (Resource<InventoryResource>, Items)| {
            accessor.with(|mut store| {
                let store = wasmtime::AsContextMut::as_context_mut(&mut store);
                let items: Vec<_> = items
                    .iter()
                    .map(|(slot, item)| {
                        let name = item.as_ref().map(|item| item_name(&store, item.rep()));
                        format!("{slot}={}", name.unwrap_or_default())
                    })
                    .collect();
                store.data().record(items.join(" "));
            });
            Box::pin(async { Ok(()) })
        },
    )?;

    Ok(())
}

fn install_menu_player(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    let mut player = linker.instance("puffkin:plugin/player@0.2.1")?;
    player.resource(
        "bedrock-player",
        ResourceType::host::<BedrockPlayerResource>(),
        |_, _| Ok(()),
    )?;
    player.func_wrap(
        "[method]player.clone",
        |_, (_player,): (Resource<PlayerResource>,)| Ok((Resource::<PlayerResource>::new_own(0),)),
    )?;
    player.func_new("[method]player.get-id", |mut store, _, params, results| {
        results[0] = Val::Record(vec![
            ("high".into(), Val::U64(1)),
            ("low".into(), Val::U64(2)),
        ]);
        release_values(&mut store, params)
    })?;
    player.func_wrap(
        "[method]player.as-entity",
        |_, (_player,): (Resource<PlayerResource>,)| Ok((Resource::<EntityResource>::new_own(0),)),
    )?;
    player.func_wrap(
        "[method]player.as-bedrock",
        |store: Context<'_>, (_player,): (Resource<PlayerResource>,)| {
            let is_bedrock = store.data().is_bedrock.load(Ordering::SeqCst);
            Ok((is_bedrock.then(|| Resource::<BedrockPlayerResource>::new_own(0)),))
        },
    )?;
    player.func_wrap_concurrent(
        "[method]player.open-gui",
        |accessor, (_player, _gui): (Resource<PlayerResource>, Resource<GuiResource>)| {
            accessor.with(|mut store| store.data_mut().record("open"));
            Box::pin(async { Ok(()) })
        },
    )?;
    player.func_wrap_concurrent(
        "[method]player.close-inventory",
        |accessor, (_player,): (Resource<PlayerResource>,)| {
            accessor.with(|mut store| store.data_mut().record("close"));
            Box::pin(async { Ok(()) })
        },
    )?;
    player.func_new_concurrent(
        "[method]bedrock-player.open-form",
        |accessor, _, params, results| {
            Box::pin(async move {
                accessor.with(|mut store| {
                    let form = describe(&mut store, &params[1]);
                    store.data_mut().record(form);
                    results[0] = Val::U32(FORM);
                    release_value(&mut store, &params[0])
                })
            })
        },
    )?;

    let mut world = linker.instance("puffkin:plugin/world@0.2.1")?;
    world.func_wrap(
        "[method]entity.is-valid",
        |store: Context<'_>, (_entity,): (Resource<EntityResource>,)| {
            Ok((!store.data().has_left.load(Ordering::SeqCst),))
        },
    )?;

    Ok(())
}

fn install_menu_texts(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    let mut text = linker.instance("puffkin:plugin/text@0.2.1")?;
    let read = |store: &Context<'_>, text: &Resource<TextResource>| {
        store.data().texts.lock().expect("texts")[text.rep() as usize].clone()
    };
    let write = |store: &Context<'_>, text: String| {
        let mut texts = store.data().texts.lock().expect("texts");
        texts.push(text);
        Resource::<TextResource>::new_own(texts.len() as u32 - 1)
    };
    text.func_wrap(
        "[static]text-component.from-mini-message",
        move |store: Context<'_>, (text,): (String,)| Ok((write(&store, text),)),
    )?;
    text.func_wrap(
        "[static]text-component.from-json",
        move |store: Context<'_>, (text,): (String,)| Ok((Ok::<_, String>(write(&store, text)),)),
    )?;
    text.func_wrap(
        "[method]text-component.to-json",
        move |store: Context<'_>, (text,): (Resource<TextResource>,)| Ok((read(&store, &text),)),
    )?;
    text.func_wrap(
        "[method]text-component.add-text",
        move |store: Context<'_>, (text, more): (Resource<TextResource>, String)| {
            store.data().texts.lock().expect("texts")[text.rep() as usize] += &more;
            Ok(())
        },
    )?;
    text.func_wrap(
        "[static]text-component.escape-mini-message",
        |_, (text,): (String,)| Ok((text.replace('<', r"\<"),)),
    )?;
    text.func_new(
        "[static]text-component.translate",
        move |mut store, _, params, results| {
            let text = describe(&mut store, &Val::List(params.to_vec()));
            let text = write(&store, text);
            results[0] = Val::Resource(text.try_into_resource_any(&mut store)?);
            Ok(())
        },
    )?;
    text.func_new(
        "[method]text-component.color-named",
        |mut store, _, params, _| release_values(&mut store, params),
    )?;
    text.func_new(
        "[method]text-component.click-suggest-command",
        |mut store, _, params, _| release_values(&mut store, params),
    )?;
    text.func_wrap(
        "[method]text-component.add-child",
        move |store: Context<'_>,
              (text, child): (Resource<TextResource>, Resource<TextResource>)| {
            let child = read(&store, &child);
            store.data().texts.lock().expect("texts")[text.rep() as usize] += &child;
            Ok(())
        },
    )?;

    let mut items = linker.instance("puffkin:plugin/item-stack@0.2.1")?;
    items.func_wrap_concurrent(
        "[method]item-stack.get-name",
        move |accessor, (item,): (Resource<ItemResource>,)| {
            let text = accessor.with(|mut store| {
                let store = wasmtime::AsContextMut::as_context_mut(&mut store);
                let name = item_name(&store, item.rep());
                write(&store, name)
            });
            Box::pin(async { Ok((text,)) })
        },
    )?;
    items.func_wrap_concurrent(
        "[method]item-stack.get-lore",
        move |accessor, (item,): (Resource<ItemResource>,)| {
            let lore = accessor.with(|mut store| {
                let store = wasmtime::AsContextMut::as_context_mut(&mut store);
                let is_sword = item_name(&store, item.rep()) == "sword";
                let lines = ["10 coins", "Very sharp"].into_iter().filter(|_| is_sword);
                lines
                    .map(|line| write(&store, line.into()))
                    .collect::<Vec<_>>()
            });
            Box::pin(async { Ok((lore,)) })
        },
    )?;
    Ok(())
}

/// The part of the host that sends messages.
fn install_message_host(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    let mut player = linker.instance("puffkin:plugin/player@0.2.1")?;
    player.func_wrap(
        "[method]player.get-locale",
        |_, (_player,): (Resource<PlayerResource>,)| Ok(("de_at".to_owned(),)),
    )?;
    player.func_new("[method]player.play-sound", |mut store, _, params, _| {
        let sound = describe(&mut store, &params[1]);
        store.data().record(sound);
        release_value(&mut store, &params[0])
    })?;
    player.func_new(
        "[method]player.send-system-message",
        |mut store, _, params, _| {
            let message = describe(&mut store, &params[1]);
            store.data().record(message);
            release_value(&mut store, &params[0])
        },
    )?;
    Ok(())
}

/// The part of the host that shows questions and brings the answers.
fn install_question_host(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    let mut player = linker.instance("puffkin:plugin/player@0.2.1")?;
    player.resource(
        "java-player",
        ResourceType::host::<JavaPlayerResource>(),
        |_, _| Ok(()),
    )?;
    player.func_wrap(
        "[method]player.as-java",
        |store: Context<'_>, (_player,): (Resource<PlayerResource>,)| {
            let is_bedrock = store.data().is_bedrock.load(Ordering::SeqCst);
            Ok(((!is_bedrock).then(|| Resource::<JavaPlayerResource>::new_own(0)),))
        },
    )?;
    player.func_new(
        "[method]java-player.get-version",
        |mut store, _, params, results| {
            let version = *store.data().java_version.lock().expect("version");
            results[0] = Val::Enum(version.into());
            release_values(&mut store, params)
        },
    )?;
    player.func_new_concurrent(
        "[method]java-player.show-dialog",
        |accessor, _, params, _| {
            Box::pin(async move {
                accessor.with(|mut store| {
                    let dialog = describe(&mut store, &params[1]);
                    let dialog = dialog.replace("fixture:question/", "#");
                    store.data_mut().record(dialog);
                    release_value(&mut store, &params[0])
                })
            })
        },
    )?;
    player.func_wrap_concurrent(
        "[method]java-player.clear-dialog",
        |accessor, (_player,): (Resource<JavaPlayerResource>,)| {
            accessor.with(|mut store| store.data_mut().record("clear"));
            Box::pin(async { Ok(()) })
        },
    )?;

    let mut event = linker.instance("puffkin:plugin/event@0.2.1")?;
    event.func_new(
        "[method]event.get-dialog-click-action",
        |mut store, _, params, results| {
            let (id, typed) = store.data().button.lock().expect("button").clone();
            let typed = typed.bytes().map(Val::U8).collect();
            results[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![
                ("player".into(), own::<PlayerResource>(&mut store)),
                ("id".into(), Val::String(id)),
                (
                    "payload".into(),
                    Val::Option(Some(Box::new(Val::List(typed)))),
                ),
                ("cancelled".into(), Val::Bool(false)),
            ])))));
            release_values(&mut store, params)
        },
    )?;
    event.func_new(
        "[method]event.get-player-leave",
        |mut store, _, params, results| {
            results[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![
                ("player".into(), own::<PlayerResource>(&mut store)),
                ("leave-message".into(), own::<TextResource>(&mut store)),
                ("cancelled".into(), Val::Bool(false)),
            ])))));
            release_values(&mut store, params)
        },
    )?;
    let mut common = linker.instance("puffkin:plugin/common@0.2.1")?;
    common.func_new("read-nbt", |_, _, params, results| {
        let Val::List(bytes) = &params[0] else {
            return Err(wasmtime::Error::msg("expected bytes"));
        };
        let bytes = bytes.iter().map(|byte| match byte {
            Val::U8(byte) => *byte,
            _ => 0,
        });
        let text = String::from_utf8(bytes.collect())?;
        let entry = Val::Record(vec![
            ("key".into(), Val::String("0".into())),
            ("value".into(), Val::U32(1)),
        ]);
        let inputs = Val::Variant("compound".into(), Some(Box::new(Val::List(vec![entry]))));
        results[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![
            ("root".into(), Val::U32(0)),
            ("tags".into(), Val::List(vec![inputs, string_tag(&text)])),
        ])))));
        Ok(())
    })?;
    Ok(())
}

/// A value with its texts, which are resources
fn describe(store: &mut impl wasmtime::AsContextMut<Data = Arc<State>>, value: &Val) -> String {
    let mut all = |values: Vec<&Val>| {
        let values = values.into_iter().map(|value| describe(store, value));
        let values = values.filter(|value| !value.is_empty());
        values.collect::<Vec<_>>().join(" ")
    };
    match value {
        Val::Record(fields) => all(fields.iter().map(|(_, value)| value).collect()),
        Val::List(values) | Val::Tuple(values) => all(values.iter().collect()),
        Val::Variant(_, Some(value)) | Val::Option(Some(value)) => describe(store, value),
        Val::Option(None) => String::new(),
        Val::String(text) | Val::Enum(text) => text.clone(),
        Val::Resource(text) => {
            let text = text
                .try_into_resource::<TextResource>(&mut *store)
                .expect("a text");
            let context = store.as_context_mut();
            context.data().texts.lock().expect("texts")[text.rep() as usize].clone()
        }
        value => format!("{value:?}"),
    }
}

/// The part of the host that builds items and lets players use them.
fn install_item_host(linker: &mut Linker<Arc<State>>) -> wasmtime::Result<()> {
    let mut items = linker.instance("puffkin:plugin/item-stack@0.2.1")?;
    items.func_new(
        "[static]item-stack.create",
        |mut store, _, params, results| {
            let [Val::String(key), Val::U8(count), Val::Record(properties)] = params else {
                return Err(wasmtime::Error::msg(
                    "expected a key, a count and properties",
                ));
            };
            for (name, value) in properties {
                let is_empty = matches!(value, Val::List(list) if list.is_empty());
                // Texts are resources, which the test reads by their order
                if !is_empty && name != "name" && name != "lore" {
                    store.data().record(format!("{name}: {value:?}"));
                }
            }
            let texts = store.data().texts.lock().expect("texts").join(", ");
            store.data().record(format!("{key} {count} {texts}"));
            results[0] = own::<ItemResource>(&mut store);
            release_values(&mut store, params)
        },
    )?;

    let mut player = linker.instance("puffkin:plugin/player@0.2.1")?;
    player.func_wrap(
        "[method]player.get-inventory",
        |_, (_player,): (Resource<PlayerResource>,)| {
            Ok((Resource::<PlayerInventoryResource>::new_own(0),))
        },
    )?;
    let mut inventory = linker.instance("puffkin:plugin/inventory@0.2.1")?;
    inventory.resource(
        "player-inventory",
        ResourceType::host::<PlayerInventoryResource>(),
        |_, _| Ok(()),
    )?;
    inventory.func_wrap_concurrent(
        "[method]player-inventory.give-item",
        |accessor,
         (_inventory, _item, drops): (
            Resource<PlayerInventoryResource>,
            Resource<ItemResource>,
            bool,
        )| {
            accessor.with(|mut store| store.data_mut().record(format!("give, drops {drops}")));
            Box::pin(async { Ok((None::<Resource<ItemResource>>,)) })
        },
    )?;
    inventory.func_new(
        "[method]player-inventory.get-item-in-hand",
        |mut store, _, params, results| {
            assert_eq!(params[1], Val::Enum("right".into()));
            results[0] = Val::Option(Some(Box::new(own::<ItemResource>(&mut store))));
            release_value(&mut store, &params[0])
        },
    )?;

    let mut event = linker.instance("puffkin:plugin/event@0.2.1")?;
    event.func_new(
        "[method]event.get-player-interact",
        |mut store, _, params, results| {
            results[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![
                ("player".into(), own::<PlayerResource>(&mut store)),
                ("action".into(), Val::Enum("right-click-air".into())),
                ("clicked-pos".into(), Val::Option(None)),
                ("clicked-face".into(), Val::Option(None)),
                ("hand".into(), Val::Enum("right".into())),
                ("block".into(), Val::String("minecraft:air".into())),
                ("cancelled".into(), Val::Bool(false)),
            ])))));
            release_values(&mut store, params)
        },
    )?;
    event.func_new(
        "[method]event.set-player-interact",
        |mut store, _, params, results| {
            let Val::Record(interact) = &params[1] else {
                return Err(wasmtime::Error::msg("expected an event"));
            };
            let is_cancelled = interact[6].1 == Val::Bool(true);
            store
                .data()
                .is_cancelled
                .store(is_cancelled, Ordering::SeqCst);
            results[0] = Val::Result(Ok(None));
            release_values(&mut store, params)
        },
    )?;
    Ok(())
}

fn string_tag(value: &str) -> Val {
    let value = Val::String(value.into());
    Val::Variant("string-tag".into(), Some(Box::new(value)))
}

fn own<T: 'static>(store: &mut impl wasmtime::AsContextMut<Data = Arc<State>>) -> Val {
    let resource = wasmtime::component::Resource::<T>::new_own(0);
    Val::Resource(
        wasmtime::component::ResourceAny::try_from_resource(resource, store)
            .expect("host resource"),
    )
}

fn owned<T: 'static>(accessor: &Accessor<Arc<State>>) -> Val {
    accessor.with(|mut store| own::<T>(&mut store))
}

async fn call(accessor: &Accessor<Arc<State>>, func: &Func, params: &[Val]) -> Val {
    let mut result = [Val::Bool(false)];
    func.call_concurrent(accessor, params, &mut result)
        .await
        .expect("calling the plugin");
    let [result] = result;
    result
}

#[tokio::test]
async fn closures_handle_events_and_commands() {
    let (engine, component) = fixture();
    let (mut store, instance) = instantiate(engine, component, State::default()).await;
    let state = Arc::clone(store.data());
    let init = export_func(&mut store, &instance, "init-plugin");
    let on_load = export_func(&mut store, &instance, "on-load");
    let handle_event = export_func(&mut store, &instance, "handle-event");
    let command = export_func(&mut store, &instance, "handle-command");
    let suggest = export_func(&mut store, &instance, "handle-command-suggestion");
    store
        .run_concurrent(async |accessor| {
            init.call_concurrent(accessor, &[], &mut [])
                .await
                .expect("init");
            call(accessor, &on_load, &[owned::<ContextResource>(accessor)]).await;
            state.calls.lock().expect("calls").clear();

            // The first blocking handler and the first command are the ones with a trait
            let edit = state.id("blocking event", 1);
            for (handler, message) in [
                (state.id("event", 0), "hello"),
                (state.id("event", 1), "removed"),
                (edit, "quiet"),
                (edit, "loud"),
            ] {
                state.chat.lock().expect("chat").0 = message.into();
                let server = owned::<ServerResource>(accessor);
                let params = [Val::U32(handler), server, owned::<EventResource>(accessor)];
                handle_event
                    .call_concurrent(accessor, &params, &mut [])
                    .await
                    .expect("event");
            }
            assert_eq!(*state.calls.lock().expect("calls"), ["watched hello"]);
            // Only the handler that changed something wrote the event back
            assert_eq!(*state.chat.lock().expect("chat"), ("LOUD".to_owned(), 1));

            let id = Val::U32(state.id("command", 1));
            let sender = owned::<SenderResource>(accessor);
            let server = owned::<ServerResource>(accessor);
            let params = [id, sender, server, owned::<ArgsResource>(accessor)];
            let result = call(accessor, &command, &params).await;
            assert!(
                matches!(&result, Val::Result(Err(Some(error)))
                    if matches!(&**error, Val::Variant(name, _) if name == "command-failed")),
                "{result:?}"
            );
            assert_eq!(
                *state.texts.lock().expect("texts").last().expect("text"),
                "Only players can be healed"
            );

            let request = Val::Record(vec![
                ("input".into(), Val::String("paint GR".into())),
                ("cursor".into(), Val::U32(8)),
                ("start".into(), Val::U32(6)),
                ("remaining".into(), Val::String("GR".into())),
            ]);
            let id = Val::U32(state.id("suggestion", 1));
            let sender = owned::<SenderResource>(accessor);
            let params = [id, sender, owned::<ServerResource>(accessor), request];
            let value = |value: &str| {
                Val::Record(vec![
                    ("value".into(), Val::String(value.into())),
                    ("tooltip".into(), Val::Option(None)),
                ])
            };
            assert_eq!(
                call(accessor, &suggest, &params).await,
                Val::Record(vec![
                    ("start".into(), Val::U32(6)),
                    ("length".into(), Val::U32(2)),
                    (
                        "values".into(),
                        Val::List(vec![value("gray"), value("green")])
                    ),
                ])
            );
        })
        .await
        .expect("closures");
}

#[tokio::test]
async fn menus_run_their_buttons_and_leave_nothing_behind() {
    let (engine, component) = fixture();
    let (release, released) = oneshot::channel();
    let state = State {
        release: std::sync::Mutex::new(Some(released)),
        ..State::default()
    };
    let (mut store, instance) = instantiate(engine, component, state).await;
    let state = Arc::clone(store.data());
    let init = export_func(&mut store, &instance, "init-plugin");
    let on_load = export_func(&mut store, &instance, "on-load");
    let on_unload = export_func(&mut store, &instance, "on-unload");
    let handle_event = export_func(&mut store, &instance, "handle-event");
    store
        .run_concurrent(async |accessor| {
            let dispatch = async |handler: u32| {
                let server = owned::<ServerResource>(accessor);
                let params = [Val::U32(handler), server, owned::<EventResource>(accessor)];
                handle_event
                    .call_concurrent(accessor, &params, &mut [])
                    .await
                    .expect("event");
                state.take_calls()
            };
            let open = async || {
                state.chat.lock().expect("chat").0 = "shop".into();
                dispatch(state.id("event", 2)).await
            };
            let click = async |menu: Option<u64>, kind: &'static str, slot: i16| {
                *state.click.lock().expect("click") = (menu, kind, slot);
                dispatch(state.id("click", 0)).await
            };
            init.call_concurrent(accessor, &[], &mut [])
                .await
                .expect("init");
            call(accessor, &on_load, &[owned::<ContextResource>(accessor)]).await;
            state.take_calls();

            let shop = "0=sign 1=sword 2=door 4=glass 5=a 6=b 7=glass 8=arrow";
            assert_eq!(open().await, ["generic-9x1", "free [3]", shop, "open"]);
            let none: [&str; 0] = [];
            assert_eq!(click(None, "left", 1).await, none);
            assert_eq!(click(Some(8), "left", 1).await, none);
            assert_eq!(click(Some(7), "drag", 1).await, none);
            assert_eq!(click(Some(7), "double-click", 1).await, none);
            assert_eq!(click(Some(7), "left", 0).await, none);
            assert_eq!(click(Some(7), "left", -999).await, none);
            // The first slot of the player's own inventory
            assert_eq!(click(Some(7), "left", 9).await, none);
            assert_eq!(
                click(Some(7), "shift-right", 1).await,
                ["4=sword_clicktype::shiftright_1"]
            );
            assert_eq!(click(Some(7), "left", 8).await, ["5=c 6=glass 8=glass"]);
            assert_eq!(click(Some(7), "left", 5).await, ["4=c_clicktype::left_5"]);

            // Nothing happens twice while the button still waits
            let slow = click(Some(7), "drop", 1);
            let fast = async {
                state.entered.notified().await;
                assert_eq!(click(Some(7), "left", 1).await, none);
                release.send(()).expect("the button waits");
            };
            let (slow, ()) = tokio::join!(slow, fast);
            assert_eq!(slow, ["4=sword_clicktype::drop_1"]);

            // The player closes it
            assert_eq!(dispatch(state.id("close", 0)).await, ["on_close"]);
            assert_eq!(dispatch(state.id("close", 0)).await, none);
            assert_eq!(click(Some(7), "left", 1).await, none);

            // A button closes it
            open().await;
            assert_eq!(click(Some(7), "left", 2).await, ["close", "on_close"]);

            // The player is already gone
            state.has_left.store(true, Ordering::SeqCst);
            assert_eq!(open().await[3..], ["open", "close", "on_close"]);
            state.has_left.store(false, Ordering::SeqCst);

            // The plugin unloads
            open().await;
            call(accessor, &on_unload, &[owned::<ContextResource>(accessor)]).await;
            assert_eq!(state.take_calls(), ["close", "on_close"]);
            assert_eq!(state.ids.lock().expect("ids")["click"].len(), 1);
        })
        .await
        .expect("menus");
}

#[tokio::test]
async fn items_are_built_in_one_call_and_run_their_action() {
    let (engine, component) = fixture();
    let (release, released) = oneshot::channel();
    let state = State {
        release: std::sync::Mutex::new(Some(released)),
        ..State::default()
    };
    let (mut store, instance) = instantiate(engine, component, state).await;
    let state = Arc::clone(store.data());
    let init = export_func(&mut store, &instance, "init-plugin");
    let on_load = export_func(&mut store, &instance, "on-load");
    let handle_event = export_func(&mut store, &instance, "handle-event");
    store
        .run_concurrent(async |accessor| {
            let dispatch = async |handler: u32| {
                let server = owned::<ServerResource>(accessor);
                let params = [Val::U32(handler), server, owned::<EventResource>(accessor)];
                handle_event
                    .call_concurrent(accessor, &params, &mut [])
                    .await
                    .expect("event");
                state.take_calls()
            };
            init.call_concurrent(accessor, &[], &mut [])
                .await
                .expect("init");
            call(accessor, &on_load, &[owned::<ContextResource>(accessor)]).await;
            state.take_calls();
            state.texts.lock().expect("texts").clear();

            state.chat.lock().expect("chat").0 = "compass".into();
            let calls = dispatch(state.id("event", 2)).await;
            assert_eq!(calls.len(), 5, "built with other calls: {calls:?}");
            let [enchantments, data, components, item, give] = &calls[..] else {
                return;
            };
            assert!(enchantments.contains("sharpness") && enchantments.contains("U32(3)"));
            for part in ["price", "S32(100)", "action", "spawn"] {
                assert!(data.contains(part), "{part} in {data}");
            }
            assert!(components.contains("unbreakable"));
            let texts = "<green>To the spawn, Right-click, to go there";
            assert_eq!(*item, format!("minecraft:compass 2 {texts}"));
            assert_eq!(give, "give, drops false");

            // The event is over while the action still waits, and one click counts once
            let none: [&str; 0] = [];
            assert_eq!(dispatch(state.id("use", 0)).await, none);
            assert!(!state.is_cancelled.load(Ordering::SeqCst));
            *state.custom_data.lock().expect("custom data") = Some(Val::Record(vec![
                ("root".into(), Val::U32(0)),
                ("tags".into(), Val::List(vec![string_tag("spawn")])),
            ]));
            assert_eq!(dispatch(state.id("use", 0)).await, none);
            assert!(state.is_cancelled.load(Ordering::SeqCst));
            state.entered.notified().await;
            dispatch(state.id("use", 0)).await;
            release.send(()).expect("the action waits");
        })
        .await
        .expect("items");
}

#[tokio::test]
async fn players_get_messages_in_their_language() {
    let (engine, component) = fixture();
    let (mut store, instance) = instantiate(engine, component, State::default()).await;
    let state = Arc::clone(store.data());
    let init = export_func(&mut store, &instance, "init-plugin");
    let on_load = export_func(&mut store, &instance, "on-load");
    let handle_event = export_func(&mut store, &instance, "handle-event");
    store
        .run_concurrent(async |accessor| {
            init.call_concurrent(accessor, &[], &mut [])
                .await
                .expect("init");
            call(accessor, &on_load, &[owned::<ContextResource>(accessor)]).await;
            state.take_calls();
            state.chat.lock().expect("chat").0 = "bought".into();
            let server = owned::<ServerResource>(accessor);
            let handler = Val::U32(state.id("event", 2));
            let params = [handler, server, owned::<EventResource>(accessor)];
            handle_event
                .call_concurrent(accessor, &params, &mut [])
                .await
                .expect("event");
            let bought = r"<green>✔ <green>\<red>Sword für 100";
            let sound = "entity-experience-orb-pickup";
            assert_eq!(state.take_calls(), [bought, sound, "Closed"]);
        })
        .await
        .expect("messages");
}

#[tokio::test]
async fn questions_wait_for_an_answer_but_not_without_end() {
    let (engine, component) = fixture();
    let (mut store, instance) = instantiate(engine, component, State::default()).await;
    let state = Arc::clone(store.data());
    let init = export_func(&mut store, &instance, "init-plugin");
    let on_load = export_func(&mut store, &instance, "on-load");
    let on_unload = export_func(&mut store, &instance, "on-unload");
    let handle_event = export_func(&mut store, &instance, "handle-event");
    let handle_task = export_func(&mut store, &instance, "handle-task");
    store
        .run_concurrent(async |accessor| {
            // Everything the plugin does until it waits again
            let settle = async || {
                for _ in 0..50 {
                    tokio::task::yield_now().await;
                }
                state.take_calls()
            };
            let dispatch = async |handler: u32| {
                let server = owned::<ServerResource>(accessor);
                let params = [Val::U32(handler), server, owned::<EventResource>(accessor)];
                handle_event
                    .call_concurrent(accessor, &params, &mut [])
                    .await
                    .expect("event");
                settle().await
            };
            let ask = async |version: &'static str| {
                *state.java_version.lock().expect("version") = version;
                state.chat.lock().expect("chat").0 = "realm".into();
                dispatch(state.id("event", 2)).await
            };
            let press = async |button: &str, typed: &'static str| {
                let id = format!("fixture:question/{button}");
                *state.button.lock().expect("button") = (id, typed);
                dispatch(state.id("button", 0)).await
            };
            let answer = async |response: &'static str| {
                *state.answer.lock().expect("answer") = (FORM, Some(response));
                dispatch(state.id("answer", 0)).await
            };
            init.call_concurrent(accessor, &[], &mut [])
                .await
                .expect("init");
            call(accessor, &on_load, &[owned::<ContextResource>(accessor)]).await;
            state.take_calls();

            let name = |number| {
                format!("Name? confirmation gui.ok #{number}/0 gui.cancel #{number}/cancel Bool(true)")
            };
            assert_eq!(ask("v-26-4").await, [name(0)]);
            let again = "Name? confirmation Too short ab gui.ok #1/0 gui.cancel #1/cancel Bool(true)";
            assert_eq!(press("0/0", "ab").await, [again]);
            // The button of a dialog that is gone
            assert!(press("0/0", "Avalon").await.is_empty());
            let biome = "Biome? multi-action It stays Forest #2/0 Desert #2/1 gui.cancel #2/cancel Bool(false)";
            assert_eq!(press("1/0", "Avalon").await, [biome]);
            let sure = "Sure? confirmation gui.yes #3/0 gui.no #3/1 Bool(true)";
            assert_eq!(press("2/1", "").await, [sure]);
            let all = r#"answers Some(("Avalon", 1, false))"#;
            assert_eq!(press("3/1", "").await, [all]);

            // Cancel, a button that is not there, a player who leaves, the time and an unload
            assert_eq!(ask("v-26-4").await, [name(4)]);
            assert_eq!(press("4/cancel", "").await, ["answers None"]);
            ask("v-26-4").await;
            press("5/0", "Avalon").await;
            assert_eq!(press("6/2", "").await, ["answers None"]);
            ask("v-26-4").await;
            assert_eq!(dispatch(state.id("leave", 0)).await, ["answers None"]);
            ask("v-26-4").await;
            let task = *state.ids.lock().expect("ids")["task"]
                .last()
                .expect("a timer");
            let server = owned::<ServerResource>(accessor);
            handle_task
                .call_concurrent(accessor, &[Val::U32(task), server], &mut [])
                .await
                .expect("task");
            assert_eq!(settle().await, ["clear", "answers None"]);

            // Java before dialogs exist
            assert_eq!(ask("v-1-21-5").await, ["Name? [gui.cancel]"]);
            state.chat.lock().expect("chat").0 = "Avalon".into();
            let menu = ["generic-9x6", "0=diamond 1=diamond", "open"];
            let mut calls = dispatch(state.id("say", 0)).await;
            assert!(calls[0].contains("Forest, It stays"), "{calls:?}");
            calls.retain(|call| !call.starts_with("minecraft:"));
            assert_eq!(calls, menu);
            *state.click.lock().expect("click") = (Some(MENU), "left", 1);
            let mut calls = dispatch(state.id("click", 0)).await;
            calls.retain(|call| !call.starts_with("minecraft:"));
            assert_eq!(calls[0], "close");
            assert_eq!(calls[1..], menu);
            let calls = dispatch(state.id("click", 0)).await;
            assert_eq!(calls, ["close", r#"answers Some(("Avalon", 1, false))"#]);

            state.is_bedrock.store(true, Ordering::SeqCst);
            // The question is there twice because a title is cut off
            assert_eq!(ask("v-26-4").await, ["Name? Name?"]);
            let forms = answer(r#"[null,"Avalon"]"#).await;
            assert_eq!(forms, ["Biome? Biome?\n\nIt stays Forest Desert"]);
            assert_eq!(answer("1").await, ["Sure? Sure? gui.yes gui.no"]);
            assert_eq!(answer("true").await, [r#"answers Some(("Avalon", 1, true))"#]);

            ask("v-26-4").await;
            call(accessor, &on_unload, &[owned::<ContextResource>(accessor)]).await;
            assert_eq!(settle().await, ["answers None"]);
        })
        .await
        .expect("questions");
}

#[tokio::test]
async fn menus_are_forms_on_bedrock() {
    let (engine, component) = fixture();
    let state = State::default();
    state.is_bedrock.store(true, Ordering::SeqCst);
    let (mut store, instance) = instantiate(engine, component, state).await;
    let state = Arc::clone(store.data());
    let init = export_func(&mut store, &instance, "init-plugin");
    let on_load = export_func(&mut store, &instance, "on-load");
    let handle_event = export_func(&mut store, &instance, "handle-event");
    store
        .run_concurrent(async |accessor| {
            let dispatch = async |handler: u32| {
                let server = owned::<ServerResource>(accessor);
                let params = [Val::U32(handler), server, owned::<EventResource>(accessor)];
                handle_event
                    .call_concurrent(accessor, &params, &mut [])
                    .await
                    .expect("event");
                state.take_calls()
            };
            let answer = async |form: u32, answer: Option<&'static str>| {
                *state.answer.lock().expect("answer") = (form, answer);
                dispatch(state.id("answer", 0)).await
            };
            init.call_concurrent(accessor, &[], &mut [])
                .await
                .expect("init");
            call(accessor, &on_load, &[owned::<ContextResource>(accessor)]).await;
            state.take_calls();

            let first_page = "Shop sword\n10 coins door a b arrow";
            state.chat.lock().expect("chat").0 = "shop".into();
            assert_eq!(dispatch(state.id("event", 2)).await, [first_page]);
            // The form of another plugin
            let none: [&str; 0] = [];
            assert_eq!(answer(4, Some("0")).await, none);
            assert_eq!(answer(3, Some("0")).await, [first_page]);
            assert_eq!(answer(3, Some("4")).await, ["Shop sword\n10 coins door c"]);
            assert_eq!(answer(3, None).await, ["on_close"]);
            assert_eq!(answer(3, Some("0")).await, none);

            dispatch(state.id("event", 2)).await;
            assert_eq!(answer(3, Some("1")).await, ["on_close"]);
        })
        .await
        .expect("forms");
}

#[tokio::test]
async fn sdk_helpers_and_registered_callbacks_run_in_a_component() {
    let (engine, component) = fixture();
    let (mut store, instance) = instantiate(engine, component, State::default()).await;
    let state = Arc::clone(store.data());
    let init = export_func(&mut store, &instance, "init-plugin");
    let on_load = export_func(&mut store, &instance, "on-load");
    let on_unload = export_func(&mut store, &instance, "on-unload");
    let ipc = export_func(&mut store, &instance, "handle-ipc-message");
    let command = export_func(&mut store, &instance, "handle-command");
    let suggest = export_func(&mut store, &instance, "handle-command-suggestion");
    let task = export_func(&mut store, &instance, "handle-task");
    let generate = export_func(&mut store, &instance, "handle-generate-phase");
    let mut ai = Vec::new();
    for hook in ["can-start", "should-continue", "start", "tick", "stop"] {
        ai.push(export_func(
            &mut store,
            &instance,
            &format!("handle-ai-goal-{hook}"),
        ));
    }
    store.run_concurrent(async |accessor| {
        init.call_concurrent(accessor, &[], &mut []).await.expect("init");
        let mut result = [Val::Bool(false)];
        ipc.call_concurrent(accessor, &ipc_params("helpers", b""), &mut result).await.expect("helpers");
        assert_eq!(ipc_reply(&result[0]).as_deref(), Some(&b"helpers passed"[..]), "{:?}", result[0]);
        on_load.call_concurrent(accessor, &[owned::<ContextResource>(accessor)], &mut result).await.expect("load");
        assert!(matches!(&result[0], Val::Result(Ok(None))));
        let id = |key| state.id(key, 0);
        // The tasks before these two were cancelled again
        let last_id = |key| *state.ids.lock().expect("ids")[key].last().expect("registered id");
        command.call_concurrent(accessor, &[Val::U32(id("command")), owned::<SenderResource>(accessor), owned::<ServerResource>(accessor), owned::<ArgsResource>(accessor)], &mut result).await.expect("command");
        assert_eq!(result[0], Val::Result(Ok(Some(Box::new(Val::S32(1))))));
        let request = Val::Record(vec![("input".into(), Val::String("fixture f".into())), ("cursor".into(), Val::U32(9)), ("start".into(), Val::U32(8)), ("remaining".into(), Val::String("f".into()))]);
        suggest.call_concurrent(accessor, &[Val::U32(id("suggestion")), owned::<SenderResource>(accessor), owned::<ServerResource>(accessor), request], &mut result).await.expect("suggestions");
        assert!(matches!(&result[0], Val::Record(fields) if fields[0].1 == Val::U32(8) && fields[1].1 == Val::U32(1)));
        for key in ["task", "task", "repeating", "repeating"] {
            task.call_concurrent(accessor, &[Val::U32(last_id(key)), owned::<ServerResource>(accessor)], &mut []).await.expect("task");
        }
        for (index, hook) in ai.iter().enumerate() {
            let params = [Val::U32(0), owned::<ServerResource>(accessor), owned::<EntityResource>(accessor)];
            if index < 2 {
                hook.call_concurrent(accessor, &params, &mut result).await.expect("AI predicate");
                assert_eq!(result[0], Val::Bool(index == 0));
            } else {
                hook.call_concurrent(accessor, &params, &mut []).await.expect("AI action");
            }
        }
        for phase in ["biomes", "noise", "surface", "features"] {
            generate.call_concurrent(accessor, &[Val::U32(0), Val::Enum(phase.into()), owned::<ChunkResource>(accessor)], &mut []).await.expect("generation");
        }
        on_unload.call_concurrent(accessor, &[owned::<ContextResource>(accessor)], &mut result).await.expect("unload");
        assert!(matches!(&result[0], Val::Result(Ok(None))));
    }).await.expect("SDK exercise");
    assert_eq!(state.cancelled_tasks.load(Ordering::SeqCst), 6);
    let items = state.items.lock().expect("items");
    assert!(items.iter().all(|item| item == "minecraft:diamond"));
    let ids = state.ids.lock().expect("ids");
    assert_eq!(ids["unregistered"], [ids["event"][1]]);
    let slots = state.ender_chest_slots.lock().expect("ender chest");
    assert_eq!(slots.len(), 81);
    for (batch, writes) in slots.as_chunks::<27>().0.iter().enumerate() {
        for (slot, &(actual_slot, has_item)) in writes.iter().enumerate() {
            assert_eq!(usize::from(actual_slot), slot);
            assert_eq!(has_item, batch == 0 && slot == 0);
        }
    }
    assert_eq!(
        *state.calls.lock().expect("calls"),
        [
            "recipe",
            "enchantment",
            "tracing",
            "fixture task ran",
            "fixture repeating task ran",
            "fixture repeating task ran",
            "surface"
        ]
    );
}

// Converting the fixture's stateless host handles releases dynamic borrow-table entries.
fn release_values(
    store: &mut impl wasmtime::AsContextMut<Data = Arc<State>>,
    values: &[Val],
) -> wasmtime::Result<()> {
    for value in values {
        release_value(store, value)?;
    }
    Ok(())
}

fn release_value(
    store: &mut impl wasmtime::AsContextMut<Data = Arc<State>>,
    value: &Val,
) -> wasmtime::Result<()> {
    match value {
        Val::Resource(resource) => {
            macro_rules! release {
                ($($ty:ty),*) => { $(
                    if resource.ty() == wasmtime::component::ResourceType::host::<$ty>() {
                        let _resource = resource.try_into_resource::<$ty>(store)?;
                        return Ok(());
                    }
                )* };
            }
            release!(
                ContextResource,
                ServerResource,
                PlayerResource,
                CommandResource,
                NodeResource,
                SenderResource,
                ArgsResource,
                EntityResource,
                ChunkResource,
                ItemResource,
                TextResource,
                RecipeResource,
                EnchantmentResource,
                EventResource,
                InventoryResource,
                BedrockPlayerResource,
                JavaPlayerResource,
                PlayerInventoryResource
            );
            Err(wasmtime::Error::msg("unrecognized fixture resource"))
        }
        Val::List(values) | Val::Tuple(values) => release_values(store, values),
        Val::Record(fields) => {
            for (_, value) in fields {
                release_value(store, value)?;
            }
            Ok(())
        }
        Val::Option(Some(value))
        | Val::Variant(_, Some(value))
        | Val::Result(Ok(Some(value)) | Err(Some(value))) => release_value(store, value),
        _ => Ok(()),
    }
}
