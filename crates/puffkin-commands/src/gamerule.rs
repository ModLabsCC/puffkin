use std::sync::Arc;

use puffkin_data::dimension::Dimension;
use puffkin_data::game_rules::{GameRule, GameRuleRegistry, GameRuleValue};
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;

use puffkin_core::command::CommandSource;
use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::core::bool::BoolArgumentType;
use puffkin_core::command::argument_types::core::integer::IntegerArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};

const DESCRIPTION: &str = "Sets or queries a game rule value.";
const PERMISSION: &str = "minecraft:command.gamerule";

struct QueryExecutor(GameRule);

impl CommandExecutor for QueryExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let key = TextComponent::text(self.0.to_string());
        let level_info = context.server().level_info.load();
        let game_rule = level_info.game_rules.get(&self.0);
        let game_rule_i32_value = match game_rule {
            GameRuleValue::Int(value) => (*value).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            GameRuleValue::Bool(value) => *value as i32,
        };
        let value = TextComponent::text(game_rule.to_string());
        drop(level_info);

        context.source.send_feedback(
            TextComponent::translate_cross(
                "commands.gamerule.query",
                "commands.gamerule.query",
                [key, value],
            ),
            false,
        );

        Ok(game_rule_i32_value)
    }
}

struct SetIntExecutor(GameRule);

impl CommandExecutor for SetIntExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let key = TextComponent::text(self.0.to_string());
        let arg_value = IntegerArgumentType::get(context, "value")? as i64;

        context
            .server()
            .get_world_from_dimension(&Dimension::OVERWORLD)
            .set_game_rule(&self.0, GameRuleValue::Int(arg_value));

        let value_component = TextComponent::text(arg_value.to_string());
        context.source.send_feedback(
            TextComponent::translate_cross(
                "commands.gamerule.set",
                "commands.gamerule.set",
                [key, value_component],
            ),
            true,
        );

        Ok(arg_value.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
    }
}

struct SetBoolExecutor(GameRule);

impl CommandExecutor for SetBoolExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let key = TextComponent::text(self.0.to_string());
        let arg_value = BoolArgumentType::get(context, "value")?;

        let overworld = context
            .server()
            .get_world_from_dimension(&Dimension::OVERWORLD);
        overworld.set_game_rule(&self.0, GameRuleValue::Bool(arg_value));

        if self.0 == GameRule::AdvanceTime {
            // Setting the rule already sent the overworld its time.
            for world in context
                .server()
                .worlds
                .load()
                .iter()
                .filter(|world| !Arc::ptr_eq(world, &overworld))
            {
                // Cloned, because sending can run plugin code that reads the time.
                let level_time = world
                    .level_time
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                level_time.send_time(world);
            }
        }

        if self.0 == GameRule::SpectatorsGenerateChunks {
            let server = context.server();
            for world in server.worlds.load().iter() {
                for player in world.players.load().iter() {
                    if player.is_spectator() {
                        player.update_chunk_tickets_for_gamemode();
                    }
                }
            }
        }

        let value_component = TextComponent::text(arg_value.to_string());
        context.source.send_feedback(
            TextComponent::translate_cross(
                "commands.gamerule.set",
                "commands.gamerule.set",
                [key, value_component],
            ),
            true,
        );

        Ok(arg_value as i32)
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    let mut cmd = command("gamerule", DESCRIPTION).requires(PERMISSION);
    let rule_registry = GameRuleRegistry::default();

    // Vanilla takes each rule by its name and by its namespaced id. The name of an own rule
    // already is the id.
    let vanilla_rules = GameRule::all()
        .iter()
        .map(|rule| (rule, vec![rule.to_string(), format!("minecraft:{rule}")]));
    let own_rules = GameRule::own()
        .iter()
        .map(|rule| (rule, vec![rule.to_string()]));
    for (rule, names) in vanilla_rules.chain(own_rules) {
        for name in names {
            let enabled_rule = rule.clone();
            // Vanilla only registers the rules this world's features enable.
            let rule_literal = literal(name)
                .requires(move |source: &CommandSource| {
                    source.server.as_ref().is_none_or(|server| {
                        server.level_info.load().is_game_rule_enabled(&enabled_rule)
                    })
                })
                .executes(QueryExecutor(rule.clone()));
            let branch = match rule_registry.get(rule) {
                GameRuleValue::Int(_) => {
                    let arg = rule
                        .int_bounds()
                        .map_or_else(IntegerArgumentType::any, |(min, max)| {
                            IntegerArgumentType::new(min, max)
                        });
                    rule_literal.then(argument("value", arg).executes(SetIntExecutor(rule.clone())))
                }
                GameRuleValue::Bool(_) => rule_literal.then(
                    argument("value", BoolArgumentType).executes(SetBoolExecutor(rule.clone())),
                ),
            };
            cmd = cmd.then(branch);
        }
    }

    dispatcher.register(cmd);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use puffkin_core::command::CommandSender;
    use puffkin_data::dimension::Dimension;
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_protocol::MultiVersionJavaPacket;
    use puffkin_protocol::java::client::play::{CKeepAlive, CUpdateTime};
    use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
    use puffkin_protocol::ser::NetworkReadExt;
    use puffkin_util::math::vector2::Vector2;
    use puffkin_util::math::vector3::Vector3;
    use tokio::io::BufReader;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn setting_advance_time_syncs_clock_rate_to_players() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, peer) = test_support::java_sound_recipient(&server, &world, "ClockViewer")?;
        let client = player.client.java().ok_or("Missing Java client")?;
        let mut decoder = TCPNetworkDecoder::new(BufReader::new(peer));
        let source = CommandSource::new(
            CommandSender::Dummy,
            world.clone(),
            None,
            Vector3::default(),
            Vector2::default(),
            "test".to_string(),
            TextComponent::empty(),
            server.clone(),
        );
        let dispatcher = server.command_dispatcher.load();

        for (marker, value, expected_rate) in [(1, false, 0.0f32), (2, true, 1.0f32)] {
            let input = format!("gamerule advance_time {value}");
            assert_eq!(
                dispatcher.execute_input(&input, &source).ok(),
                Some(i32::from(value))
            );
            assert_eq!(server.level_info.load().game_rules.advance_time, value);

            assert!(client.try_send_packet(&CKeepAlive::new(marker)));
            let packets = test_support::read_java_packets_through_marker(
                &mut decoder,
                CURRENT_MC_VERSION,
                marker,
            )
            .await?;
            let updates: Vec<_> = packets
                .iter()
                .filter(|packet| packet.id == CUpdateTime::to_id(CURRENT_MC_VERSION))
                .collect();
            assert_eq!(updates.len(), 1);

            let mut payload: &[u8] = updates[0].payload.as_ref();
            payload.get_i64_be()?;
            assert_eq!(payload.get_var_int()?.0, 1);
            assert_eq!(payload.get_var_int()?.0, 0);
            payload.get_var_long()?;
            payload.get_f32_be()?;
            assert_eq!(payload.get_f32_be()?, expected_rate);
        }

        drop(dispatcher);
        server.shutdown().await;
        Ok(())
    }
}
