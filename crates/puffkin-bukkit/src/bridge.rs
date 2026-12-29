//! The running layer: its lifecycle, its ticks and what the server tells it.

use std::{
    path::Path,
    sync::{Arc, Weak, atomic::Ordering},
};

use puffkin_config::plugins::BukkitConfig;
use puffkin_core::build_info::version;
use puffkin_core::plugin::{
    Context, EventPriority, player::PlayerPermissionCheckEvent,
    server::server_tick_start::ServerTickStartEvent,
};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_world::world_info::MAXIMUM_SUPPORTED_WORLD_DATA_VERSION;
use soulshale_plugin_host::{
    Constants, Game, PluginHost, Protocol, ServerHost, Settings, http::HttpPortRef,
};

use crate::{
    commands, events, log,
    main_thread::{self, MainThread},
    minecraft,
    packets::{self, NoHttp, Packets},
    server::GameServer,
    server_properties,
    world::AllWorlds,
};

/// The server software's name, as plugins read it.
pub const BRAND: &str = "Puffkin";

pub struct Bridge {
    this: Weak<Self>,
    pub main: MainThread,
    pub host: PluginHost,
    pub game: Arc<GameServer>,
    pub registered: events::Registered,
    context: Arc<Context>,
}

/// Java suspends its threads with `SIGUSR2` unless this names another signal. It would take the
/// signal over from the server, which restarts on it.
#[cfg(target_os = "linux")]
fn keep_restart_signal() {
    const JAVA_SUSPEND_SIGNAL: &str = "_JAVA_SR_SIGNUM";
    if std::env::var_os(JAVA_SUSPEND_SIGNAL).is_none() {
        let signal = libc::SIGRTMAX() - 2;
        // SAFETY: plugins load before the server accepts players, when no other thread is in C
        // code that reads the environment. Rust's own reads are synchronized with this.
        unsafe { std::env::set_var(JAVA_SUSPEND_SIGNAL, signal.to_string()) };
    }
}

/// Returns the memory that starting Java and the plugins has freed. The layer's own cleanup runs
/// a minute after the start. With players online, the server trims once they have left.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
async fn trim_startup_memory(server: Arc<puffkin_core::server::Server>) {
    const AFTER_LAYER_CLEANUP: std::time::Duration = std::time::Duration::from_secs(65);
    tokio::time::sleep(AFTER_LAYER_CLEANUP).await;
    if server.get_player_count() == 0 {
        // SAFETY: glibc's malloc_trim is thread-safe and only releases free pages.
        server
            .runtime
            .spawn_blocking(|| unsafe { libc::malloc_trim(0) });
    }
}

impl Bridge {
    /// Loads and enables the layer and with it all Bukkit plugins.
    pub async fn start(
        context: Arc<Context>,
        plugins: &Path,
        config: &BukkitConfig,
    ) -> Result<Arc<Self>, String> {
        log::forward();
        #[cfg(target_os = "linux")]
        keep_restart_signal();
        let server = context.server.clone();
        if let Err(e) = server_properties::write(&server) {
            tracing::warn!(
                "Bukkit plugins see old settings, server.properties can't be written: {e}"
            );
        }
        let main = MainThread::spawn(server.runtime.clone())
            .map_err(|e| format!("cannot start the plugin thread: {e}"))?;
        let server_jar =
            minecraft::server_jar(plugins, config.download_minecraft, server.runtime.clone());
        let packets = Packets::new(&server.runtime)
            .map_err(|e| format!("cannot start the packet threads: {e}"))?;
        let packets = Arc::new(packets);
        let game = Arc::new(GameServer::new(server, packets.clone()));
        let settings = Settings {
            enabled: true,
            data_version: MAXIMUM_SUPPORTED_WORLD_DATA_VERSION,
            game: Game {
                minecraft: CURRENT_MC_VERSION.to_string(),
                protocol: CURRENT_MC_VERSION.protocol_version(),
                brand: BRAND.to_owned(),
                version: version().to_owned(),
            },
            server_jar,
            packet_protocol: Some(Protocol(packets.clone())),
            http_port: Some(HttpPortRef(Arc::new(NoHttp))),
            fired_events: Some(events::fired()),
            constants: Some(Constants(game.clone())),
            ..Settings::default()
        };
        let plugins = plugins.to_owned();
        let runner = main.clone();
        let bridge = main
            .run(move || {
                let host = PluginHost::load(&plugins, settings);
                host.set_server(game.clone() as Arc<dyn ServerHost>);
                let bridge = Arc::new_cyclic(|this| Self {
                    this: this.clone(),
                    main: runner,
                    host,
                    game,
                    registered: events::Registered::default(),
                    context,
                });
                bridge.host.enable_all(&mut AllWorlds(&bridge.game));
                bridge
            })
            .await
            .ok_or("the layer crashed while it started")?;
        bridge.check_layer()?;
        commands::register(&bridge);
        events::register(&bridge);
        packets::register(&bridge);
        events::listen::<PlayerPermissionCheckEvent>(&bridge);
        bridge
            .context
            .register_event_blocking::<ServerTickStartEvent, _>(
                bridge.clone(),
                EventPriority::Highest,
            );
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        bridge
            .game
            .server
            .runtime
            .spawn(trim_startup_memory(bridge.game.server.clone()));
        Ok(bridge)
    }

    /// The layer is the only plugin of its own; the Bukkit plugins are in a group it reports.
    fn check_layer(&self) -> Result<(), String> {
        match self.host.list().into_iter().find(|p| p.group.is_none()) {
            Some(layer) if layer.enabled => Ok(()),
            Some(layer) => Err(format!(
                "the Open Bukkit Layer did not start: {}",
                layer.reason
            )),
            None => Err("the Open Bukkit Layer was not found".into()),
        }
    }

    /// Reports the plugin the layer could not enable.
    pub fn check(&self, plugin: &str) -> Result<(), String> {
        match self.host.list().into_iter().find(|p| p.name == plugin) {
            Some(entry) if !entry.enabled => Err(if entry.reason.is_empty() {
                "the plugin did not enable".into()
            } else {
                entry.reason
            }),
            _ => Ok(()),
        }
    }

    /// Runs `job` on the plugin thread.
    pub async fn with<R: Send + 'static>(
        &self,
        job: impl FnOnce(&Arc<Self>) -> R + Send + 'static,
    ) -> Option<R> {
        let bridge = self.this.upgrade()?;
        self.main.run(move || job(&bridge)).await
    }

    /// Like [`Self::with`], for callers that can't await.
    pub fn with_blocking<R: Send + 'static>(
        &self,
        job: impl FnOnce(&Arc<Self>) -> R + Send + 'static,
    ) -> Option<R> {
        if main_thread::is_current() {
            return self.this.upgrade().map(|bridge| job(&bridge));
        }
        tokio::task::block_in_place(|| self.game.server.runtime.block_on(self.with(job)))
    }

    /// Runs the plugins' tasks of one tick.
    pub fn tick(self: &Arc<Self>) {
        let tick = self.game.next_tick();
        let mut worlds = AllWorlds(&self.game);
        self.host.finish_switches(&mut worlds);
        self.host.run_global_tasks(tick, &mut worlds);
        for mut world in self.game.views() {
            self.host.run_world_tasks(&mut world, tick);
        }
        for (world, task) in self.game.take_world_tasks() {
            if let Some(mut world) = self.game.view(world) {
                task(&mut world);
            }
        }
        self.host.expire_permissions(tick);
        if self.game.recipes_changed.swap(false, Ordering::Relaxed) {
            self.game.server.send_recipes();
        }
        // Taking the late commands clears their mark. `register` finds them in the full list.
        let late = self.host.late_command_trees().is_some();
        if self.host.take_commands_rebuild() || late {
            commands::register(self);
        }
        events::register(self);
        packets::register(self);
    }

    pub fn this(&self) -> Option<Arc<Self>> {
        self.this.upgrade()
    }

    pub const fn context(&self) -> &Arc<Context> {
        &self.context
    }

    pub async fn stop(self: Arc<Self>) {
        let bridge = self.clone();
        self.main
            .run(move || bridge.host.disable_all(&mut AllWorlds(&bridge.game)))
            .await;
    }
}
