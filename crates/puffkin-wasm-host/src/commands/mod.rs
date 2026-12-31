use wasmtime::component::{Accessor, HasSelf, Resource};

use super::{AccessorExt, run_blocking};
use crate::state::{PluginHostState, WasmCommand, WasmCommandNode};
use crate::{
    commands::executor::{WasmCommandExecutor, WasmCommandSuggestionProvider},
    puffkin::{
        self,
        plugin::{
            command::{
                Arg, ArgumentType, ClientSuggestions as WitClientSuggestions, Command, CommandNode,
                CommandSender, CommandSenderType, ConsumedArgs, PermissionLevel, StringType,
            },
            common::{BlockPos as WitBlockPos, Locale, Position},
            player::Player,
            text::TextComponent,
            world::{Entity, World},
        },
    },
};
use puffkin_core::command::{
    argument_builder::{argument, literal},
    argument_types::{
        block::BlockArgumentType,
        block_predicate::BlockPredicateArgumentType,
        component::ComponentArgumentType,
        coordinates::{
            block_pos::BlockPosArgumentType, rotation::RotationArgumentType,
            vec2::Vec2ArgumentType, vec3::Vec3ArgumentType,
        },
        core::{
            bool::BoolArgumentType, double::DoubleArgumentType, float::FloatArgumentType,
            integer::IntegerArgumentType, long::LongArgumentType, string::StringArgumentType,
        },
        entity::EntityArgumentType,
        entity_anchor::EntityAnchorArgumentType,
        game_profile::GameProfileArgumentType,
        gamemode::GameModeArgumentType,
        identifier::IdentifierArgumentType,
        item::ItemStackArgumentType,
        item_predicate::ItemPredicateArgumentType,
        time::TimeArgumentType,
    },
    suggestion::provider::ClientSuggestions,
};

pub mod executor;

impl puffkin::plugin::command::Host for PluginHostState {}

impl puffkin::plugin::command::HostConsumedArgs for PluginHostState {
    #[expect(clippy::too_many_lines)]
    fn get_value(
        &mut self,
        consumed_args: Resource<ConsumedArgs>,
        key: String,
    ) -> wasmtime::Result<Arg> {
        use crate::args::OwnedArg;

        let resource = self.get(&consumed_args)?;

        let Some(owned_arg) = resource.values.get(&key).cloned() else {
            return Ok(Arg::Simple(String::new()));
        };

        Ok(match owned_arg {
            OwnedArg::Simple(s) => Arg::Simple(s),
            OwnedArg::Msg(s) => Arg::Msg(s),
            OwnedArg::Bool(b) => Arg::Bool(b),
            OwnedArg::Item(s) => Arg::Item(s),
            OwnedArg::ItemPredicate(s) => Arg::ItemPredicate(s),
            OwnedArg::ResourceLocation(s) => Arg::ResourceLocation(s),
            OwnedArg::Block(s) => Arg::Block(s),
            OwnedArg::BlockPredicate(s) => Arg::BlockPredicate(s),
            OwnedArg::Time(t) => Arg::Time(t),
            OwnedArg::Num(n) => {
                use crate::args::{NotInBounds, Number};
                let convert_num = |n: Number| match n {
                    Number::F64(v) => puffkin::plugin::command::Number::Float64(v),
                    Number::F32(v) => puffkin::plugin::command::Number::Float32(v),
                    Number::I32(v) => puffkin::plugin::command::Number::Int32(v),
                    Number::I64(v) => puffkin::plugin::command::Number::Int64(v),
                };
                Arg::Num(n.map(convert_num).map_err(|e| match e {
                    NotInBounds::LowerBound(a, b) => {
                        puffkin::plugin::command::NotInBounds::LowerBound((
                            convert_num(a),
                            convert_num(b),
                        ))
                    }
                    NotInBounds::UpperBound(a, b) => {
                        puffkin::plugin::command::NotInBounds::UpperBound((
                            convert_num(a),
                            convert_num(b),
                        ))
                    }
                }))
            }
            OwnedArg::BlockPos(p) => Arg::BlockPos(WitBlockPos {
                x: p.0.x,
                y: p.0.y,
                z: p.0.z,
            }),
            OwnedArg::Pos3D(v) => Arg::Pos3d((v.x, v.y, v.z)),
            OwnedArg::Pos2D(v) => Arg::Pos2d((v.x, v.y)),
            OwnedArg::Rotation(a, b, c, d) => Arg::Rotation((a, b, c, d)),
            OwnedArg::GameMode(g) => Arg::Gamemode(match g {
                puffkin_util::GameMode::Survival => puffkin::plugin::common::GameMode::Survival,
                puffkin_util::GameMode::Creative => puffkin::plugin::common::GameMode::Creative,
                puffkin_util::GameMode::Adventure => puffkin::plugin::common::GameMode::Adventure,
                puffkin_util::GameMode::Spectator => puffkin::plugin::common::GameMode::Spectator,
            }),
            OwnedArg::Difficulty(d) => Arg::Difficulty(match d {
                puffkin_util::Difficulty::Peaceful => puffkin::plugin::server::Difficulty::Peaceful,
                puffkin_util::Difficulty::Easy => puffkin::plugin::server::Difficulty::Easy,
                puffkin_util::Difficulty::Normal => puffkin::plugin::server::Difficulty::Normal,
                puffkin_util::Difficulty::Hard => puffkin::plugin::server::Difficulty::Hard,
            }),
            OwnedArg::Players(players) => {
                let mut resources = Vec::new();
                for p in players {
                    if let Ok(r) = self.add(p) {
                        resources.push(r);
                    }
                }
                Arg::Players(resources)
            }
            OwnedArg::Particle(p) => Arg::Particle(format!("{p:?}")),
            OwnedArg::TextComponent(t) => Arg::TextComponent(self.add(t)?),
            OwnedArg::BossbarColor(c) => Arg::BossbarColor(match c {
                puffkin_core::world::bossbar::BossbarColor::Pink => {
                    puffkin::plugin::command::BossbarColor::Pink
                }
                puffkin_core::world::bossbar::BossbarColor::Blue => {
                    puffkin::plugin::command::BossbarColor::Blue
                }
                puffkin_core::world::bossbar::BossbarColor::Red => {
                    puffkin::plugin::command::BossbarColor::Red
                }
                puffkin_core::world::bossbar::BossbarColor::Green => {
                    puffkin::plugin::command::BossbarColor::Green
                }
                puffkin_core::world::bossbar::BossbarColor::Yellow => {
                    puffkin::plugin::command::BossbarColor::Yellow
                }
                puffkin_core::world::bossbar::BossbarColor::Purple => {
                    puffkin::plugin::command::BossbarColor::Purple
                }
                puffkin_core::world::bossbar::BossbarColor::White => {
                    puffkin::plugin::command::BossbarColor::White
                }
            }),
            OwnedArg::BossbarStyle(s) => Arg::BossbarStyle(match s {
                puffkin_core::world::bossbar::BossbarDivisions::NoDivision => {
                    puffkin::plugin::command::BossbarStyle::NoDivision
                }
                puffkin_core::world::bossbar::BossbarDivisions::Notches6 => {
                    puffkin::plugin::command::BossbarStyle::Notches6
                }
                puffkin_core::world::bossbar::BossbarDivisions::Notches10 => {
                    puffkin::plugin::command::BossbarStyle::Notches10
                }
                puffkin_core::world::bossbar::BossbarDivisions::Notches12 => {
                    puffkin::plugin::command::BossbarStyle::Notches12
                }
                puffkin_core::world::bossbar::BossbarDivisions::Notches20 => {
                    puffkin::plugin::command::BossbarStyle::Notches20
                }
            }),
            OwnedArg::SoundCategory(s) => Arg::SoundCategory(match s {
                puffkin_data::sound::SoundCategory::Master
                | puffkin_data::sound::SoundCategory::Ui => {
                    puffkin::plugin::command::SoundCategory::Master
                }
                puffkin_data::sound::SoundCategory::Music => {
                    puffkin::plugin::command::SoundCategory::Music
                }
                puffkin_data::sound::SoundCategory::Records => {
                    puffkin::plugin::command::SoundCategory::Records
                }
                puffkin_data::sound::SoundCategory::Weather => {
                    puffkin::plugin::command::SoundCategory::Weather
                }
                puffkin_data::sound::SoundCategory::Blocks => {
                    puffkin::plugin::command::SoundCategory::Blocks
                }
                puffkin_data::sound::SoundCategory::Hostile => {
                    puffkin::plugin::command::SoundCategory::Hostile
                }
                puffkin_data::sound::SoundCategory::Neutral => {
                    puffkin::plugin::command::SoundCategory::Neutral
                }
                puffkin_data::sound::SoundCategory::Players => {
                    puffkin::plugin::command::SoundCategory::Players
                }
                puffkin_data::sound::SoundCategory::Ambient => {
                    puffkin::plugin::command::SoundCategory::Ambient
                }
                puffkin_data::sound::SoundCategory::Voice => {
                    puffkin::plugin::command::SoundCategory::Voice
                }
            }),
            OwnedArg::DamageType(d) => Arg::DamageType(d.message_id.to_string()),
            OwnedArg::Effect(e) => Arg::Effect(e.minecraft_name.to_string()),
            OwnedArg::Enchantment(e) => Arg::Enchantment(e.name.to_string()),
            OwnedArg::Advancement(a) => Arg::Advancement(a.to_string()),
            OwnedArg::EntityAnchor(a) => Arg::EntityAnchor(match a {
                puffkin_core::command::argument_types::entity_anchor::EntityAnchor::Eyes => {
                    puffkin::plugin::command::EntityAnchor::Eyes
                }
                puffkin_core::command::argument_types::entity_anchor::EntityAnchor::Feet => {
                    puffkin::plugin::command::EntityAnchor::Feet
                }
            }),
            // These types don't have direct WIT resource mappings yet
            OwnedArg::Entity(_) | OwnedArg::GameProfiles(_) => Arg::Simple(String::new()),
        })
    }

    fn get_entities(
        &mut self,
        consumed_args: Resource<ConsumedArgs>,
        key: String,
    ) -> wasmtime::Result<Vec<Resource<Entity>>> {
        let selected = self.get(&consumed_args)?.entities.get(&key).cloned();
        selected
            .unwrap_or_default()
            .into_iter()
            .map(|entity| {
                self.add(entity)
                    .map_err(|_| wasmtime::Error::msg("failed to add entity resource"))
            })
            .collect()
    }

    fn drop(&mut self, rep: Resource<ConsumedArgs>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::command::HostCommand for PluginHostState {
    fn new(
        &mut self,
        names: Vec<String>,
        description: String,
    ) -> wasmtime::Result<Resource<Command>> {
        self.add(WasmCommand::new(names, description))
            .map_err(|_| wasmtime::Error::msg("Failed to add command resource"))
    }

    fn then(
        &mut self,
        command: Resource<Command>,
        node: Resource<CommandNode>,
    ) -> wasmtime::Result<()> {
        let node_data = self.take(node)?;
        let command_res = self.get_mut(&command)?;
        let cmd = std::mem::replace(command_res, WasmCommand::new(Vec::new(), String::new()));
        *command_res = cmd.then(node_data);
        Ok(())
    }

    fn execute_with_handler_id(
        &mut self,
        command: Resource<Command>,
        handler_id: u32,
    ) -> wasmtime::Result<()> {
        let plugin = self
            .plugin
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| wasmtime::Error::msg("Plugin dropped"))?;
        let server = self
            .server
            .clone()
            .ok_or_else(|| wasmtime::Error::msg("Server not initialized"))?;

        let executor = WasmCommandExecutor {
            handler_id,
            plugin,
            server,
        };
        let command_res = self.get_mut(&command)?;
        let cmd = std::mem::replace(command_res, WasmCommand::new(Vec::new(), String::new()));
        *command_res = cmd.executes(executor);
        Ok(())
    }

    fn drop(&mut self, rep: Resource<Command>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::command::HostCommandSender for PluginHostState {
    fn get_command_sender_type(
        &mut self,
        res: Resource<CommandSender>,
    ) -> wasmtime::Result<CommandSenderType> {
        let sender = self.get(&res)?.clone();
        match sender {
            puffkin_core::command::CommandSender::Console
            | puffkin_core::command::CommandSender::Collector(_) => Ok(CommandSenderType::Console),
            puffkin_core::command::CommandSender::Player(player) => {
                Ok(CommandSenderType::Player(self.add(player)?))
            }
            puffkin_core::command::CommandSender::CommandBlock(block_entity, world, _) => Ok(
                CommandSenderType::CommandBlock((self.add(block_entity)?, self.add(world)?)),
            ),
            puffkin_core::command::CommandSender::Dummy => Ok(CommandSenderType::Dummy),
        }
    }

    fn get_name(&mut self, sender: Resource<CommandSender>) -> wasmtime::Result<String> {
        Ok(self.get(&sender)?.to_string())
    }

    fn send_message(
        &mut self,
        sender: Resource<CommandSender>,
        text: Resource<TextComponent>,
    ) -> wasmtime::Result<()> {
        let component = self.take(text)?;
        self.get(&sender)?.send_message(component);
        Ok(())
    }

    fn send_system_message(
        &mut self,
        sender: Resource<CommandSender>,
        text: Resource<TextComponent>,
    ) -> wasmtime::Result<()> {
        let component = self.take(text)?;
        self.get(&sender)?.send_message(component);
        Ok(())
    }

    fn send_error(
        &mut self,
        sender: Resource<CommandSender>,
        text: Resource<TextComponent>,
    ) -> wasmtime::Result<()> {
        let component = self.take(text)?;
        self.get(&sender)?
            .send_message(component.color(puffkin_util::text::color::Color::Named(
                puffkin_util::text::color::NamedColor::Red,
            )));
        Ok(())
    }

    fn set_success_count(
        &mut self,
        sender: Resource<CommandSender>,
        count: i32,
    ) -> wasmtime::Result<()> {
        self.get_mut(&sender)?.set_success_count(count as u32);
        Ok(())
    }

    fn is_player(&mut self, sender: Resource<CommandSender>) -> wasmtime::Result<bool> {
        Ok(matches!(
            self.get(&sender)?,
            puffkin_core::command::CommandSender::Player(_)
        ))
    }

    fn is_console(&mut self, sender: Resource<CommandSender>) -> wasmtime::Result<bool> {
        Ok(matches!(
            self.get(&sender)?,
            puffkin_core::command::CommandSender::Console
                | puffkin_core::command::CommandSender::Collector(_)
        ))
    }

    fn as_player(
        &mut self,
        sender: Resource<CommandSender>,
    ) -> wasmtime::Result<Option<Resource<Player>>> {
        if let puffkin_core::command::CommandSender::Player(player) = &self.get(&sender)? {
            Ok(Some(self.add(player.clone()).map_err(|_| {
                wasmtime::Error::msg("Failed to add player resource")
            })?))
        } else {
            Ok(None)
        }
    }

    fn permission_level(
        &mut self,
        sender: Resource<CommandSender>,
    ) -> wasmtime::Result<PermissionLevel> {
        Ok(match self.get(&sender)?.permission_lvl() {
            puffkin_util::PermissionLvl::Zero => PermissionLevel::Zero,
            puffkin_util::PermissionLvl::One => PermissionLevel::One,
            puffkin_util::PermissionLvl::Two => PermissionLevel::Two,
            puffkin_util::PermissionLvl::Three => PermissionLevel::Three,
            puffkin_util::PermissionLvl::Four => PermissionLevel::Four,
        })
    }

    fn has_permission_level(
        &mut self,
        sender: Resource<CommandSender>,
        level: PermissionLevel,
    ) -> wasmtime::Result<bool> {
        let required = match level {
            PermissionLevel::Zero => puffkin_util::PermissionLvl::Zero,
            PermissionLevel::One => puffkin_util::PermissionLvl::One,
            PermissionLevel::Two => puffkin_util::PermissionLvl::Two,
            PermissionLevel::Three => puffkin_util::PermissionLvl::Three,
            PermissionLevel::Four => puffkin_util::PermissionLvl::Four,
        };
        Ok(self.get(&sender)?.permission_lvl() >= required)
    }

    fn position(&mut self, sender: Resource<CommandSender>) -> wasmtime::Result<Option<Position>> {
        Ok(self.get(&sender)?.position().map(|p| (p.x, p.y, p.z)))
    }

    fn world(
        &mut self,
        sender: Resource<CommandSender>,
    ) -> wasmtime::Result<Option<Resource<World>>> {
        if let Some(world) = self.get(&sender)?.world() {
            Ok(Some(self.add(world).map_err(|_| {
                wasmtime::Error::msg("Failed to add world resource")
            })?))
        } else {
            Ok(None)
        }
    }

    fn get_locale(&mut self, sender: Resource<CommandSender>) -> wasmtime::Result<Locale> {
        Ok(map_util_locale_to_wit(self.get(&sender)?.get_locale()))
    }

    fn should_receive_feedback(
        &mut self,
        sender: Resource<CommandSender>,
    ) -> wasmtime::Result<bool> {
        Ok(self.get(&sender)?.should_receive_feedback())
    }

    fn should_broadcast_console_to_ops(
        &mut self,
        sender: Resource<CommandSender>,
    ) -> wasmtime::Result<bool> {
        Ok(self.get(&sender)?.should_broadcast_console_to_ops())
    }

    fn should_track_output(&mut self, sender: Resource<CommandSender>) -> wasmtime::Result<bool> {
        Ok(self.get(&sender)?.should_track_output())
    }

    fn drop(&mut self, rep: Resource<CommandSender>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl puffkin::plugin::command::HostCommandSenderWithStore<PluginHostState>
    for HasSelf<PluginHostState>
{
    async fn has_permission(
        accessor: &Accessor<PluginHostState, Self>,
        sender: Resource<CommandSender>,
        node: String,
    ) -> wasmtime::Result<bool> {
        let sender = accessor.get_res(&sender)?;
        let server = accessor.server()?;

        run_blocking(accessor, move || sender.has_permission(&server, &node)).await
    }
}

impl puffkin::plugin::command::HostCommandNode for PluginHostState {
    fn literal(&mut self, name: String) -> wasmtime::Result<Resource<CommandNode>> {
        self.add(WasmCommandNode::Literal(literal(name)))
            .map_err(|_| wasmtime::Error::msg("Failed to add literal node"))
    }

    fn argument(
        &mut self,
        name: String,
        arg_type: ArgumentType,
    ) -> wasmtime::Result<Resource<CommandNode>> {
        let node = match arg_type {
            ArgumentType::Bool => WasmCommandNode::Argument(argument(name, BoolArgumentType)),
            ArgumentType::Float((min, max)) => WasmCommandNode::Argument(argument(
                name,
                FloatArgumentType::new(min.unwrap_or(f32::MIN), max.unwrap_or(f32::MAX)),
            )),
            ArgumentType::Double((min, max)) => WasmCommandNode::Argument(argument(
                name,
                DoubleArgumentType::new(min.unwrap_or(f64::MIN), max.unwrap_or(f64::MAX)),
            )),
            ArgumentType::Integer((min, max)) => WasmCommandNode::Argument(argument(
                name,
                IntegerArgumentType::new(min.unwrap_or(i32::MIN), max.unwrap_or(i32::MAX)),
            )),
            ArgumentType::Long((min, max)) => WasmCommandNode::Argument(argument(
                name,
                LongArgumentType::new(min.unwrap_or(i64::MIN), max.unwrap_or(i64::MAX)),
            )),
            ArgumentType::String(st) => match st {
                StringType::SingleWord => {
                    WasmCommandNode::Argument(argument(name, StringArgumentType::SingleWord))
                }
                StringType::Quotable => {
                    WasmCommandNode::Argument(argument(name, StringArgumentType::QuotablePhrase))
                }
                StringType::Greedy => {
                    WasmCommandNode::Argument(argument(name, StringArgumentType::GreedyPhrase))
                }
            },
            ArgumentType::Entities => {
                WasmCommandNode::Argument(argument(name, EntityArgumentType::Entities))
            }
            ArgumentType::Entity => {
                WasmCommandNode::Argument(argument(name, EntityArgumentType::Entity))
            }
            ArgumentType::Players => {
                WasmCommandNode::Argument(argument(name, EntityArgumentType::Players))
            }
            ArgumentType::GameProfile => {
                WasmCommandNode::Argument(argument(name, GameProfileArgumentType))
            }
            ArgumentType::BlockPos => {
                WasmCommandNode::Argument(argument(name, BlockPosArgumentType))
            }
            ArgumentType::Position3d => {
                WasmCommandNode::Argument(argument(name, Vec3ArgumentType::Default))
            }
            ArgumentType::Position2d => {
                WasmCommandNode::Argument(argument(name, Vec2ArgumentType::Default))
            }
            ArgumentType::BlockState => {
                WasmCommandNode::Argument(argument(name, BlockArgumentType))
            }
            ArgumentType::BlockPredicate => {
                WasmCommandNode::Argument(argument(name, BlockPredicateArgumentType))
            }
            ArgumentType::Item => WasmCommandNode::Argument(argument(name, ItemStackArgumentType)),
            ArgumentType::ItemPredicate => {
                WasmCommandNode::Argument(argument(name, ItemPredicateArgumentType))
            }
            ArgumentType::Component => {
                WasmCommandNode::Argument(argument(name, ComponentArgumentType))
            }
            ArgumentType::Rotation => {
                WasmCommandNode::Argument(argument(name, RotationArgumentType))
            }
            ArgumentType::ResourceLocation | ArgumentType::Resource(_) => {
                WasmCommandNode::Argument(argument(name, IdentifierArgumentType))
            }
            ArgumentType::EntityAnchor => {
                WasmCommandNode::Argument(argument(name, EntityAnchorArgumentType))
            }
            ArgumentType::Gamemode => {
                WasmCommandNode::Argument(argument(name, GameModeArgumentType))
            }
            ArgumentType::Difficulty => {
                WasmCommandNode::Argument(argument(name, StringArgumentType::SingleWord))
            }
            ArgumentType::Time(min) => {
                WasmCommandNode::Argument(argument(name, TimeArgumentType::new(min.unwrap_or(0))))
            }
            _ => {
                return Err(wasmtime::Error::msg(format!(
                    "Unimplemented argument type: {arg_type:?}"
                )));
            }
        };
        self.add(node)
            .map_err(|_| wasmtime::Error::msg("Failed to add argument node"))
    }

    fn then(
        &mut self,
        self_node: Resource<CommandNode>,
        node: Resource<CommandNode>,
    ) -> wasmtime::Result<()> {
        let child = self.take(node)?;
        let parent = self.get_mut(&self_node)?;
        let builder = std::mem::replace(parent, WasmCommandNode::Literal(literal("")));
        *parent = builder.then(child);
        Ok(())
    }

    fn execute_with_handler_id(
        &mut self,
        node: Resource<CommandNode>,
        handler_id: u32,
    ) -> wasmtime::Result<()> {
        let plugin = self
            .plugin
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| wasmtime::Error::msg("Plugin dropped"))?;
        let server = self
            .server
            .clone()
            .ok_or_else(|| wasmtime::Error::msg("Server not initialized"))?;

        let executor = WasmCommandExecutor {
            handler_id,
            plugin,
            server,
        };
        let resource = self.get_mut(&node)?;
        let builder = std::mem::replace(resource, WasmCommandNode::Literal(literal("")));
        *resource = builder.executes(executor);
        Ok(())
    }

    fn suggest_with_handler_id(
        &mut self,
        node: Resource<CommandNode>,
        handler_id: u32,
    ) -> wasmtime::Result<()> {
        let plugin = self
            .plugin
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| wasmtime::Error::msg("Plugin dropped"))?;
        let server = self
            .server
            .clone()
            .ok_or_else(|| wasmtime::Error::msg("Server not initialized"))?;

        let provider = WasmCommandSuggestionProvider {
            handler_id,
            plugin,
            server,
        };
        let resource = self.get_mut(&node)?;
        let builder = std::mem::replace(resource, WasmCommandNode::Literal(literal("")));
        *resource = builder.suggests(provider);
        Ok(())
    }

    fn suggest_from_client(
        &mut self,
        node: Resource<CommandNode>,
        suggestions: WitClientSuggestions,
    ) -> wasmtime::Result<()> {
        let provider = match suggestions {
            WitClientSuggestions::AvailableSounds => ClientSuggestions::AvailableSounds,
            WitClientSuggestions::PostEffects => ClientSuggestions::PostEffects,
            WitClientSuggestions::SummonableEntities => ClientSuggestions::SummonableEntities,
        };
        let resource = self.get_mut(&node)?;
        let builder = std::mem::replace(resource, WasmCommandNode::Literal(literal("")));
        *resource = builder.suggests(provider);
        Ok(())
    }

    fn require_with_handler_id(
        &mut self,
        _node: Resource<CommandNode>,
        _handler_id: u32,
    ) -> wasmtime::Result<()> {
        Err(wasmtime::Error::msg(
            "require_with_handler_id not implemented",
        ))
    }

    fn require_permission(
        &mut self,
        node: Resource<CommandNode>,
        permission: String,
    ) -> wasmtime::Result<()> {
        let resource = self.get_mut(&node)?;
        let builder = std::mem::replace(resource, WasmCommandNode::Literal(literal("")));
        *resource = builder.requires(permission);
        Ok(())
    }

    fn drop(&mut self, rep: Resource<CommandNode>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

#[expect(clippy::too_many_lines)]
pub(crate) const fn map_util_locale_to_wit(locale: puffkin_util::translation::Locale) -> Locale {
    match locale {
        puffkin_util::translation::Locale::AfZa => Locale::AfZa,
        puffkin_util::translation::Locale::ArSa => Locale::ArSa,
        puffkin_util::translation::Locale::AstEs => Locale::AstEs,
        puffkin_util::translation::Locale::AzAz => Locale::AzAz,
        puffkin_util::translation::Locale::BaRu => Locale::BaRu,
        puffkin_util::translation::Locale::Bar => Locale::Bar,
        puffkin_util::translation::Locale::BeBy => Locale::BeBy,
        puffkin_util::translation::Locale::BgBg => Locale::BgBg,
        puffkin_util::translation::Locale::BrFr => Locale::BrFr,
        puffkin_util::translation::Locale::Brb => Locale::Brb,
        puffkin_util::translation::Locale::BsBa => Locale::BsBa,
        puffkin_util::translation::Locale::CaEs => Locale::CaEs,
        puffkin_util::translation::Locale::CsCz => Locale::CsCz,
        puffkin_util::translation::Locale::CyGb => Locale::CyGb,
        puffkin_util::translation::Locale::DaDk => Locale::DaDk,
        puffkin_util::translation::Locale::DeAt => Locale::DeAt,
        puffkin_util::translation::Locale::DeCh => Locale::DeCh,
        puffkin_util::translation::Locale::DeDe => Locale::DeDe,
        puffkin_util::translation::Locale::ElGr => Locale::ElGr,
        puffkin_util::translation::Locale::EnAu => Locale::EnAu,
        puffkin_util::translation::Locale::EnCa => Locale::EnCa,
        puffkin_util::translation::Locale::EnGb => Locale::EnGb,
        puffkin_util::translation::Locale::EnNz => Locale::EnNz,
        puffkin_util::translation::Locale::EnPt => Locale::EnPt,
        puffkin_util::translation::Locale::EnUd => Locale::EnUd,
        puffkin_util::translation::Locale::EnUs => Locale::EnUs,
        puffkin_util::translation::Locale::Enp => Locale::Enp,
        puffkin_util::translation::Locale::Enws => Locale::Enws,
        puffkin_util::translation::Locale::EoUy => Locale::EoUy,
        puffkin_util::translation::Locale::EsAr => Locale::EsAr,
        puffkin_util::translation::Locale::EsCl => Locale::EsCl,
        puffkin_util::translation::Locale::EsEc => Locale::EsEc,
        puffkin_util::translation::Locale::EsEs => Locale::EsEs,
        puffkin_util::translation::Locale::EsMx => Locale::EsMx,
        puffkin_util::translation::Locale::EsUy => Locale::EsUy,
        puffkin_util::translation::Locale::EsVe => Locale::EsVe,
        puffkin_util::translation::Locale::Esan => Locale::Esan,
        puffkin_util::translation::Locale::EtEe => Locale::EtEe,
        puffkin_util::translation::Locale::EuEs => Locale::EuEs,
        puffkin_util::translation::Locale::FaIr => Locale::FaIr,
        puffkin_util::translation::Locale::FiFi => Locale::FiFi,
        puffkin_util::translation::Locale::FilPh => Locale::FilPh,
        puffkin_util::translation::Locale::FoFo => Locale::FoFo,
        puffkin_util::translation::Locale::FrCa => Locale::FrCa,
        puffkin_util::translation::Locale::FrFr => Locale::FrFr,
        puffkin_util::translation::Locale::FraDe => Locale::FraDe,
        puffkin_util::translation::Locale::FurIt => Locale::FurIt,
        puffkin_util::translation::Locale::FyNl => Locale::FyNl,
        puffkin_util::translation::Locale::GaIe => Locale::GaIe,
        puffkin_util::translation::Locale::GdGb => Locale::GdGb,
        puffkin_util::translation::Locale::GlEs => Locale::GlEs,
        puffkin_util::translation::Locale::HawUs => Locale::HawUs,
        puffkin_util::translation::Locale::HeIl => Locale::HeIl,
        puffkin_util::translation::Locale::HiIn => Locale::HiIn,
        puffkin_util::translation::Locale::HrHr => Locale::HrHr,
        puffkin_util::translation::Locale::HuHu => Locale::HuHu,
        puffkin_util::translation::Locale::HyAm => Locale::HyAm,
        puffkin_util::translation::Locale::IdId => Locale::IdId,
        puffkin_util::translation::Locale::IgNg => Locale::IgNg,
        puffkin_util::translation::Locale::IoEn => Locale::IoEn,
        puffkin_util::translation::Locale::IsIs => Locale::IsIs,
        puffkin_util::translation::Locale::Isv => Locale::Isv,
        puffkin_util::translation::Locale::ItIt => Locale::ItIt,
        puffkin_util::translation::Locale::JaJp => Locale::JaJp,
        puffkin_util::translation::Locale::JboEn => Locale::JboEn,
        puffkin_util::translation::Locale::KaGe => Locale::KaGe,
        puffkin_util::translation::Locale::KkKz => Locale::KkKz,
        puffkin_util::translation::Locale::KnIn => Locale::KnIn,
        puffkin_util::translation::Locale::KoKr => Locale::KoKr,
        puffkin_util::translation::Locale::Ksh => Locale::Ksh,
        puffkin_util::translation::Locale::KwGb => Locale::KwGb,
        puffkin_util::translation::Locale::LaLa => Locale::LaLa,
        puffkin_util::translation::Locale::LbLu => Locale::LbLu,
        puffkin_util::translation::Locale::LiLi => Locale::LiLi,
        puffkin_util::translation::Locale::Lmo => Locale::Lmo,
        puffkin_util::translation::Locale::LoLa => Locale::LoLa,
        puffkin_util::translation::Locale::LolUs => Locale::LolUs,
        puffkin_util::translation::Locale::LtLt => Locale::LtLt,
        puffkin_util::translation::Locale::LvLv => Locale::LvLv,
        puffkin_util::translation::Locale::Lzh => Locale::Lzh,
        puffkin_util::translation::Locale::MkMk => Locale::MkMk,
        puffkin_util::translation::Locale::MnMn => Locale::MnMn,
        puffkin_util::translation::Locale::MsMy => Locale::MsMy,
        puffkin_util::translation::Locale::MtMt => Locale::MtMt,
        puffkin_util::translation::Locale::Nah => Locale::Nah,
        puffkin_util::translation::Locale::NdsDe => Locale::NdsDe,
        puffkin_util::translation::Locale::NlBe => Locale::NlBe,
        puffkin_util::translation::Locale::NlNl => Locale::NlNl,
        puffkin_util::translation::Locale::NnNo => Locale::NnNo,
        puffkin_util::translation::Locale::NoNo => Locale::NoNo,
        puffkin_util::translation::Locale::OcFr => Locale::OcFr,
        puffkin_util::translation::Locale::Ovd => Locale::Ovd,
        puffkin_util::translation::Locale::PlPl => Locale::PlPl,
        puffkin_util::translation::Locale::PtBr => Locale::PtBr,
        puffkin_util::translation::Locale::PtPt => Locale::PtPt,
        puffkin_util::translation::Locale::QyaAa => Locale::QyaAa,
        puffkin_util::translation::Locale::RoRo => Locale::RoRo,
        puffkin_util::translation::Locale::Rpr => Locale::Rpr,
        puffkin_util::translation::Locale::RuRu => Locale::RuRu,
        puffkin_util::translation::Locale::RyUa => Locale::RyUa,
        puffkin_util::translation::Locale::SahSah => Locale::SahSah,
        puffkin_util::translation::Locale::SeNo => Locale::SeNo,
        puffkin_util::translation::Locale::SkSk => Locale::SkSk,
        puffkin_util::translation::Locale::SlSi => Locale::SlSi,
        puffkin_util::translation::Locale::SoSo => Locale::SoSo,
        puffkin_util::translation::Locale::SqAl => Locale::SqAl,
        puffkin_util::translation::Locale::SrCs => Locale::SrCs,
        puffkin_util::translation::Locale::SrSp => Locale::SrSp,
        puffkin_util::translation::Locale::SvSe => Locale::SvSe,
        puffkin_util::translation::Locale::Sxu => Locale::Sxu,
        puffkin_util::translation::Locale::Szl => Locale::Szl,
        puffkin_util::translation::Locale::TaIn => Locale::TaIn,
        puffkin_util::translation::Locale::ThTh => Locale::ThTh,
        puffkin_util::translation::Locale::TlPh => Locale::TlPh,
        puffkin_util::translation::Locale::TlhAa => Locale::TlhAa,
        puffkin_util::translation::Locale::Tok => Locale::Tok,
        puffkin_util::translation::Locale::TrTr => Locale::TrTr,
        puffkin_util::translation::Locale::TtRu => Locale::TtRu,
        puffkin_util::translation::Locale::UkUa => Locale::UkUa,
        puffkin_util::translation::Locale::ValEs => Locale::ValEs,
        puffkin_util::translation::Locale::VecIt => Locale::VecIt,
        puffkin_util::translation::Locale::ViVn => Locale::ViVn,
        puffkin_util::translation::Locale::YiDe => Locale::YiDe,
        puffkin_util::translation::Locale::YoNg => Locale::YoNg,
        puffkin_util::translation::Locale::ZhCn => Locale::ZhCn,
        puffkin_util::translation::Locale::ZhHk => Locale::ZhHk,
        puffkin_util::translation::Locale::ZhTw => Locale::ZhTw,
        puffkin_util::translation::Locale::ZlmArab => Locale::ZlmArab,
    }
}

#[cfg(test)]
mod tests {
    use puffkin_core::command::node::detached::DetachedNode;
    use puffkin_protocol::java::client::play::SuggestionProviders;

    use super::*;
    use crate::puffkin::plugin::command::HostCommandNode;

    #[test]
    fn plugins_leave_suggestions_to_the_client() -> wasmtime::Result<()> {
        let mut state = PluginHostState::new();
        let node = state.argument("sound".into(), ArgumentType::ResourceLocation)?;
        let handle = Resource::new_borrow(node.rep());
        state.suggest_from_client(handle, WitClientSuggestions::AvailableSounds)?;
        let DetachedNode::Argument(node) = state.take(node)?.into_detached_node() else {
            return Err(wasmtime::Error::msg("not an argument"));
        };
        let suggestions = node.meta.suggestion_provider.map(|own| own.client_side());
        assert!(matches!(
            suggestions,
            Some(SuggestionProviders::AvailableSounds)
        ));
        Ok(())
    }
}
