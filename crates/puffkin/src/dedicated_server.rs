use std::{
    process::exit,
    sync::{Arc, atomic::Ordering},
    time::Instant,
};

use puffkin::DedicatedServerOptions;
use puffkin_bukkit::BukkitPluginLoader;
use puffkin_config::{LoadConfiguration, PuffkinConfig};
use puffkin_core::{
    PuffkinServer, SERVER_EXIT_CODE, data::VanillaData, plugin::loader::PluginLoader,
};
use puffkin_util::text::{TextComponent, color::NamedColor};
use puffkin_wasm_host::{LinkFn, WasmPluginLoader};
use tracing::{info, warn};

const WASM_LINKS: &[LinkFn] = &[
    puffkin_wasm_link_events::link,
    puffkin_wasm_link_player::link,
    puffkin_wasm_link_world::link,
];

#[allow(clippy::too_many_lines)]
pub async fn run(options: DedicatedServerOptions) {
    let time = Instant::now();

    let exec_dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));

    crate::former_names::rename_settings(&exec_dir);
    let had_settings = exec_dir.join(PuffkinConfig::get_path()).exists();
    let mut config = PuffkinConfig::load(&exec_dir);
    config.advanced.world.redstone.hide_tick_rate = options.hide_redstone_tick_rate;
    crate::error_reporting::enable(&config.advanced.sentry);

    if options.init_settings {
        exit(0);
    }

    let vanilla_data = VanillaData::load();

    puffkin_core::init_logger(&config.advanced);

    // `--init-settings` can write the settings before the first start.
    if !had_settings || !exec_dir.join(config.basic.get_world_path()).exists() {
        crate::error_reporting::announce();
    }

    crate::former_names::update(exec_dir.clone(), &config).await;

    if let Some(target_arg) = options.convert_world {
        let anvil_default = match &config.advanced.world.chunk {
            puffkin_config::chunk::ChunkConfig::Anvil(cfg) => cfg.clone(),
            _ => puffkin_config::chunk::AnvilChunkConfig::default(),
        };
        let Some(target_config) =
            puffkin_world::chunk::io::converter::parse_chunk_config(&target_arg, anvil_default)
        else {
            tracing::error!(
                "Unknown chunk format '{target_arg}'. Expected 'pump', 'anvil', or 'linear'."
            );
            exit(1);
        };
        let target_format =
            puffkin_world::chunk::io::converter::RegionFormat::from_config(&target_config);
        let world_dir = exec_dir.join(config.basic.get_world_path());
        info!(
            "Converting world at {} to {} format...",
            world_dir.display(),
            target_format.name()
        );
        match puffkin_world::chunk::io::converter::convert_world(&world_dir, &target_config, true) {
            Ok(stats) => {
                info!(
                    "Converted {} region(s) ({} chunk(s)) to {} format in {}ms",
                    stats.regions_converted,
                    stats.chunks_converted,
                    target_format.name(),
                    time.elapsed().as_millis()
                );
                exit(0);
            }
            Err(err) => {
                tracing::error!("World conversion failed: {err}");
                exit(1);
            }
        }
    }

    crate::banner::log(config.advanced.logging.color);
    if cfg!(debug_assertions) {
        warn!(
            "Puffkin is running an unoptimized debug build. Do not use this build for performance testing; run `cargo run --release` or use a release binary."
        );
    }
    warn!("Puffkin is experimental. Back up your worlds before use.");

    let world_dir = exec_dir.join(config.basic.get_world_path());
    if options.force_upgrade {
        let anvil_cfg = match &config.advanced.world.chunk {
            puffkin_config::chunk::ChunkConfig::Anvil(cfg) => cfg.clone(),
            _ => puffkin_config::chunk::AnvilChunkConfig::default(),
        };
        let upgrade_dir = world_dir.clone();
        info!("Forcing world upgrade for {}...", upgrade_dir.display());
        let upgrade_started = Instant::now();
        match tokio::task::spawn_blocking(move || {
            puffkin_world::chunk::io::converter::force_upgrade_world(&upgrade_dir, &anvil_cfg)
        })
        .await
        {
            Ok(Ok(stats)) => {
                info!(
                    "Force-upgraded {} chunk(s) across {} region(s) in {}ms",
                    stats.chunks_converted,
                    stats.regions_converted,
                    upgrade_started.elapsed().as_millis()
                );
            }
            Ok(Err(err)) => {
                tracing::error!("World force-upgrade failed: {err}");
                exit(1);
            }
            Err(err) => {
                tracing::error!("World force-upgrade task panicked: {err}");
                exit(1);
            }
        }
    } else {
        match tokio::task::spawn_blocking(move || {
            puffkin_world::chunk::io::converter::upgrade_pump_world(&world_dir)
        })
        .await
        {
            Ok(Ok(stats)) if stats.chunks_converted > 0 => {
                info!(
                    "Upgraded {} legacy .pump chunk(s) across {} region(s) to PUMP 1.1",
                    stats.chunks_converted, stats.regions_converted
                );
            }
            Ok(Ok(_)) => {}
            Ok(Err(err)) => {
                tracing::error!("Failed to upgrade legacy .pump chunks: {err}");
                exit(1);
            }
            Err(err) => {
                tracing::error!("Legacy .pump upgrade task panicked: {err}");
                exit(1);
            }
        }
    }

    let mut wasm_loader = WasmPluginLoader::new(WASM_LINKS);
    if let Some(folder) = options.shared_plugin_cache {
        wasm_loader = wasm_loader.with_shared_cache(folder);
    }
    let wasm_loader = Arc::new(wasm_loader);
    let native_wit_loader = Arc::new(wasm_loader.native_wit_loader());
    let bukkit_loader = Arc::new(BukkitPluginLoader::new(
        config.advanced.plugins.bukkit.clone(),
        Arc::clone(&wasm_loader),
    ));
    let plugin_loaders: Vec<Arc<dyn PluginLoader>> =
        vec![wasm_loader.clone(), native_wit_loader, bukkit_loader];

    let puffkin_server = PuffkinServer::new(
        config.basic,
        config.advanced,
        vanilla_data,
        plugin_loaders,
        puffkin_content::CONTENT,
        true,
    )
    .await
    .unwrap_or_else(|error| {
        tracing::error!("{error}");
        exit(1);
    });
    crate::error_reporting::watch(&puffkin_server.server);
    crate::watchdog::start(&puffkin_server.server);
    if puffkin_server.server.advanced_config.axiom.enabled {
        puffkin_axiom::register(&puffkin_server.server);
    }
    puffkin_schematics::register(&puffkin_server.server);
    #[cfg(target_os = "linux")]
    puffkin_updates::register(&puffkin_server.server);
    let bedrock_config = &puffkin_server.server.advanced_config.networking.bedrock;
    if bedrock_config.enabled && bedrock_config.skins.enabled {
        puffkin_bedrock_skins::register(&puffkin_server.server);
    }
    let plugin_wait_time = puffkin_server.init_plugins().await;
    drop(tokio::task::spawn_blocking(move || {
        wasm_loader.remove_unused_compiled();
    }));

    let time_elapsed = time.elapsed().saturating_sub(plugin_wait_time);

    info!(
        "Started server; took {}",
        TextComponent::text(format!("{}ms", time_elapsed.as_millis()))
            .color_named(NamedColor::Gold)
            .to_pretty_console()
    );
    let advanced_config = &puffkin_server.server.advanced_config;
    info!(
        "Server is now running. Connect using port: {}{}{}",
        if advanced_config.networking.java.enabled {
            format!(
                "{} {}",
                TextComponent::text("Java Edition:")
                    .color_named(NamedColor::Yellow)
                    .to_pretty_console(),
                TextComponent::text(format!("{}", advanced_config.networking.java.address))
                    .color_named(NamedColor::DarkBlue)
                    .to_pretty_console()
            )
        } else {
            TextComponent::text(String::new()).to_pretty_console()
        },
        if advanced_config.networking.java.enabled && advanced_config.networking.bedrock.enabled {
            " | " // Separator if both are enabled
        } else {
            ""
        },
        if advanced_config.networking.bedrock.enabled {
            format!(
                "{} {}",
                TextComponent::text("Bedrock Edition:")
                    .color_named(NamedColor::Gold)
                    .to_pretty_console(),
                TextComponent::text(format!(
                    "{}",
                    advanced_config.networking.bedrock.nethernet.address
                ))
                .color_named(NamedColor::DarkBlue)
                .to_pretty_console()
            )
        } else {
            TextComponent::text(String::new()).to_pretty_console()
        }
    );

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    tokio::select! {
        () = puffkin_server.start() => {}
        never = crate::idle_trim::run(&puffkin_server) => never,
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    puffkin_server.start().await;

    info!(
        "{}",
        TextComponent::text("The server has stopped.")
            .color_named(NamedColor::Red)
            .to_pretty_console()
    );

    crate::error_reporting::flush();
    exit(SERVER_EXIT_CODE.load(Ordering::Acquire));
}

#[cfg(test)]
mod tests {
    use super::WASM_LINKS;
    use wasmtime::{
        Config, Engine,
        component::{Component, Linker},
    };
    use wit_component::{ComponentEncoder, IndexType, StringEncoding, embed_component_metadata};
    use wit_parser::{LiftLowerAbi, ManglingAndAbi, Resolve};

    #[test]
    fn links_every_function_of_the_plugin_wit() {
        let mut resolve = Resolve::default();
        let (package, _) = resolve
            .push_dir(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../puffkin-plugin-wit/v0.2"
            ))
            .expect("plugin WIT");
        let world = resolve
            .select_world(&[package], Some("plugin"))
            .expect("plugin world");
        let mut module = wit_component::dummy_module(
            &resolve,
            world,
            ManglingAndAbi::Legacy(LiftLowerAbi::Sync),
            IndexType::I32,
        );
        embed_component_metadata(&mut module, &resolve, world, StringEncoding::UTF8, false)
            .expect("metadata");
        let component = ComponentEncoder::default()
            .module(&module)
            .and_then(ComponentEncoder::encode)
            .expect("component that imports everything");

        let mut config = Config::new();
        config.wasm_component_model_async(true);
        let engine = Engine::new(&config).expect("engine");
        let component = Component::new(&engine, component).expect("valid component");
        let mut linker = Linker::new(&engine);
        puffkin_wasm_host::link(&mut linker).expect("host links");
        for link in WASM_LINKS {
            link(&mut linker).expect("no function is linked twice");
        }
        linker
            .instantiate_pre(&component)
            .expect("every function is linked");
    }
}
