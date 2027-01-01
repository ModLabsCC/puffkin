use super::unload::Registrations;
use super::*;
use crate::custom_container::ContainerKind;
use crate::plugin::api::PluginFuture;
use crate::test_support::HANG_TIMEOUT;
use puffkin_config::{AfterCrash, PluginOverride};
use puffkin_data::screen::WindowType;
use puffkin_util::text::TextComponent;

type Hook = Box<dyn Fn(Arc<Context>) -> PluginFuture<'static, Result<(), String>> + Send + Sync>;

fn hook<F>(f: impl Fn(Arc<Context>) -> F + Send + Sync + 'static) -> Hook
where
    F: Future<Output = Result<(), String>> + Send + 'static,
{
    Box::new(move |context| Box::pin(f(context)))
}

struct Hooks {
    on_load: Hook,
    on_unload: Hook,
}

/// One instance per load: a loader holding it would look like a running call.
struct TestPlugin(Arc<Hooks>);

impl Plugin for TestPlugin {
    fn on_load(&self, context: Arc<Context>) -> PluginFuture<'_, Result<(), String>> {
        (self.0.on_load)(context)
    }

    fn on_unload(&self, context: Arc<Context>) -> PluginFuture<'_, Result<(), String>> {
        (self.0.on_unload)(context)
    }
}

/// Loads `<name>.test` files from memory, counting released libraries.
#[derive(Default)]
struct TestLoader {
    plugins: SyncMutex<HashMap<PathBuf, Arc<Hooks>>>,
    dependencies: SyncMutex<HashMap<PathBuf, Vec<String>>>,
    data_packs: SyncMutex<HashMap<PathBuf, Vec<u8>>>,
    unloaded: AtomicU64,
    /// Without `can_unload`
    resident: bool,
}

impl TestLoader {
    fn add(&self, name: &str, on_load: Hook, on_unload: Hook) -> PathBuf {
        let path = PathBuf::from(format!("{name}.test"));
        self.plugins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.clone(), Arc::new(Hooks { on_load, on_unload }));
        path
    }

    fn depend(&self, path: &Path, on: &str) {
        self.dependencies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf(), vec![on.to_string()]);
    }

    fn bring_pack(&self, path: &Path, files: &[(&str, &str)]) {
        self.data_packs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf(), zipped(files));
    }

    fn unloaded(&self) -> u64 {
        self.unloaded.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl PluginLoader for TestLoader {
    fn load<'a>(&'a self, path: &'a Path) -> loader::PluginLoadFuture<'a> {
        Box::pin(async move {
            let hooks = self
                .plugins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(path)
                .cloned()
                .ok_or(LoaderError::InvalidLoaderData)?;
            let plugin: Arc<dyn Plugin> = Arc::new(TestPlugin(hooks));
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let metadata = PluginMetadata {
                name: name.into_owned(),
                version: "1".to_string(),
                authors: Vec::new(),
                description: String::new(),
                dependencies: self
                    .dependencies
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(path)
                    .cloned()
                    .unwrap_or_default(),
                permissions: Vec::new(),
            };
            let data_pack = self
                .data_packs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(path)
                .cloned();
            let data: Box<dyn Any + Send + Sync> = match data_pack {
                Some(zip) => {
                    Box::new(HashedPluginData::new(b"", Box::new(())).with_data_pack(Some(zip)))
                }
                None => Box::new(()),
            };
            Ok((plugin, metadata, data))
        })
    }

    fn can_load(&self, path: &Path) -> bool {
        self.plugins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(path)
    }

    fn unload(&self, _data: Box<dyn Any + Send + Sync>) -> loader::PluginUnloadFuture<'_> {
        // Counted when it runs, not when it is created
        Box::pin(async {
            self.unloaded
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })
    }

    fn can_unload(&self) -> bool {
        !self.resident
    }
}

fn zipped(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, contents) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(contents.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The first line of a function of the loaded data packs.
fn function_line(data_packs: &DatapackManager, name: &str) -> Option<String> {
    data_packs
        .get_functions()
        .remove(name)
        .map(|lines| lines[0].clone())
}

#[derive(Clone)]
struct TestService;

impl Payload for TestService {
    fn get_name_static() -> &'static str {
        "test_service"
    }

    fn get_name(&self) -> &'static str {
        "test_service"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

struct NoopHandler;

impl EventRoHandler<TestService> for NoopHandler {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        _event: &'a TestService,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

#[test]
fn handlers_run_by_priority_then_registration_order() {
    let mut handlers = Vec::new();
    for (source, priority) in [
        ("normal-1", EventPriority::Normal),
        ("highest", EventPriority::Highest),
        ("lowest", EventPriority::Lowest),
        ("normal-2", EventPriority::Normal),
        ("low", EventPriority::Low),
        ("high", EventPriority::High),
    ] {
        let handler = TypedEventRoHandler::<TestService, _> {
            handler: Arc::new(NoopHandler),
            priority,
            source: Some(source.to_string()),
            _phantom: std::marker::PhantomData,
        };
        insert_handler(&mut handlers, Arc::new(handler));
    }
    let order: Vec<_> = handlers
        .iter()
        .filter_map(|handler| handler.source())
        .collect();
    assert_eq!(
        order,
        ["lowest", "low", "normal-1", "normal-2", "high", "highest"]
    );
}

#[test]
fn service_under_two_names_is_drained_once() {
    let payload: Arc<dyn Payload> = Arc::new(TestService);
    let mut services = Services::default();
    for name in ["one", "two"] {
        let service = Service {
            owner: "p".to_string(),
            payload: Arc::clone(&payload),
        };
        services.insert(name.to_string(), service);
    }
    drop(payload);

    let registrations = Registrations {
        handlers: Vec::new(),
        services: services.take_owned("p"),
        loaders: Vec::new(),
    };
    assert!(!registrations.in_use());
}

#[test]
fn registering_a_service_again_retires_nothing() {
    let payload: Arc<dyn Payload> = Arc::new(TestService);
    let mut services = Services::default();
    for _ in 0..2 {
        let service = Service {
            owner: "p".to_string(),
            payload: Arc::clone(&payload),
        };
        services.insert("one".to_string(), service);
    }
    assert!(services.replaced.is_empty());
}

/// Waits on initializations that name a plugin of manager `id`.
fn init_waits_of(id: u64) -> usize {
    INIT_WAITS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|((waiter, _), (awaited, _))| *waiter == id || *awaited == id)
        .count()
}

fn ok() -> Hook {
    hook(|_| async { Ok(()) })
}

#[tokio::test]
async fn permission_decisions_use_the_loaded_artifact() {
    let plugins = tempfile::tempdir().unwrap();
    let test_loader = TestLoader::default();
    let path = test_loader.add("in-memory", ok(), ok());
    let loader: Arc<dyn PluginLoader> = Arc::new(test_loader);
    let (instance, mut metadata, data) = loader.load(&path).await.unwrap();
    metadata
        .permissions
        .push(permissions::FS_READ_DATA.to_owned());
    let manager = PluginManager::default();
    let config = PluginsConfig {
        ask_permission_confirmation: false,
        ..Default::default()
    };

    // A loader without a snapshot can still load, but cannot create reusable approvals.
    let library = PendingLibrary::new(&loader, data);
    let (grants, _) = manager
        .check_permissions_cached(&library, &metadata, plugins.path(), &config)
        .await;
    assert_eq!(grants.as_ref(), Some(&metadata.permissions));
    let data = library.claim().unwrap();
    assert_eq!(plugins.path().read_dir().unwrap().count(), 0);

    // Neither old format establishes which binary the operator made a decision about.
    let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let refusal = cache::PermissionCacheEntry {
        denied: metadata.permissions.clone(),
        ..Default::default()
    };
    let legacy = serde_json::json!({"entries": {digest: &refusal}});
    std::fs::write(
        plugins.path().join("permission_cache.json"),
        legacy.to_string(),
    )
    .unwrap();
    refusal
        .save(
            &plugins
                .path()
                .join("permission_cache")
                .join(format!("{digest}.json")),
        )
        .await
        .unwrap();
    let library = PendingLibrary::new(&loader, Box::new(HashedPluginData::new(b"abc", data)));
    let (grants, _) = manager
        .check_permissions_cached(&library, &metadata, plugins.path(), &config)
        .await;
    assert_eq!(grants.as_ref(), Some(&metadata.permissions));
    let entry_path = plugins
        .path()
        .join(PERMISSION_CACHE_DIR)
        .join(format!("{digest}.json"));
    let mut cached = cache::PermissionCacheEntry::load(&entry_path)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cached.granted, metadata.permissions);
    cached.load = false;
    cached.save(&entry_path).await.unwrap();
    let (grants, _) = manager
        .check_permissions_cached(&library, &metadata, plugins.path(), &config)
        .await;
    assert!(grants.is_none());
    library.discard(instance).await;
}

/// A server with its world in `world`, loading plugins through `loader`.
async fn test_server(world: &tempfile::TempDir, loader: Arc<TestLoader>) -> Arc<Server> {
    test_server_with(
        world,
        loader,
        puffkin_config::AdvancedConfiguration::default(),
    )
    .await
}

async fn test_server_with(
    world: &tempfile::TempDir,
    loader: Arc<TestLoader>,
    config: puffkin_config::AdvancedConfiguration,
) -> Arc<Server> {
    let basic = puffkin_config::BasicConfiguration {
        default_level_name: world.path().to_string_lossy().into_owned(),
        ..Default::default()
    };
    let vanilla_data = crate::data::VanillaData {
        banned_ip_list: SyncRwLock::default(),
        banned_player_list: SyncRwLock::default(),
        operator_config: SyncRwLock::default(),
        user_cache: SyncRwLock::default(),
        whitelist_config: SyncRwLock::default(),
    };
    Server::new(
        basic,
        config,
        vanilla_data,
        vec![loader],
        crate::content::Content::EMPTY,
    )
    .await
    .expect("a fresh world sets up")
}

#[tokio::test]
async fn data_packs_of_plugins_load_before_the_world_packs() {
    let world = tempfile::tempdir().unwrap();
    let plugins = world.path().join("plugins");
    let world_pack = world.path().join("datapacks/own");
    std::fs::create_dir_all(world_pack.join("data/test/function")).unwrap();
    std::fs::write(
        world_pack.join("pack.mcmeta"),
        r#"{"pack":{"description":""}}"#,
    )
    .unwrap();
    std::fs::write(world_pack.join("data/test/function/both.mcfunction"), "own").unwrap();

    let loader = Arc::new(TestLoader::default());
    // What an earlier run left
    let leftover = plugins.join("cache/data_packs/old");
    std::fs::create_dir_all(&leftover).unwrap();
    for (name, escaping) in [("good", "data/a"), ("bad", "../../../../escaped")] {
        let file = plugins.join(name);
        let path = loader.add(&file.to_string_lossy(), ok(), ok());
        std::fs::write(&path, "").unwrap();
        loader.bring_pack(
            &path,
            &[
                (&format!("data/test/function/{name}.mcfunction"), "plugin"),
                ("data/test/function/both.mcfunction", "plugin"),
                (escaping, ""),
            ],
        );
    }
    let manager = PluginManager::new(vec![loader]);
    let data_packs = DatapackManager::new();
    manager
        .prepare_plugins(&plugins, &PluginsConfig::default(), &data_packs)
        .await
        .unwrap();
    assert!(!leftover.exists());
    assert!(!world.path().join("escaped").exists());

    let load = || {
        let recipes = crate::server::recipe::RecipeManager::new();
        data_packs.load_all(world.path(), &["file/own".to_owned()], &recipes);
    };
    load();
    assert_eq!(
        function_line(&data_packs, "test:good").as_deref(),
        Some("plugin")
    );
    assert_eq!(
        function_line(&data_packs, "test:both").as_deref(),
        Some("own")
    );
    assert_eq!(function_line(&data_packs, "test:bad"), None);
    assert!(!data_packs.plugin_packs_changed());

    drop(manager);
    assert!(data_packs.plugin_packs_changed());
    load();
    assert_eq!(function_line(&data_packs, "test:good"), None);
    let left = std::fs::read_dir(plugins.join("cache/data_packs")).unwrap();
    assert_eq!(left.count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_takes_its_data_pack_along() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let check = |result: Result<(), String>| {
        hook(move |context: Arc<Context>| {
            let line = function_line(&context.server.datapack_manager, "test:f");
            assert_eq!(line.as_deref(), Some("plugin"));
            let result = result.clone();
            async { result }
        })
    };
    let add = |name: &str, on_load| {
        let file = world.path().join("plugins").join(name);
        let path = loader.add(&file.to_string_lossy(), on_load, ok());
        loader.bring_pack(&path, &[("data/test/function/f.mcfunction", "plugin")]);
        path
    };
    let good = add("good", check(Ok(())));
    let failing = add("failing", check(Err("no".to_string())));
    let server = test_server(&world, loader).await;
    let has_function = || function_line(&server.datapack_manager, "test:f").is_some();

    let manager = &server.plugin_manager;
    manager.try_load_plugin(&server, &good).await.unwrap();
    assert!(has_function());
    let enabled = DatapackManager::get_enabled_packs(&server);
    assert!(enabled.contains(&"plugin/good".to_owned()));
    assert!(DatapackManager::disable_pack(&server, "plugin/good").is_err());
    manager.unload_plugin("good").await.unwrap();
    assert!(!has_function());

    let error = manager.try_load_plugin(&server, &failing).await.err();
    assert!(error.unwrap().to_string().contains("no"));
    assert!(!has_function());
}

/// Waits for `condition`, failing the test after the drain timeout and a margin.
async fn eventually(condition: impl Fn() -> bool) {
    let waited = tokio::time::timeout(HANDLER_DRAIN_TIMEOUT * 2, async {
        while !condition() {
            tokio::time::sleep(HANDLER_DRAIN_POLL).await;
        }
    })
    .await;
    assert!(waited.is_ok(), "condition never held");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelled_unload_still_releases_the_plugin() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let started = Arc::new(Notify::new());
    let finish = Arc::new(Notify::new());
    let (on_started, on_finish) = (Arc::clone(&started), Arc::clone(&finish));
    let path = loader.add(
        "a",
        ok(),
        hook(move |_| {
            let (started, finish) = (Arc::clone(&on_started), Arc::clone(&on_finish));
            async move {
                started.notify_one();
                finish.notified().await;
                Ok(())
            }
        }),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &path).await.is_ok());

    // The caller gives up while on_unload runs
    tokio::select! {
        _ = manager.unload_plugin("a") => panic!("on_unload is still blocked"),
        () = started.notified() => {}
    }
    finish.notify_one();

    eventually(|| !manager.is_plugin_loaded("a")).await;
    assert_eq!(loader.unloaded(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_owner_does_not_wait_on_a_child_waiting_for_it() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader::default());
    let waiting = Arc::new(Notify::new());
    let child_waiting = Arc::clone(&waiting);
    let child = child_loader.add(
        "c",
        hook(move |context| {
            let waiting = Arc::clone(&child_waiting);
            async move {
                waiting.notify_one();
                context
                    .plugin_manager
                    .wait_for_plugin("p")
                    .await
                    .map_err(|e| e.to_string())
            }
        }),
        ok(),
    );
    let owner_loader = SyncMutex::new(Some(Arc::clone(&child_loader)));
    let owner = loader.add(
        "p",
        hook(move |context| {
            let child_loader = owner_loader
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            let (waiting, child) = (Arc::clone(&waiting), child.clone());
            async move {
                let Some(child_loader) = child_loader else {
                    return Err("loaded twice".to_string());
                };
                context.register_plugin_loader(child_loader).await;
                // Its own task: the child's wait on this on_load is not seen as a cycle
                let server = Arc::clone(&context.server);
                tokio::spawn(async move {
                    server.plugin_manager.try_load_plugin(&server, &child).await
                });
                waiting.notified().await;
                Err("owner fails".to_string())
            }
        }),
        ok(),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    drop(child_loader);

    let loaded = tokio::time::timeout(
        HANDLER_DRAIN_TIMEOUT * 2,
        server.plugin_manager.try_load_plugin(&server, &owner),
    )
    .await;
    assert!(matches!(loaded, Ok(Err(_))), "owner cleanup hung");
    assert!(!server.plugin_manager.is_plugin_loaded("c"));
    assert_eq!(loader.unloaded(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_that_fails_to_load_leaves_no_containers() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let on_load = |context: Arc<Context>| async move {
        let (title, screen) = (TextComponent::empty(), WindowType::Hopper);
        let kind = ContainerKind::new("c:box".to_owned(), title, screen, Vec::new())?;
        context.register_container_kind(kind)?;
        Err("too late".to_owned())
    };
    let plugin = loader.add("c", hook(on_load), ok());
    let server = test_server(&world, loader).await;

    let loaded = server.plugin_manager.try_load_plugin(&server, &plugin);
    assert!(loaded.await.is_err());
    assert!(server.container_kinds.are_used());
    assert!(server.container_kinds.find("c:box").kind().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn retried_files_load_after_their_dependencies() {
    let world = tempfile::tempdir().unwrap();
    let server = test_server(&world, Arc::new(TestLoader::default())).await;
    let manager = &server.plugin_manager;

    // A chain, so the set's order is almost never the dependency order
    let late = Arc::new(TestLoader::default());
    for i in 0..6 {
        let path = late.add(&format!("p{i}"), ok(), ok());
        if i > 0 {
            late.depend(&path, &format!("p{}", i - 1));
        }
        manager.unloaded_files.write().await.insert(path);
    }

    let retry = manager.add_loader(&server, late).await;
    assert!(matches!(retry, LoaderRetry::Loaded(6)));
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_missing_a_dependency_loads_once_a_loader_brings_it() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let dependent = loader.add("c", ok(), ok());
    loader.depend(&dependent, "d");
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &dependent).await.is_err());

    let late = Arc::new(TestLoader::default());
    let dependency = late.add("d", ok(), ok());
    manager.unloaded_files.write().await.insert(dependency);
    let retry = manager.add_loader(&server, late).await;
    assert!(matches!(retry, LoaderRetry::Loaded(2)));
    assert!(manager.is_plugin_active("c"));
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_of_a_resident_plugin_stays_in_reload_all() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader {
        resident: true,
        ..TestLoader::default()
    });
    let child = child_loader.add("c", ok(), ok());
    let owner_loader = SyncMutex::new(Some(child_loader));
    let owner = loader.add(
        "p",
        hook(move |context| {
            let child_loader = owner_loader
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            async move {
                if let Some(child_loader) = child_loader {
                    context.register_plugin_loader(child_loader).await;
                }
                Ok(())
            }
        }),
        ok(),
    );
    let other = loader.add("q", ok(), ok());
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    for path in [&owner, &other, &child] {
        assert!(manager.try_load_plugin(&server, path).await.is_ok());
    }

    let resident = manager.resident_plugins().await;
    assert_eq!(resident, HashSet::from(["p".to_string(), "c".to_string()]));
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_turned_resident_after_the_snapshot_is_kept() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader {
        resident: true,
        ..TestLoader::default()
    });
    let child = child_loader.add("c", ok(), ok());
    let owner_loader = SyncMutex::new(Some(child_loader));
    let owner = loader.add(
        "p",
        hook(move |context| {
            let child_loader = owner_loader
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            async move {
                if let Some(child_loader) = child_loader {
                    context.register_plugin_loader(child_loader).await;
                }
                Ok(())
            }
        }),
        ok(),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &owner).await.is_ok());
    assert!(manager.resident_plugins().await.is_empty());

    // The child starts after the snapshot, before the owner is claimed
    assert!(manager.try_load_plugin(&server, &child).await.is_ok());
    assert!(manager.unload("p", None, true).await.is_ok());
    assert!(manager.is_plugin_active("p"));
    assert!(manager.is_plugin_active("c"));
}

#[tokio::test(flavor = "multi_thread")]
async fn child_of_an_unloading_owner_goes_to_another_loader() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader::default());
    let child = child_loader.add("c", ok(), ok());
    let owner = loader.add("p", ok(), ok());
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &owner).await.is_ok());

    let context = manager
        .plugins
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|p| p.metadata.name == "p")
        .map(|p| Arc::clone(&p.context))
        .expect("p was just loaded");
    // Not in its on_load: files would be tried again in the background then, maybe only once
    // the child is one of them
    context
        .register_plugin_loader(Arc::clone(&child_loader) as _)
        .await;
    // Where unload stands right after it closes the owner, before the children snapshot
    context.close();
    // Another loader for the file, the refused child goes to it
    let other = Arc::new(TestLoader::default());
    other.add("c", ok(), ok());
    manager.add_loader(&server, other).await;

    // A load that picked the loader before the close: loads skip it after
    let (instance, metadata, loader_data) = child_loader.load(&child).await.unwrap();
    let picked: Arc<dyn PluginLoader> = Arc::clone(&child_loader) as _;
    let reserved = manager
        .spawn_plugin_initialization(
            Arc::clone(&server),
            PendingLibrary::new(&picked, loader_data),
            instance,
            metadata,
            child.clone(),
        )
        .await;
    // The caller gets the load through the other loader
    let (_, task) = reserved.expect("loaded again through the other loader");
    assert!(matches!(task.await, Ok(Ok(()))));
    assert_eq!(child_loader.unloaded(), 1);
    assert!(manager.is_plugin_loaded("c"));
    assert!(!manager.unloaded_files.read().await.contains(&child));
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_context_refuses_commands_and_permissions() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let path = loader.add("a", ok(), ok());
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &path).await.is_ok());
    let context = manager
        .plugins
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|p| p.metadata.name == "a")
        .map(|p| Arc::clone(&p.context))
        .expect("a was just loaded");

    context.seal();
    context.register_command(
        crate::command::argument_builder::command("late", ""),
        "late",
    );
    assert!(!context.has_commands());
    let permission = puffkin_util::permission::Permission::new(
        "a:late",
        "",
        puffkin_util::permission::PermissionDefault::Allow,
    );
    assert!(context.register_permission(permission).is_err());
    assert!(!server.permission_manager.registry.has_permission("a:late"));
}

/// `p`, which registers `child_loader` as its loader on its first load.
fn owner_of(loader: &TestLoader, child_loader: &Arc<TestLoader>) -> PathBuf {
    let child_loader = SyncMutex::new(Some(Arc::clone(child_loader)));
    loader.add(
        "p",
        hook(move |context| {
            let child_loader = child_loader
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            async move {
                if let Some(child_loader) = child_loader {
                    context.register_plugin_loader(child_loader).await;
                }
                Ok(())
            }
        }),
        ok(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn hot_reloaded_owner_brings_its_children_back() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    // One child loader per load of the owner
    let mut child = PathBuf::new();
    let mut child_loaders = Vec::new();
    for _ in 0..2 {
        let child_loader = Arc::new(TestLoader::default());
        child = child_loader.add("c", ok(), ok());
        child_loaders.push(child_loader);
    }
    let owner = loader.add(
        "p",
        registers_one_of(Arc::new(SyncMutex::new(child_loaders))),
        ok(),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &owner).await.is_ok());
    assert!(manager.try_load_plugin(&server, &child).await.is_ok());

    manager.hot_reload(&server, &owner).await;
    eventually(|| manager.is_plugin_active("p")).await;
    assert!(manager.is_plugin_active("c"));
}

/// A loader hook handing out one of `loaders` per load.
fn registers_one_of(loaders: Arc<SyncMutex<Vec<Arc<TestLoader>>>>) -> Hook {
    hook(move |context| {
        let loader = loaders.lock().unwrap_or_else(PoisonError::into_inner).pop();
        async move {
            if let Some(loader) = loader {
                context.register_plugin_loader(loader).await;
            }
            Ok(())
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn hot_reloaded_owner_brings_back_a_child_depending_on_a_later_one() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    // p loads q and d, q loads c, d depends on c. Fresh loaders per load of their owner
    let outer: Arc<SyncMutex<Vec<Arc<TestLoader>>>> = Arc::default();
    let inner: Arc<SyncMutex<Vec<Arc<TestLoader>>>> = Arc::default();
    let (mut q, mut d, mut c) = (PathBuf::new(), PathBuf::new(), PathBuf::new());
    for _ in 0..2 {
        let p_loader = Arc::new(TestLoader::default());
        q = p_loader.add("q", registers_one_of(Arc::clone(&inner)), ok());
        d = p_loader.add("d", ok(), ok());
        p_loader.depend(&d, "c");
        let q_loader = Arc::new(TestLoader::default());
        c = q_loader.add("c", ok(), ok());
        outer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(p_loader);
        inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(q_loader);
    }
    let owner = loader.add("p", registers_one_of(outer), ok());
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    for path in [&owner, &q, &c, &d] {
        assert!(manager.try_load_plugin(&server, path).await.is_ok());
    }

    manager.hot_reload(&server, &owner).await;
    // The new loader also retries d on its own, that load can still run
    for name in ["p", "q", "c", "d"] {
        eventually(|| manager.is_plugin_active(name)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_unload_waits_for_a_failed_child_cleanup() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader::default());
    let (started, finish) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (on_started, on_finish) = (Arc::clone(&started), Arc::clone(&finish));
    let child = child_loader.add(
        "c",
        hook(|context| async move {
            // Its code stays in the tree, so p's library stays for good
            context.register_command(
                crate::command::argument_builder::command("late", ""),
                "late",
            );
            Err("child fails".to_string())
        }),
        hook(move |_| {
            let (started, finish) = (Arc::clone(&on_started), Arc::clone(&on_finish));
            async move {
                started.notify_one();
                finish.notified().await;
                Ok(())
            }
        }),
    );
    let owner = owner_of(&loader, &child_loader);
    let server = test_server(&world, Arc::clone(&loader)).await;
    // A loader held from outside counts as in use
    drop(child_loader);
    assert!(
        server
            .plugin_manager
            .try_load_plugin(&server, &owner)
            .await
            .is_ok()
    );

    let loading = Arc::clone(&server);
    tokio::spawn(async move {
        loading
            .plugin_manager
            .try_load_plugin(&loading, &child)
            .await
    });
    started.notified().await;

    // The child's commands pin p, so p's library must stay
    let unloading = Arc::clone(&server);
    let unload = tokio::spawn(async move { unloading.plugin_manager.unload_plugin("p").await });
    // Lets p's unload reach the child before its cleanup goes on
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !unload.is_finished(),
        "p's unload did not wait for the child"
    );

    finish.notify_one();
    let unload = unload.await;
    assert!(
        matches!(&unload, Ok(Err(e)) if e.is_library_in_use()),
        "{unload:?}"
    );
    assert_eq!(loader.unloaded(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn child_waiting_on_the_unloading_caller_is_unloaded_later() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader::default());
    let child = child_loader.add(
        "c",
        hook(|context| async move {
            context
                .plugin_manager
                .wait_for_initialization("x")
                .await
                .map_err(|e| e.to_string())
        }),
        ok(),
    );
    let owner = owner_of(&loader, &child_loader);
    let unloaded = Arc::new(SyncMutex::new(None));
    let result = Arc::clone(&unloaded);
    let caller = loader.add(
        "x",
        hook(move |context| {
            let (result, child) = (Arc::clone(&result), child.clone());
            async move {
                let manager = Arc::clone(&context.plugin_manager);
                let server = Arc::clone(&context.server);
                // Its own task: the child's wait on this on_load is not seen as a cycle
                tokio::spawn(async move {
                    server.plugin_manager.try_load_plugin(&server, &child).await
                });
                eventually(|| init_waits_of(manager.id) > 0).await;
                // The child's unload waits on this on_load, so it is a cycle here
                let started = std::time::Instant::now();
                let unload = manager.unload_plugin("p").await;
                *result.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some((unload, started.elapsed()));
                Ok(())
            }
        }),
        ok(),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &owner).await.is_ok());
    assert!(manager.try_load_plugin(&server, &caller).await.is_ok());

    let (unload, took) = unloaded
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .expect("x unloaded p");
    // Kept for the deferred child right away, not after the drain timed out
    assert!(took < HANDLER_DRAIN_TIMEOUT, "took {took:?}");
    assert!(unload.is_err_and(|e| e.is_library_in_use()));
    assert_eq!(
        loader.unloaded(),
        0,
        "p released under an initializing child"
    );
    eventually(|| !manager.is_plugin_loaded("c")).await;
    eventually(|| child_loader.unloaded() == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn retried_child_waiting_on_its_owner_does_not_hang() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader::default());
    let child = child_loader.add(
        "c",
        hook(|context| async move {
            context
                .plugin_manager
                .wait_for_initialization("p")
                .await
                .map_err(|e| e.to_string())
        }),
        ok(),
    );
    let owner = owner_of(&loader, &child_loader);
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    // No loader for it yet, so it waits for one
    assert!(manager.try_load_plugin(&server, &child).await.is_err());

    // p's on_load adds the loader, which retries c, and c waits on p
    let loaded = tokio::time::timeout(
        HANDLER_DRAIN_TIMEOUT,
        manager.try_load_plugin(&server, &owner),
    )
    .await;
    assert!(matches!(loaded, Ok(Ok(_))), "{loaded:?}");
    // c's wait on p ends once p is loaded, it is not refused as a cycle
    eventually(|| manager.is_plugin_active("c")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unloading_an_old_load_does_not_wait_on_a_new_one() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let (release, first) = (Arc::new(Notify::new()), Arc::new(AtomicBool::new(true)));
    let (on_release, on_first) = (Arc::clone(&release), Arc::clone(&first));
    let path = loader.add(
        "a",
        hook(move |_| {
            let (release, first) = (Arc::clone(&on_release), Arc::clone(&on_first));
            async move {
                // The second load stays in on_load until released
                if !first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    release.notified().await;
                }
                Ok(())
            }
        }),
        ok(),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    let old = manager.try_load_plugin(&server, &path).await.unwrap();
    manager.unload_plugin("a").await.unwrap();
    let (_, task) = manager.start_loading_plugin(&server, &path).await.unwrap();

    let unload = tokio::time::timeout(HANG_TIMEOUT, manager.unload_loaded(&old)).await;
    assert!(
        matches!(unload, Ok(Err(ManagerError::PluginNotFound(_)))),
        "{unload:?}"
    );
    release.notify_one();
    assert!(matches!(task.await, Ok(Ok(()))));
}

#[tokio::test(flavor = "multi_thread")]
async fn replacement_unloading_its_predecessor_is_not_a_deadlock() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let old: Arc<SyncMutex<Option<PluginId>>> = Arc::default();
    let result = Arc::new(SyncMutex::new(None));
    let (on_old, on_result) = (Arc::clone(&old), Arc::clone(&result));
    let path = loader.add(
        "a",
        hook(move |context| {
            let old = on_old
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let result = Arc::clone(&on_result);
            async move {
                // The second load unloads the first, which is gone already
                if let Some(old) = old {
                    let unload = context.plugin_manager.unload_loaded(&old).await;
                    *result.lock().unwrap_or_else(PoisonError::into_inner) = Some(unload);
                }
                Ok(())
            }
        }),
        ok(),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    let first = manager.try_load_plugin(&server, &path).await.unwrap();
    manager.unload_plugin("a").await.unwrap();
    *old.lock().unwrap_or_else(PoisonError::into_inner) = Some(first);
    assert!(manager.try_load_plugin(&server, &path).await.is_ok());

    let unload = result.lock().unwrap_or_else(PoisonError::into_inner).take();
    assert!(
        matches!(unload, Some(Err(ManagerError::PluginNotFound(_)))),
        "{unload:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn retried_child_depending_on_its_owner_loads() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader::default());
    let child = child_loader.add("c", ok(), ok());
    child_loader.depend(&child, "p");
    let retry = Arc::new(SyncMutex::new(None));
    let (on_retry, owner_loader) = (Arc::clone(&retry), Arc::clone(&child_loader));
    let owner = loader.add(
        "p",
        hook(move |context| {
            let (retry, child_loader) = (Arc::clone(&on_retry), Arc::clone(&owner_loader));
            async move {
                let added = context.register_plugin_loader(child_loader).await;
                *retry.lock().unwrap_or_else(PoisonError::into_inner) = Some(added);
                Ok(())
            }
        }),
        ok(),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    // No loader for it yet, so it waits for one
    assert!(manager.try_load_plugin(&server, &child).await.is_err());

    assert!(manager.try_load_plugin(&server, &owner).await.is_ok());
    assert_eq!(
        retry.lock().unwrap_or_else(PoisonError::into_inner).take(),
        Some(LoaderRetry::Pending)
    );
    // c's dependency on p is met once p is loaded
    eventually(|| manager.is_plugin_active("c")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn loader_is_registered_once() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    let other = Arc::new(TestLoader::default());
    other.add("c", ok(), ok());
    let added = manager.add_loader(&server, Arc::clone(&other) as _).await;
    assert_eq!(added, LoaderRetry::Loaded(0));
    let again = manager.add_loader(&server, other).await;
    assert_eq!(again, LoaderRetry::Refused);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_child_of_a_resident_loader_keeps_its_owner() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let child_loader = Arc::new(TestLoader {
        resident: true,
        ..TestLoader::default()
    });
    let child = child_loader.add(
        "c",
        hook(|_| async { Err("child fails".to_string()) }),
        ok(),
    );
    let owner = owner_of(&loader, &child_loader);
    let server = test_server(&world, Arc::clone(&loader)).await;
    // A loader held from outside counts as in use
    drop(child_loader);
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &owner).await.is_ok());
    assert!(manager.try_load_plugin(&server, &child).await.is_err());

    // The child's leaked runtime may still run the loader's code, which is p's
    let unload = manager.unload_plugin("p").await;
    assert!(unload.is_err_and(|e| e.is_library_in_use()));
    assert_eq!(loader.unloaded(), 0);
}

#[tokio::test]
async fn same_named_plugin_of_another_manager_is_not_a_deadlock() {
    let manager = Arc::new(PluginManager::new(Vec::new()));
    let other = PluginManager::new(Vec::new());
    manager
        .plugin_states
        .write()
        .await
        .insert("a".to_string(), PluginState::Loading);

    // other's "a" loading does not make waiting on this manager's "a" a self-wait
    INITIALIZING_PLUGIN
        .scope((other.id, "a".to_string()), async {
            // Polled on this task, so the wait sees other's scope
            let mut wait = std::pin::pin!(manager.wait_for_all_plugins());
            assert!(futures::poll!(&mut wait).is_pending());
            manager
                .plugin_states
                .write()
                .await
                .insert("a".to_string(), PluginState::Loaded);
            manager.state_notify.notify_waiters();
            assert!(matches!(wait.await, Ok(())));
        })
        .await;
}

#[tokio::test]
async fn on_load_wait_cycles_fail_instead_of_hanging() {
    let manager = Arc::new(PluginManager::new(Vec::new()));
    let mut states = manager.plugin_states.write().await;
    states.insert("a".to_string(), PluginState::Loading);
    states.insert("b".to_string(), PluginState::Loading);
    drop(states);

    // An on_load waiting on itself
    let own = INITIALIZING_PLUGIN
        .scope(
            (manager.id, "a".to_string()),
            manager.wait_for_initialization("a"),
        )
        .await;
    assert!(matches!(own, Err(ManagerError::InitializationDeadlock(_))));

    // b's on_load waits on a, so a's on_load must not wait on b
    let waiting = Arc::clone(&manager);
    let b_waits_on_a = tokio::spawn(
        INITIALIZING_PLUGIN.scope((manager.id, "b".to_string()), async move {
            waiting.wait_for_initialization("a").await
        }),
    );
    eventually(|| init_waits_of(manager.id) > 0).await;
    let mutual = tokio::time::timeout(
        HANDLER_DRAIN_TIMEOUT,
        INITIALIZING_PLUGIN.scope(
            (manager.id, "a".to_string()),
            manager.wait_for_initialization("b"),
        ),
    )
    .await;
    assert!(matches!(
        mutual,
        Ok(Err(ManagerError::InitializationDeadlock(_)))
    ));

    // Once a finishes, b's wait ends and leaves no edge behind
    manager
        .plugin_states
        .write()
        .await
        .insert("a".to_string(), PluginState::Loaded);
    manager.state_notify.notify_waiters();
    assert!(matches!(
        tokio::time::timeout(HANDLER_DRAIN_TIMEOUT, b_waits_on_a).await,
        Ok(Ok(Ok(())))
    ));
    assert_eq!(init_waits_of(manager.id), 0);
}

#[tokio::test]
async fn on_load_wait_cycles_across_managers_fail() {
    let first = Arc::new(PluginManager::new(Vec::new()));
    let second = Arc::new(PluginManager::new(Vec::new()));
    for manager in [&first, &second] {
        manager
            .plugin_states
            .write()
            .await
            .insert("p".to_string(), PluginState::Loading);
    }

    // first's p waits on second's p, so second's p must not wait on first's
    let awaited = Arc::clone(&second);
    let waiting = tokio::spawn(
        INITIALIZING_PLUGIN.scope((first.id, "p".to_string()), async move {
            awaited.wait_for_initialization("p").await
        }),
    );
    eventually(|| init_waits_of(second.id) > 0).await;
    let mutual = tokio::time::timeout(
        HANDLER_DRAIN_TIMEOUT,
        INITIALIZING_PLUGIN.scope(
            (second.id, "p".to_string()),
            first.wait_for_initialization("p"),
        ),
    )
    .await;
    assert!(matches!(
        mutual,
        Ok(Err(ManagerError::InitializationDeadlock(_)))
    ));

    second
        .plugin_states
        .write()
        .await
        .insert("p".to_string(), PluginState::Loaded);
    second.state_notify.notify_waiters();
    assert!(matches!(
        tokio::time::timeout(HANDLER_DRAIN_TIMEOUT, waiting).await,
        Ok(Ok(Ok(())))
    ));
}

use crate::plugin::events::server::ServerTickStartEvent;

#[tokio::test]
async fn queued_event_survives_caller_cancellation() {
    let (submitted, queued) = tokio::sync::oneshot::channel();
    let caller = tokio::spawn(async move {
        let slot = Arc::new(RwLock::new(Some(ServerTickStartEvent::new(3))));
        let slot_clone: Arc<RwLock<dyn EventSlot>> = slot.clone();
        let handle = QueuedEvent(QueuedEventInner::ReadWrite(
            slot_clone.try_write_owned().unwrap(),
        ));
        assert!(submitted.send(handle).is_ok());
        std::future::pending::<()>().await;
        drop(slot);
    });

    let mut handle = queued.await.unwrap();
    caller.abort();
    assert!(caller.await.unwrap_err().is_cancelled());
    handle.write::<ServerTickStartEvent>().unwrap().tick = 4;
    assert_eq!(handle.read::<ServerTickStartEvent>().unwrap().tick, 4);
}

#[tokio::test]
async fn queued_event_shares_edits_and_expires_after_dispatch() {
    let slot = Arc::new(RwLock::new(Some(ServerTickStartEvent::new(1))));

    {
        let mut blocking = QueuedEvent(QueuedEventInner::ReadWrite(
            (slot.clone() as Arc<RwLock<dyn EventSlot>>)
                .write_owned()
                .await,
        ));

        blocking.write::<ServerTickStartEvent>().unwrap().tick = 2;
    };

    {
        let mut notification = QueuedEvent(QueuedEventInner::ReadOnly(
            (slot.clone() as Arc<RwLock<dyn EventSlot>>)
                .read_owned()
                .await,
        ));

        assert!(notification.write::<ServerTickStartEvent>().is_none());
        assert_eq!(notification.read::<ServerTickStartEvent>().unwrap().tick, 2);
    };

    {
        let mut guard = slot.write().await;
        let event = guard.payload_mut().unwrap();
        event
            .as_any_mut()
            .downcast_mut::<ServerTickStartEvent>()
            .unwrap()
            .tick = 3;
    };

    {
        let guard = slot.read().await;
        let event = guard.payload().unwrap();
        assert_eq!(
            event
                .as_any()
                .downcast_ref::<ServerTickStartEvent>()
                .unwrap()
                .tick,
            3
        );
    };

    {
        let notification = QueuedEvent(QueuedEventInner::ReadOnly(
            (slot.clone() as Arc<RwLock<dyn EventSlot>>)
                .read_owned()
                .await,
        ));

        assert_eq!(notification.read::<ServerTickStartEvent>().unwrap().tick, 3);
    };

    assert_eq!(slot.write().await.take().unwrap().tick, 3);

    {
        let notification = QueuedEvent(QueuedEventInner::ReadOnly(
            (slot.clone() as Arc<RwLock<dyn EventSlot>>)
                .read_owned()
                .await,
        ));
        assert!(notification.read::<ServerTickStartEvent>().is_none());
    };

    {
        let mut blocking = QueuedEvent(QueuedEventInner::ReadWrite(
            (slot.clone() as Arc<RwLock<dyn EventSlot>>)
                .write_owned()
                .await,
        ));

        assert!(blocking.write::<ServerTickStartEvent>().is_none());
    };
    assert!(slot.read().await.payload().is_none());
}

#[tokio::test]
async fn topological_sort() {
    let plugins = vec![
        ("A".to_string(), vec!["B".to_string()]),
        ("B".to_string(), vec!["C".to_string()]),
        ("C".to_string(), vec![]),
    ];
    let (sorted, skipped) = PluginManager::topological_sort(&plugins);
    assert_eq!(sorted, vec!["C", "B", "A"]);
    assert!(skipped.is_empty());

    let plugins_complex = vec![
        ("A".to_string(), vec!["B".to_string(), "C".to_string()]),
        ("B".to_string(), vec!["D".to_string()]),
        ("C".to_string(), vec!["D".to_string()]),
        ("D".to_string(), vec![]),
    ];
    let (sorted, skipped) = PluginManager::topological_sort(&plugins_complex);
    // Multiple valid sorts possible, but D must be before B and C, and B, C must be before A.
    assert_eq!(sorted[0], "D");
    assert!(sorted[1] == "B" || sorted[1] == "C");
    assert!(sorted[2] == "B" || sorted[2] == "C");
    assert_eq!(sorted[3], "A");
    assert!(skipped.is_empty());

    let plugins_circular = vec![
        ("A".to_string(), vec!["B".to_string()]),
        ("B".to_string(), vec!["A".to_string()]),
    ];
    let (sorted, skipped) = PluginManager::topological_sort(&plugins_circular);
    assert!(sorted.is_empty());
    assert_eq!(
        skipped,
        vec![
            (
                "A".to_string(),
                "Circular dependency detected involving plugin: A".to_string()
            ),
            (
                "B".to_string(),
                "Circular dependency detected involving plugin: B".to_string()
            ),
        ]
    );

    let plugins_missing = vec![("A".to_string(), vec!["B".to_string()])];
    let (sorted, skipped) = PluginManager::topological_sort(&plugins_missing);
    assert!(sorted.is_empty());
    assert_eq!(
        skipped,
        vec![(
            "A".to_string(),
            "Plugin A depends on missing plugin: B".to_string()
        )]
    );
}

/// One plugin that can never load must not stop the rest.
#[tokio::test]
async fn topological_sort_skips_only_the_broken_plugin() {
    let plugins = vec![
        ("Healthy".to_string(), vec![]),
        ("Broken".to_string(), vec!["NotInstalled".to_string()]),
        ("NeedsHealthy".to_string(), vec!["Healthy".to_string()]),
    ];
    let (sorted, skipped) = PluginManager::topological_sort(&plugins);
    assert_eq!(sorted, vec!["Healthy", "NeedsHealthy"]);
    assert_eq!(
        skipped,
        vec![(
            "Broken".to_string(),
            "Plugin Broken depends on missing plugin: NotInstalled".to_string()
        )]
    );
}

/// Notes whether its caller stood still for it.
struct CallerHandler(SyncMutex<Vec<bool>>);

impl EventRoHandler<TestService> for CallerHandler {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        _event: &'a TestService,
    ) -> BoxFuture<'a, ()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(caller_stands_still());
        Box::pin(async {})
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn handlers_know_whether_a_thread_stands_still_for_them() {
    let world = tempfile::tempdir().unwrap();
    let server = test_server(&world, Arc::new(TestLoader::default())).await;
    let handler = Arc::new(CallerHandler(SyncMutex::default()));
    let manager = &server.plugin_manager;
    manager.register_nonblocking::<TestService, _>(
        Arc::clone(&handler),
        EventPriority::Normal,
        None,
    );

    manager.fire(&server, TestService).await;
    manager.fire_blocking(&server, TestService);

    let noted = handler.0.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*noted, [false, true]);
}

/// Edits an event and notes its tick after the handler itself is done.
struct LateHandler {
    is_blocking: bool,
    priority: EventPriority,
    edit: fn(&mut ServerTickStartEvent),
    seen: Arc<SyncMutex<Vec<i32>>>,
}

impl DynEventHandler for LateHandler {
    fn handle_dyn<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        mut event: QueuedEvent,
    ) -> BoxFuture<'a, ()> {
        let (edit, seen) = (self.edit, Arc::clone(&self.seen));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if let Some(event) = event.write() {
                edit(event);
            }
            let tick = event.read::<ServerTickStartEvent>().unwrap().tick;
            seen.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(tick);
        });
        Box::pin(async {})
    }

    fn is_blocking(&self) -> bool {
        self.is_blocking
    }

    fn get_priority(&self) -> &EventPriority {
        &self.priority
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn events_come_back_after_the_last_handler_let_go_of_them() {
    let world = tempfile::tempdir().unwrap();
    let server = test_server(&world, Arc::new(TestLoader::default())).await;
    let manager = &server.plugin_manager;
    let seen = Arc::new(SyncMutex::default());
    let register = |is_blocking, priority, edit| {
        let handler: Arc<dyn DynEventHandler> = Arc::new(LateHandler {
            is_blocking,
            priority,
            edit,
            seen: Arc::clone(&seen),
        });
        manager.register_dyn(ServerTickStartEvent::get_name_static(), &handler);
    };
    register(false, EventPriority::Lowest, |_| {});
    register(true, EventPriority::High, |event| event.tick += 1);
    register(true, EventPriority::Low, |event| event.tick *= 10);
    let noted = || std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner));

    let event = manager.fire(&server, ServerTickStartEvent::new(4)).await;
    assert_eq!(event.tick, 41);
    assert_eq!(noted(), [40, 41, 41]);

    let event = manager.fire_blocking(&server, ServerTickStartEvent::new(5));
    assert_eq!(event.tick, 51);
    assert_eq!(noted(), [50, 51, 51]);
}

/// A handler that waits for an answer from outside keeps the task of its leaving player running.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_unloads_the_plugin_a_player_task_waits_for() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let unloaded = Arc::new(Notify::new());
    let on_unloaded = Arc::clone(&unloaded);
    let path = loader.add(
        "a",
        ok(),
        hook(move |_| {
            on_unloaded.notify_one();
            async { Ok(()) }
        }),
    );
    let server = test_server(&world, loader).await;
    let loaded = server.plugin_manager.try_load_plugin(&server, &path).await;
    assert!(loaded.is_ok());

    let tasks = tokio_util::task::TaskTracker::new();
    tasks.spawn(async move { unloaded.notified().await });
    let server = crate::PuffkinServer {
        server,
        tcp_listener: None,
        nethernet_listener: None,
        standalone: false,
    };
    tokio::time::timeout(
        crate::PLAYER_TASK_LIMIT + HANDLER_DRAIN_TIMEOUT * 2,
        server.shutdown(&tasks),
    )
    .await
    .expect("shutdown waited for a player task that waits for a plugin");
    assert!(tasks.is_empty());
}

/// Waits for an answer from outside, then tells what it was asked about.
struct AskingHandler {
    answer: Arc<Notify>,
    done: Arc<Notify>,
}

impl EventRoHandler<TestService> for AskingHandler {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        _event: &'a TestService,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {
            self.answer.notified().await;
            self.done.notify_one();
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_waits_for_a_background_handler() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let (answer, done) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let handler = Arc::new(AskingHandler {
        answer: Arc::clone(&answer),
        done: Arc::clone(&done),
    });
    let path = loader.add(
        "a",
        hook(move |context| {
            context.register_event_background::<TestService, _>(Arc::clone(&handler));
            async { Ok(()) }
        }),
        ok(),
    );
    let server = test_server(&world, loader).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &path).await.is_ok());

    let event = tokio::time::timeout(HANG_TIMEOUT, manager.fire(&server, TestService));
    assert!(event.await.is_ok(), "the event waited for the handler");
    answer.notify_one();
    let answered = tokio::time::timeout(HANG_TIMEOUT, done.notified());
    assert!(answered.await.is_ok(), "the handler did not go on");
}

/// A task that never gets its answer must not keep the library, nor run on without the plugin.
#[tokio::test(flavor = "multi_thread")]
async fn unloading_stops_the_tasks_of_the_plugin() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let started = Arc::new(SyncMutex::new(None));
    let saved = Arc::new(SyncMutex::new(None));
    let (on_started, on_saved) = (Arc::clone(&started), Arc::clone(&saved));
    let path = loader.add(
        "a",
        hook(move |context| {
            let task = context.spawn_task(std::future::pending::<()>());
            *on_started.lock().unwrap() = Some((task, context));
            async { Ok(()) }
        }),
        // Plugins save their data here, so tasks still run
        hook(move |context| {
            let on_saved = Arc::clone(&on_saved);
            async move {
                let task = context.spawn_task(tokio::task::yield_now()).await;
                *on_saved.lock().unwrap() = task.ok();
                Ok(())
            }
        }),
    );
    let server = test_server(&world, Arc::clone(&loader)).await;
    let manager = &server.plugin_manager;
    assert!(manager.try_load_plugin(&server, &path).await.is_ok());
    let (task, context) = started.lock().unwrap().take().unwrap();

    let unloaded = tokio::time::timeout(HANG_TIMEOUT, manager.unload_plugin("a")).await;
    assert!(matches!(unloaded, Ok(Ok(()))), "{unloaded:?}");
    assert_eq!(loader.unloaded(), 1);
    assert_eq!(saved.lock().unwrap().take(), Some(Some(())));
    assert_eq!(task.await.unwrap(), None);
    assert_eq!(context.spawn_task(async {}).await.unwrap(), None);
}

/// The server polls the futures of native plugins on threads their Tokio knows nothing about.
#[test]
fn a_future_can_use_timers_without_a_runtime_around_it() {
    futures::executor::block_on(with_plugin_runtime(async {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }));
}

/// The context of this plugin while it runs.
fn running(server: &Server, name: &str) -> Arc<Context> {
    let context = server.plugin_manager.active_plugin_context(name);
    context.expect("the plugin runs")
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_decide_what_happens_after_a_crash() {
    let world = tempfile::tempdir().unwrap();
    let loader = Arc::new(TestLoader::default());
    let paths = ["again", "off", "needed"].map(|name| loader.add(name, ok(), ok()));
    let mut config = puffkin_config::AdvancedConfiguration::default();
    for (name, after_crash) in [("off", AfterCrash::Unload), ("needed", AfterCrash::Stop)] {
        let settings = PluginOverride {
            after_crash: Some(after_crash),
            ..Default::default()
        };
        (config.plugins.overrides).insert(name.to_owned(), settings);
    }
    let server = test_server_with(&world, loader, config).await;
    let manager = &server.plugin_manager;
    for path in &paths {
        manager.try_load_plugin(&server, path).await.unwrap();
    }

    let first = running(&server, "again");
    manager.handle_crash(&first, "").await;
    let second = running(&server, "again");
    assert!(!Arc::ptr_eq(&first, &second));
    // Too late, this one is gone already
    manager.handle_crash(&first, "").await;
    assert!(Arc::ptr_eq(&second, &running(&server, "again")));
    manager.handle_crash(&second, "").await;
    assert!(!manager.is_plugin_loaded("again"));

    manager.handle_crash(&running(&server, "off"), "").await;
    assert!(!manager.is_plugin_loaded("off"));
    assert!(!server.stop_token.is_cancelled());

    manager.handle_crash(&running(&server, "needed"), "").await;
    assert!(server.stop_token.is_cancelled());
}
