//! Looks for new releases of Puffkin on GitHub and installs them, for `/update` or by itself.
//! `ci/release.py` publishes them.
#![cfg(target_os = "linux")]
#![deny(clippy::unwrap_used)]
#![cfg_attr(test, allow(clippy::unwrap_used))]

mod release;
#[cfg(test)]
mod tests;

use std::{sync::Arc, time::Duration};

use puffkin_core::{
    build_info::{is_release, version},
    command::{
        argument_builder::{ArgumentBuilder, command},
        context::command_context::CommandContext,
        node::{CommandExecutor, CommandExecutorResult},
    },
    hot_restart,
    server::Server,
};
use puffkin_util::{
    PermissionLvl,
    permission::{Permission, PermissionDefault},
    text::TextComponent,
};
use tokio::{sync::Mutex, time::sleep};
use tracing::{debug, info, warn};

use release::{Error, Source};

const DESCRIPTION: &str = "Installs the newest release of Puffkin and restarts the server.";
const PERMISSION: &str = "puffkin:command.update";

/// Many servers only run for a short time, and none has to wait for this.
const FIRST_CHECK: Duration = Duration::from_mins(1);
const CHECK_INTERVAL: Duration = Duration::from_hours(24);
const EMPTY_INTERVAL: Duration = Duration::from_mins(1);

static UPDATING: Mutex<()> = Mutex::const_new(());

/// Adds the command and starts looking for releases.
pub fn register(server: &Arc<Server>) {
    if !server.advanced_config.updates.enabled {
        return;
    }
    let permission = Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Four),
    );
    if let Err(error) = server.permission_manager.register_permission(permission) {
        warn!("Failed to register the permission for updates: {error}");
    }
    server.command_dispatcher.rcu(|dispatcher| {
        let mut dispatcher = (**dispatcher).clone();
        dispatcher.register(
            command("update", DESCRIPTION)
                .requires(PERMISSION)
                .executes(UpdateExecutor),
        );
        Arc::new(dispatcher)
    });

    if is_release() {
        let server = server.clone();
        tokio::spawn(async move {
            let stop = server.stop_token.clone();
            tokio::select! {
                () = watch(&server) => {}
                () = stop.cancelled() => {}
            }
        });
    }
}

struct UpdateExecutor;

impl CommandExecutor for UpdateExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let server = context.server().clone();
        let source = context.source.clone();
        context.server().spawn_task(async move {
            let say = |message| source.send_feedback(TextComponent::text(message), true);
            if let Err(error) = update(&server, say).await {
                source.send_error(TextComponent::text(format!("Cannot update: {error}")));
            }
        });
        Ok(1)
    }
}

async fn watch(server: &Arc<Server>) {
    let automatic = server.advanced_config.updates.automatic;
    let mut announced = None;
    sleep(FIRST_CHECK).await;
    loop {
        match Source::default().newer_than(version()).await {
            Ok(Some(release)) => {
                if announced.as_ref() != Some(&release.version) {
                    info!(
                        "Puffkin {} is out, and this is {}. {}",
                        release.version,
                        version(),
                        if automatic {
                            "It gets installed when nobody is online"
                        } else {
                            "/update installs it"
                        }
                    );
                    announced = Some(release.version);
                }
                if automatic {
                    while server.get_player_count() > 0 {
                        sleep(EMPTY_INTERVAL).await;
                    }
                    let updated = server.clone();
                    let update =
                        async move { update(&updated, |message| info!("{message}")).await };
                    match server.spawn_task(update).await {
                        // The next program looks for the next release.
                        Ok(Ok(())) => return,
                        Ok(Err(error)) => warn!("Failed to update: {error}"),
                        Err(error) => warn!("Failed to update: {error}"),
                    }
                }
            }
            Ok(None) => {}
            Err(error) if automatic => warn!("Failed to look for a new release: {error}"),
            Err(error) => debug!("Failed to look for a new release: {error}"),
        }
        sleep(CHECK_INTERVAL).await;
    }
}

/// Installs the newest release and restarts the server with it.
async fn update(server: &Arc<Server>, say: impl Fn(String)) -> Result<(), Error> {
    if !is_release() {
        return Err(Error::OwnBuild);
    }
    let program = hot_restart::executable().ok_or(Error::Embedded)?;
    let _guard = UPDATING.try_lock().map_err(|_| Error::Busy)?;
    let source = Source::default();
    let Some(release) = source.newer_than(version()).await? else {
        say(format!("Puffkin {} is the newest release", version()));
        return Ok(());
    };
    let new = release.version.clone();
    say(format!("Downloading Puffkin {new}"));
    release::install(source, release, program, server.stop_token.clone()).await?;
    say(format!("Restarting the server with Puffkin {new}"));
    if let Err(error) = hot_restart::request(server).await {
        say(format!(
            "Puffkin {new} is installed and starts with the next restart: {error}"
        ));
    }
    Ok(())
}
