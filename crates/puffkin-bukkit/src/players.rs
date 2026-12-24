//! Players' own state: movement, statistics, cooldowns and what they see.

use std::{
    path::Path,
    sync::{Arc, PoisonError, atomic::Ordering::Relaxed},
    time::{SystemTime, UNIX_EPOCH},
};

use pumpkin_core::{
    entity::{
        EntityBase,
        player::{
            Player, TitleMode,
            advancement::{AdvancementAward, PlayerAdvancement},
        },
    },
    net::{ClientPlatform, DisconnectReason},
};
use pumpkin_data::{
    Block,
    attributes::Attributes,
    chat_type::ChatType,
    entity::EntityType,
    item::Item,
    statistic::{CustomStatistic, StatisticCategory},
};
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::{
    Property,
    codec::{item_stack_seralizer::ItemStackSerializer, var_int::VarInt},
    java::client::play::{
        CAddResourcePack, CDisguisedChatMessage, COpenBook, CRemoveResourcePack, CSetEquipment,
        CSetPlayerInventory,
    },
};
use pumpkin_util::text::TextComponent;
use pumpkin_world::data::player_data::PlayerDataError;
use soulshale_abi::{
    Aabb, BlockPos, ItemStack, Location, Str, Uuid,
    players::{
        BlockChange, ChatSpec, ClientInfo, EquipmentItem, KnownPlayer, ParticleSpec, PlayTimes,
        PlayerInfo, PlayerPosition, PlayerState, ResourcePackSpec, SignSpec, SoundSpec, TitleSpec,
        player_flag, sign_flag,
    },
    status,
};
use soulshale_plugin_host::{
    Text,
    api::{self, Caller, Error, Result},
};

use crate::{
    advancements,
    client::block_entity,
    convert,
    effects::{self, Particles},
    server::GameServer,
    world::WorldView,
};

/// Ticks of a title without times of its own, as vanilla sets them.
const TITLE_TIMES: (i32, i32, i32) = (10, 70, 20);
const MILLIS_PER_TICK: i64 = 50;
const SIGN_LINES: usize = 4;
/// The longest chat message, in UTF-16 units.
const MAX_CHAT: usize = 256;

/// `name` as in the registry, such as `play_time`.
fn custom_statistic(name: &str) -> Option<CustomStatistic> {
    let mut variant = String::with_capacity(name.len());
    for word in name.split('_') {
        let mut letters = word.chars();
        variant.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        variant.push_str(letters.as_str());
    }
    serde_json::from_value(variant.into()).ok()
}

/// A statistic by its criteria name, such as `minecraft.mined:minecraft.stone`.
fn statistic(name: &str) -> Option<(StatisticCategory, i32)> {
    let (category, entry) = name.split_once(':')?;
    let short = |name: &str| name.strip_prefix("minecraft.").unwrap_or(name).to_owned();
    let (category, entry) = (short(category), short(entry));
    let category = StatisticCategory::from_registry_key(&category)?;
    let id = match category {
        StatisticCategory::Custom => custom_statistic(&entry)? as i32,
        StatisticCategory::Mined => i32::from(Block::from_registry_key(&entry)?.id.as_u16()),
        StatisticCategory::Killed | StatisticCategory::KilledBy => {
            i32::from(EntityType::from_name(&entry)?.id)
        }
        _ => i32::from(Item::from_registry_key(&entry)?.id),
    };
    Some((category, id))
}

fn known_statistic(name: &str) -> Result<(StatisticCategory, i32)> {
    statistic(name).ok_or_else(|| Error::not_found("no such statistic"))
}

/// The attack strength an attack would have now (`getAttackStrengthScale(0.5)`).
fn attack_strength(player: &Player) -> f64 {
    let Some(server) = player.world().server.upgrade() else {
        return 1.0;
    };
    let speed = player
        .living_entity
        .get_attribute_value(&Attributes::ATTACK_SPEED);
    player.get_attack_cooldown_progress(f64::from(server.basic_config.tps), 0.5, speed)
}

fn state(player: &Player) -> PlayerState {
    let entity = player.get_entity();
    let bounds = entity.bounding_box.load();
    let mut flags = player_flag::DETAILED;
    for (set, flag) in [
        (entity.on_ground.load(Relaxed), player_flag::ON_GROUND),
        (entity.is_sprinting(), player_flag::SPRINTING),
        (entity.is_sneaking(), player_flag::SNEAKING),
        (entity.is_swimming(), player_flag::SWIMMING),
        (entity.is_fall_flying(), player_flag::FALL_FLYING),
        (entity.get_vehicle().is_some(), player_flag::PASSENGER),
        (player.is_flying(), player_flag::FLYING),
        (
            player.client_loaded.load(Relaxed),
            player_flag::CLIENT_LOADED,
        ),
    ] {
        if set {
            flags |= flag;
        }
    }
    let teleport_id = player
        .awaiting_teleport
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|(id, _)| id.0);
    if teleport_id.is_some() {
        flags |= player_flag::AWAITING_TELEPORT;
    }
    #[expect(clippy::cast_possible_truncation, reason = "a value from 0 to 1")]
    let attack_strength = attack_strength(player) as f32;
    PlayerState {
        size: convert::size_of::<PlayerState>(),
        flags,
        pos: convert::abi_vec(entity.pos.load()),
        bounds: Aabb {
            min: convert::abi_vec(bounds.min),
            max: convert::abi_vec(bounds.max),
        },
        velocity: convert::abi_vec(entity.velocity.load()),
        yaw: entity.yaw.load(),
        pitch: entity.pitch.load(),
        fall_distance: entity.fall_distance.load(),
        attack_strength,
        input: 0,
        teleport_id: teleport_id.unwrap_or(-1),
    }
}

impl api::PlayersRead for WorldView {
    fn state(&self, player: Uuid) -> Result<PlayerState> {
        self.player(player).map(|player| state(&player))
    }

    fn statistic(&self, player: Uuid, name: &str) -> Result<i32> {
        let (category, id) = known_statistic(name)?;
        Ok(self.player(player)?.get_stat(category, id))
    }

    fn cooldown(&self, player: Uuid, group: &str) -> Result<i32> {
        let left = self
            .player(player)?
            .get_item_cooldown(&convert::qualified(group));
        Ok(left.unwrap_or(0).max(0))
    }

    fn advancement_done(&self, player: Uuid, advancement: &str) -> Result<bool> {
        let advancement = advancements::known(advancement)?;
        let player = self.player(player)?;
        Ok(advancements::of(&player)
            .progress
            .get_mut_or_start_progress(advancement)
            .is_done())
    }

    fn spectator_target(&self, player: Uuid) -> Result<Uuid> {
        self.player(player)?
            .camera_target_id
            .load()
            .and_then(|id| self.world.get_entity_by_id(id))
            .map(|entity| convert::abi_uuid(entity.get_entity().entity_uuid))
            .ok_or_else(|| Error::not_found("the player spectates nobody"))
    }
}

impl api::PlayersWrite for WorldView {
    fn set_statistic(&mut self, player: Uuid, name: &str, value: i32) -> Result<()> {
        let (category, id) = known_statistic(name)?;
        self.player(player)?.set_stat(category, id, value);
        Ok(())
    }

    fn set_cooldown(&mut self, player: Uuid, group: &str, ticks: i32) -> Result<()> {
        self.player(player)?
            .set_item_cooldown(&convert::qualified(group), ticks.max(0));
        Ok(())
    }

    fn resend_inventory(&mut self, player: Uuid) -> Result<()> {
        resend_menu(&self.player(player)?);
        Ok(())
    }

    fn set_advancement(
        &mut self,
        player: Uuid,
        advancement: &str,
        criterion: &str,
        granted: bool,
    ) -> Result<()> {
        let advancement = advancements::known(advancement)?;
        let player = self.player(player)?;
        let mut all = advancements::of(&player);
        let progress = all.progress.get_mut_or_start_progress(advancement);
        let criteria: Vec<Arc<str>> = if !criterion.is_empty() {
            vec![criterion.into()]
        } else if granted {
            progress.get_remaining_criteria().collect()
        } else {
            progress.get_completed_criteria().collect()
        };
        if !granted {
            for criterion in criteria {
                all.revoke(advancement, &criterion);
            }
            return Ok(());
        }
        let award = criteria
            .iter()
            .map(|criterion| all.award(advancement, criterion))
            .reduce(AdvancementAward::combine)
            .unwrap_or_default();
        drop(all);
        PlayerAdvancement::finish_award(&player, advancement, award);
        Ok(())
    }

    fn set_entity_hidden(&mut self, player: Uuid, entity: Uuid, hidden: bool) -> Result<()> {
        self.player(player)?
            .set_entity_hidden(convert::uuid(entity), hidden);
        Ok(())
    }

    fn refresh(&mut self, player: Uuid, respawn: bool) -> Result<()> {
        self.player(player)?.refresh_client(respawn);
        Ok(())
    }

    fn chat(&mut self, player: Uuid, text: &str) -> Result<()> {
        if text.encode_utf16().nth(MAX_CHAT).is_some() {
            return Err(Error::invalid("the message is too long"));
        }
        let (player, text) = (self.player(player)?, text.to_owned());
        let server = self.game.server.clone();
        self.game
            .server
            .runtime
            .spawn(async move { player.chat(&server, text).await });
        Ok(())
    }

    fn open_book(&mut self, player: Uuid, book: ItemStack) -> Result<()> {
        let book: ItemStackSerializer<'_> = self.game.stacks.get(book)?.into();
        let player = self.player(player)?;
        let inventory = player.inventory();
        let slot = VarInt(i32::from(inventory.get_selected_slot()));
        let held: ItemStackSerializer<'_> = inventory.held_item().into();
        // The client only opens a book it holds, so it holds this one for a moment
        player.try_send_client_packet(&CSetPlayerInventory::new(slot, &book));
        player.try_send_client_packet(&COpenBook::new(VarInt(0)));
        player.try_send_client_packet(&CSetPlayerInventory::new(slot, &held));
        Ok(())
    }

    fn open_sign(&mut self, player: Uuid, pos: BlockPos, front: bool) -> Result<()> {
        self.player(player)?
            .open_sign_editor(convert::block_pos(pos), front);
        Ok(())
    }

    fn set_profile(&mut self, player: Uuid, name: &str, properties: &str) -> Result<()> {
        let player = self.player(player)?;
        if name != player.gameprofile.name {
            return Err(Error::new(status::UNSUPPORTED, "a player keeps its name"));
        }
        let properties: Vec<Property> =
            serde_json::from_str(properties).map_err(|e| Error::invalid(e.to_string()))?;
        player.gameprofile.properties.store(Arc::new(properties));
        player.show_profile_again();
        Ok(())
    }

    fn request_respawn(&mut self, player: Uuid) -> Result<()> {
        let player = self.player(player)?;
        if player.living_entity.health.load() <= 0.0 {
            self.game
                .server
                .runtime
                .spawn(async move { player.respawn().await });
        }
        Ok(())
    }

    fn save_live(&mut self, player: Uuid) -> Result<()> {
        self.game
            .server
            .player_data_storage
            .extract_data_and_save_player(&*self.player(player)?)
            .map_err(|e| Error::new(status::ERROR, e.to_string()))
    }
}

impl api::PlayersGlobal for GameServer {
    fn online(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Uuid)) -> Result<()> {
        for player in self.server.get_all_players() {
            out(&convert::abi_uuid(player.gameprofile.id));
        }
        Ok(())
    }

    fn find(&self, _: &Caller<'_>, name: &str) -> Result<Uuid> {
        self.server
            .get_player_by_name(name)
            .map(|player| convert::abi_uuid(player.gameprofile.id))
            .ok_or_else(|| Error::not_found("no online player has that name"))
    }

    fn name(&self, _: &Caller<'_>, player: Uuid) -> Result<String> {
        Ok(self.player(player)?.gameprofile.name.clone())
    }

    fn info(&self, _: &Caller<'_>, player: Uuid) -> Result<PlayerInfo> {
        let player = self.player(player)?;
        Ok(PlayerInfo {
            size: convert::size_of::<PlayerInfo>(),
            world: self.handle(&player.world()),
            game_mode: convert::abi_game_mode(player.gamemode.load()),
            op_level: player.permission_lvl.load() as u32,
            ping: i32::try_from(player.ping.load(Relaxed)).unwrap_or(i32::MAX),
        })
    }

    fn client(&self, _: &Caller<'_>, player: Uuid, out: &mut dyn FnMut(&ClientInfo)) -> Result<()> {
        use soulshale_abi::players::{client_edition, client_flag, input_mode};
        let player = self.player(player)?;
        let address = player.client.address().to_string();
        let brand = match &*player.client {
            ClientPlatform::Java(client) => client.brand.load().as_ref().clone(),
            _ => None,
        }
        .unwrap_or_default();
        let bedrock = player.as_bedrock().is_some();
        out(&ClientInfo {
            size: convert::size_of::<ClientInfo>(),
            edition: if bedrock {
                client_edition::BEDROCK
            } else {
                client_edition::JAVA
            },
            protocol: pumpkin_data::packet::CURRENT_MC_VERSION.protocol_version(),
            flags: if matches!(&*player.client, ClientPlatform::SimulatedPlayer(_)) {
                client_flag::VIRTUAL
            } else {
                0
            },
            input_mode: input_mode::UNKNOWN,
            device_os: 0,
            version: Str::new(""),
            brand: Str::new(&brand),
            address: Str::new(&address),
            virtual_host: Str::new(""),
            handshake_host: Str::new(""),
        });
        Ok(())
    }

    fn position(&self, _: &Caller<'_>, player: Uuid) -> Result<PlayerPosition> {
        let player = self.player(player)?;
        Ok(self.position_of(&player))
    }

    fn positions(&self, _: &Caller<'_>, out: &mut dyn FnMut(&PlayerPosition)) -> Result<()> {
        for player in self.server.get_all_players() {
            out(&self.position_of(&player));
        }
        Ok(())
    }

    fn send_message(&self, _: &Caller<'_>, player: Uuid, message: Text<'_>) -> Result<()> {
        self.player(player)?
            .send_system_message(&convert::text(message));
        Ok(())
    }

    fn send_action_bar(&self, _: &Caller<'_>, player: Uuid, text: Text<'_>) -> Result<()> {
        self.player(player)?
            .show_title(&convert::text(text), &TitleMode::ActionBar);
        Ok(())
    }

    fn send_title(&self, _: &Caller<'_>, player: Uuid, title: &TitleSpec) -> Result<()> {
        let player = self.player(player)?;
        let or = |ticks: i32, vanilla| if ticks < 0 { vanilla } else { ticks };
        player.send_title_animation(
            or(title.fade_in_ticks, TITLE_TIMES.0),
            or(title.stay_ticks, TITLE_TIMES.1),
            or(title.fade_out_ticks, TITLE_TIMES.2),
        );
        // The client shows both with the title, so it goes last
        player.show_title(&convert::raw_text(&title.subtitle)?, &TitleMode::SubTitle);
        player.show_title(&convert::raw_text(&title.title)?, &TitleMode::Title);
        Ok(())
    }

    fn set_tab_list(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        header: Text<'_>,
        footer: Text<'_>,
    ) -> Result<()> {
        self.player(player)?
            .set_tab_list_header_footer(&convert::text(header), &convert::text(footer));
        Ok(())
    }

    fn set_display_name(&self, _: &Caller<'_>, player: Uuid, name: Text<'_>) -> Result<()> {
        self.player(player)?
            .set_display_name(convert::optional_text(name));
        Ok(())
    }

    fn set_list_name(&self, _: &Caller<'_>, player: Uuid, name: Text<'_>) -> Result<()> {
        self.player(player)?
            .set_tab_list_name(convert::optional_text(name));
        Ok(())
    }

    fn set_list_order(&self, _: &Caller<'_>, player: Uuid, order: i32) -> Result<()> {
        self.player(player)?.set_tab_list_order(order);
        Ok(())
    }

    fn display_name(&self, _: &Caller<'_>, player: Uuid) -> Result<String> {
        let player = self.player(player)?;
        let name = player
            .display_name
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(convert::json);
        Ok(name.unwrap_or_default())
    }

    fn list_name(&self, _: &Caller<'_>, player: Uuid) -> Result<String> {
        let name = self.player(player)?.get_tab_list_name();
        Ok(name.as_ref().map(convert::json).unwrap_or_default())
    }

    fn kick(&self, _: &Caller<'_>, player: Uuid, reason: Text<'_>) -> Result<()> {
        self.player(player)?
            .kick(DisconnectReason::Kicked, &convert::text(reason));
        Ok(())
    }

    fn transfer(&self, _: &Caller<'_>, player: Uuid, host: &str, port: u32) -> Result<()> {
        let port = u16::try_from(port).map_err(|_| Error::invalid("no such port"))?;
        let _sent = self.player(player)?.transfer(host, port);
        Ok(())
    }

    fn move_to(&self, _: &Caller<'_>, player: Uuid, to: &Location) -> Result<()> {
        self.move_player(&self.player(player)?, to)
    }

    fn play_times(&self, _: &Caller<'_>, player: Uuid) -> Result<PlayTimes> {
        let id = convert::uuid(player);
        let online = self.find_player(id);
        let saved = std::fs::metadata(self.players_folder().join(format!("{id}.dat"))).ok();
        let now = millis(Ok(SystemTime::now()));
        let created = saved.as_ref().map_or(now, |file| millis(file.created()));
        let written = saved.as_ref().map_or(0, |file| millis(file.modified()));
        let times = |played_before: bool, last_login, last_seen| PlayTimes {
            size: convert::size_of::<PlayTimes>(),
            played_before: played_before.into(),
            first_played: created,
            last_played: written,
            last_login,
            last_seen,
        };
        if let Some(player) = online {
            let ticks = i64::from(player.tick_counter.load(Relaxed));
            let joined = now - ticks * MILLIS_PER_TICK;
            return Ok(times(player.has_played_before.load(Relaxed), joined, now));
        }
        if saved.is_none() {
            return Err(never_played());
        }
        Ok(times(true, written, written))
    }

    fn profile_properties(&self, _: &Caller<'_>, player: Uuid) -> Result<String> {
        let player = self.player(player)?;
        let properties = player.gameprofile.properties.load();
        serde_json::to_string(&**properties).map_err(|e| Error::invalid(e.to_string()))
    }

    fn known(&self, _: &Caller<'_>, out: &mut dyn FnMut(&KnownPlayer)) -> Result<()> {
        let Ok(files) = std::fs::read_dir(self.players_folder()) else {
            return Ok(());
        };
        for file in files.flatten() {
            let path = file.path();
            let Some(id) = path
                .file_stem()
                .and_then(|name| uuid::Uuid::parse_str(name.to_str()?).ok())
                .filter(|_| path.extension().is_some_and(|extension| extension == "dat"))
            else {
                continue;
            };
            let seen = file.metadata().and_then(|file| file.modified());
            out(&KnownPlayer {
                size: convert::size_of::<KnownPlayer>(),
                player: convert::abi_uuid(id),
                name: Str::new(&self.cached_name(id).unwrap_or_default()),
                last_seen: millis(seen),
            });
        }
        Ok(())
    }

    fn hidden_by_default(&self, _: &Caller<'_>, _: &mut dyn FnMut(&Uuid)) -> Result<()> {
        Ok(())
    }

    fn play_sound(&self, _: &Caller<'_>, player: Uuid, sound: &SoundSpec) -> Result<()> {
        let packet = effects::sound(sound)?;
        self.player(player)?.try_send_client_packet(&packet);
        Ok(())
    }

    fn stop_sound(&self, _: &Caller<'_>, player: Uuid, sound: &str, source: u32) -> Result<()> {
        let sound = (!sound.is_empty()).then(|| convert::qualified(sound).into_owned());
        self.player(player)?
            .stop_sound(sound, effects::category(source));
        Ok(())
    }

    fn spawn_particle(&self, _: &Caller<'_>, player: Uuid, spec: &ParticleSpec) -> Result<()> {
        Particles::new(spec)?.send(&*self.player(player)?);
        Ok(())
    }

    fn send_block_changes(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        changes: &[BlockChange],
    ) -> Result<()> {
        let player = self.player(player)?;
        for change in changes {
            let state =
                u16::try_from(change.state).map_err(|_| Error::invalid("no such block state"))?;
            player.send_block_change(convert::block_pos(change.pos), state);
        }
        Ok(())
    }

    fn send_sign(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        pos: BlockPos,
        sign: &SignSpec,
    ) -> Result<()> {
        let kind = if sign.flags & sign_flag::HANGING == 0 {
            "sign"
        } else {
            "hanging_sign"
        };
        let mut nbt = NbtCompound::new();
        for (side, lines) in [("front_text", &sign.front), ("back_text", &sign.back)] {
            nbt.put(side, sign_side(sign, convert::items_of(lines)?)?);
        }
        self.player(player)?
            .try_send_client_packet(&block_entity(pos, kind, nbt)?);
        Ok(())
    }

    fn send_equipment(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        entity: i32,
        items: &[EquipmentItem],
    ) -> Result<()> {
        let equipment = items
            .iter()
            .map(|item| {
                let slot = i8::try_from(item.slot).map_err(|_| Error::invalid("no such slot"))?;
                Ok((slot, self.stacks.get(item.stack)?.into()))
            })
            .collect::<Result<Vec<_>>>()?;
        self.player(player)?
            .try_send_client_packet(&CSetEquipment::new(VarInt(entity), equipment));
        Ok(())
    }

    fn push_resource_pack(
        &self,
        _: &Caller<'_>,
        player: Uuid,
        pack: &ResourcePackSpec,
    ) -> Result<()> {
        self.player(player)?
            .try_send_client_packet(&CAddResourcePack::new(
                &convert::uuid(pack.id),
                convert::str_of(&pack.url)?,
                convert::str_of(&pack.hash)?,
                pack.required != 0,
                convert::raw_optional_text(&pack.prompt)?,
            ));
        Ok(())
    }

    fn pop_resource_pack(&self, _: &Caller<'_>, player: Uuid, id: Uuid, all: bool) -> Result<()> {
        let id = convert::uuid(id);
        self.player(player)?
            .try_send_client_packet(&CRemoveResourcePack::new((!all).then_some(&id)));
        Ok(())
    }

    fn send_chat(&self, _: &Caller<'_>, player: Uuid, chat: &ChatSpec) -> Result<()> {
        let kind = ChatType::from_name(convert::str_of(&chat.chat_type)?)
            .ok_or_else(|| Error::invalid("no such chat type"))?;
        self.player(player)?
            .try_send_client_packet(&CDisguisedChatMessage::new(
                &convert::raw_text(&chat.message)?,
                // The registry's ids count from one here
                VarInt(kind as i32 + 1),
                &convert::raw_text(&chat.sender)?,
                convert::raw_optional_text(&chat.target)?.as_ref(),
            ));
        Ok(())
    }

    fn saved_data(&self, _: &Caller<'_>, player: Uuid) -> Result<Vec<u8>> {
        self.server
            .player_data_storage
            .load_data(&convert::uuid(player))
            .map_err(|e| Error::new(status::ERROR, e.to_string()))?
            .map(convert::nbt_bytes)
            .ok_or_else(never_played)
    }

    fn save_data(&self, _: &Caller<'_>, player: Uuid, nbt: &[u8]) -> Result<()> {
        let id = convert::uuid(player);
        if self.find_player(id).is_some() {
            return Err(Error::new(status::WRONG_PHASE, "the player is online"));
        }
        let failed = |e: PlayerDataError| Error::new(status::ERROR, e.to_string());
        let players = &self.server.player_data_storage;
        let mut data = players
            .load_data(&id)
            .map_err(failed)?
            .ok_or_else(never_played)?;
        data.child_tags.extend(convert::nbt(nbt)?.child_tags);
        players
            .storage()
            .save_player_data(&id, data)
            .map_err(failed)
    }
}

/// One side of a sign as its block entity data has it.
fn sign_side(sign: &SignSpec, lines: &[soulshale_abi::Text]) -> Result<NbtTag> {
    let color = match convert::str_of(&sign.color)? {
        "" => "black",
        color => color,
    };
    let mut messages = lines
        .iter()
        .take(SIGN_LINES)
        .map(|line| Ok(convert::text_nbt(&convert::raw_text(line)?)))
        .collect::<Result<Vec<_>>>()?;
    messages.resize_with(SIGN_LINES, || convert::text_nbt(&TextComponent::empty()));
    let mut side = NbtCompound::new();
    side.put_list("messages", messages);
    side.put_string("color", color.to_owned());
    side.put_bool("has_glowing_text", sign.flags & sign_flag::GLOWING != 0);
    Ok(NbtTag::Compound(side))
}

fn never_played() -> Error {
    Error::not_found("the player has no saved data")
}

/// Milliseconds since the Unix epoch, 0 for a time the file system doesn't know.
pub fn millis(time: std::io::Result<SystemTime>) -> i64 {
    time.ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .and_then(|time| i64::try_from(time.as_millis()).ok())
        .unwrap_or(0)
}

impl GameServer {
    fn players_folder(&self) -> &Path {
        self.server.player_data_storage.storage().get_data_path()
    }

    pub fn cached_name(&self, id: uuid::Uuid) -> Option<String> {
        let mut cache = self
            .server
            .data
            .user_cache
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        cache.get_by_uuid(id).map(|entry| entry.name)
    }
}

/// Sends the player's open menu again, the carried stack included.
pub fn resend_menu(player: &Arc<Player>) {
    let handler = player
        .current_screen_handler
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    handler
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .sync_state();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_are_found_by_their_criteria_name() {
        let id = |name| statistic(name).map(|(category, id)| (category as i32, id));
        assert_eq!(
            id("minecraft.custom:minecraft.interact_with_blast_furnace"),
            Some((
                StatisticCategory::Custom as i32,
                CustomStatistic::InteractWithBlastFurnace as i32
            ))
        );
        assert_eq!(
            id("minecraft.mined:minecraft.stone"),
            Some((StatisticCategory::Mined as i32, 1))
        );
        assert_eq!(id("minecraft.mined:minecraft.no_such_block"), None);
        assert_eq!(id("jump"), None);
    }
}
