//! A plugin that causes events it listens to, for the tests of the host

// The component exports only link on wasm, so on native targets this example is empty
#![cfg(target_family = "wasm")]

use std::sync::{Mutex, OnceLock};

use puffkin_plugin_api::{
    Context, CustomStatistic, EntityType, IpcMessage, Plugin, PluginId, PluginMetadata, Result,
    Server,
    block_entity::BlockEntityType,
    common::BlockPos,
    events::{
        BlockPhysicsEvent, EntityKnockbackEvent, EntityPoseChangeEvent, EntityPotionEffectEvent,
        PlayerLinksSendEvent, PlayerOpenSignEvent, PlayerStatisticIncrementEvent,
        PlayerVelocityEvent,
    },
    register_plugin,
    wit::puffkin::plugin::status_effect::{StatusEffectInstance, StatusEffectType},
};

const POS: BlockPos = BlockPos { x: 0, y: 64, z: 0 };
const EFFECT: StatusEffectInstance = StatusEffectInstance {
    effect_type: StatusEffectType::Speed,
    duration: 800,
    amplifier: 0,
    ambient: true,
    show_particles: false,
    show_icon: false,
};

static SERVER: OnceLock<Server> = OnceLock::new();
static EVENTS: Mutex<Vec<&str>> = Mutex::new(Vec::new());

fn remember(event: &'static str) {
    if let Ok(mut events) = EVENTS.lock() {
        events.push(event);
    }
}

struct Fixture;

impl Plugin for Fixture {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "Fixture".into(),
            version: "0.0.0".into(),
            authors: Vec::new(),
            description: "Causes events for tests".into(),
            dependencies: Vec::new(),
            permissions: Vec::new(),
        }
    }

    async fn on_load(&self, context: Context) -> Result<()> {
        SERVER.get_or_init(|| context.get_server());
        context.listen::<EntityPotionEffectEvent>(async |_, _| remember("effect"));
        context.listen_mut::<PlayerVelocityEvent>(async |_, event| {
            remember("velocity");
            event.velocity.1 *= 2.0;
        });
        context.listen::<EntityKnockbackEvent>(async |_, _| remember("knockback"));
        context.listen::<PlayerOpenSignEvent>(async |_, _| remember("sign"));
        context.listen::<PlayerLinksSendEvent>(async |_, _| remember("links"));
        context.listen::<PlayerStatisticIncrementEvent>(async |_, _| remember("statistic"));
        context.listen::<EntityPoseChangeEvent>(async |_, _| remember("pose"));
        context.listen::<BlockPhysicsEvent>(async |_, _| remember("physics"));
        Ok(())
    }

    /// Takes an action, and answers with the events since the last one
    async fn handle_ipc_message(&self, _from: PluginId, action: IpcMessage) -> Result<IpcMessage> {
        let server = SERVER.get().ok_or("on_load did not run")?;
        let alex = server.get_player_by_name("Alex").ok_or("Alex is gone")?;
        let world = alex.get_world();
        match action.as_slice() {
            b"player" => {
                alex.add_effect(EFFECT).await;
                let living = alex.as_entity().as_living().ok_or("not alive")?;
                living.clear_effects().await;
                living.add_effect(EFFECT).await;
            }
            b"stand" => {
                let pos = alex.as_entity().get_position();
                let stand = world.spawn_entity(EntityType::ArmorStand, pos).await;
                let stand = stand.as_living().ok_or("not alive")?;
                stand.add_effect(EFFECT).await;
            }
            b"velocity" => alex.set_velocity((0.0, 1.0, 0.0)),
            b"plain" => {
                alex.apply_knockback(1.0, 1.0, 0.0);
                alex.open_sign_editor(POS, true);
                alex.set_server_links(Vec::new());
                alex.increment_custom_statistic(CustomStatistic::Jump, 1);
                alex.sleep(POS);
            }
            b"furnace" => match world.get_block_entity(POS) {
                Some(BlockEntityType::FurnaceBlockEntity(furnace)) => {
                    furnace.set_lit_time_remaining(300);
                }
                _ => return Err("there is no furnace".into()),
            },
            _ => {}
        }
        let mut events = EVENTS.lock().map_err(|error| error.to_string())?;
        Ok(std::mem::take(&mut *events).join(", ").into())
    }
}

register_plugin!(Fixture);
