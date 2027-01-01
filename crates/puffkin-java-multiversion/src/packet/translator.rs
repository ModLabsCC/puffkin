use std::borrow::Cow;

use puffkin_data::{dimension::Dimension, entity::EntityType};
use puffkin_protocol::{
    ConnectionState, VarInt,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::legacy::ids;
use crate::packet::shares_current_layouts;
use crate::translate::{
    advancement, animation, attribute, block, block_entity, border, boss_bar, chat, chat_message,
    chunk, combat, commands,
    container::{self, OpenMenu},
    cooldown, effect, entity, entity_data, explosion, game_event, inventory,
    known_entities::KnownEntities,
    light, login, map, menu, movement, particle,
    passengers::Passengers,
    player_info::{self, Profiles},
    player_spawn::{self, CurrentWorld},
    plugin_message, recipe, registry, resource_pack, serverbound, sound, stats, suggestion,
    tag_query, tags, team, time, title, trade, transfer,
};

type PayloadTranslator = fn(&[u8], JavaMinecraftVersion) -> Option<Vec<u8>>;
type IdAndPayloadTranslator = fn(&[u8], JavaMinecraftVersion) -> Option<(i32, Vec<u8>)>;

/// Translates the play packets sent to one older client, in the order the client gets them.
pub struct PlayTranslator {
    version: JavaMinecraftVersion,
    entities: KnownEntities,
    world: CurrentWorld,
    open_menu: OpenMenu,
    passengers: Passengers,
    /// Only filled for clients before 1.8.
    profiles: Profiles,
}

/// Translates chunks, which only depend on the version and world of a client.
#[derive(Clone, PartialEq, Eq)]
pub struct ChunkTranslator {
    version: JavaMinecraftVersion,
    dimension: Dimension,
}

impl ChunkTranslator {
    /// [`PlayTranslator::translate`] of a chunk packet, for all clients with this translator.
    pub fn translate<E>(
        &self,
        packet: &[u8],
        send: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut translator = PlayTranslator::new(self.version);
        translator.world.dimension = self.dimension.clone();
        translator.translate(packet, send)
    }
}

impl PlayTranslator {
    /// Whether the client is in another world after `packet`, so that [`Self::for_chunks`] changes.
    #[must_use]
    pub fn changes_world(mut packet: &[u8]) -> bool {
        use ids::clientbound::play;

        (packet.get_var_int())
            .is_ok_and(|id| id.0 == play::LOGIN.current() || id.0 == play::RESPAWN.current())
    }

    /// `None` if the client gets chunks as they are.
    #[must_use]
    pub fn for_chunks(&self) -> Option<ChunkTranslator> {
        (!shares_current_layouts(self.version)).then(|| ChunkTranslator {
            version: self.version,
            dimension: self.world.dimension.clone(),
        })
    }

    #[must_use]
    pub fn new(version: JavaMinecraftVersion) -> Self {
        Self {
            version,
            entities: KnownEntities::default(),
            world: CurrentWorld::default(),
            open_menu: OpenMenu::default(),
            passengers: Passengers::default(),
            profiles: Profiles::default(),
        }
    }

    /// For a client that already shows a world with nothing in it but its own player.
    #[must_use]
    pub fn in_world(version: JavaMinecraftVersion, own_id: i32, dimension: Dimension) -> Self {
        let mut translator = Self::new(version);
        translator.entities.insert(own_id, EntityType::PLAYER.id);
        translator.world.dimension = dimension;
        translator
    }

    /// Translates `packet`, a packet id followed by the payload, and passes everything the client
    /// gets instead to `send`: nothing for a packet it lacks, or several packets.
    pub fn translate<E>(
        &mut self,
        packet: &[u8],
        mut send: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        if shares_current_layouts(self.version) {
            return send(packet);
        }
        let mut payload = packet;
        let Ok(VarInt(current_id)) = payload.get_var_int() else {
            return Ok(());
        };
        if self.version < JavaMinecraftVersion::V_1_9 {
            self.track_passengers(current_id, payload, &mut send)?;
        }
        let mut buffer = Vec::new();
        if let Some((client_id, packets)) = self.translate_to_several(current_id, payload) {
            for translated in packets.unwrap_or_default() {
                write_packet(&mut buffer, client_id, &translated);
                send(&buffer)?;
            }
        } else if let Some((client_id, translated)) = self.translate_packet(current_id, payload) {
            buffer.reserve(translated.len() + VarInt::MAX_SIZE.get());
            write_packet(&mut buffer, client_id, &translated);
            send(&buffer)?;
        } else {
            return Ok(());
        }

        for (client_id, translated) in self.packets_after(current_id, payload) {
            write_packet(&mut buffer, client_id, &translated);
            send(&buffer)?;
        }
        Ok(())
    }

    /// Packets older clients get one by one, for each entity, slot, player, action, part of a
    /// move or world on the way: the client's id and the payloads. `None` for all other packets.
    fn translate_to_several(
        &mut self,
        current_id: i32,
        payload: &[u8],
    ) -> Option<(i32, Option<Vec<Vec<u8>>>)> {
        use ids::clientbound::play;

        let version = self.version;
        let lists_players = version < JavaMinecraftVersion::V_1_19_3;
        let moves_in_steps = version < JavaMinecraftVersion::V_1_9;
        Some(match current_id {
            id if id == play::RESPAWN.current() => (
                play::RESPAWN.to_id(version),
                player_spawn::respawns_from_current(payload, version, &mut self.world),
            ),
            id if id == play::REMOVE_ENTITIES.current() => (
                play::REMOVE_ENTITIES.to_id(version),
                entity_data::remove_entities_from_current(payload, version, &mut self.entities),
            ),
            id if id == play::SET_EQUIPMENT.current() => (
                play::SET_EQUIPMENT.to_id(version),
                inventory::set_equipment_from_current(payload, version, &self.entities),
            ),
            id if id == play::PLAYER_INFO_UPDATE.current() && lists_players => (
                play::PLAYER_INFO.to_id(version),
                player_info::player_infos_from_current(payload, version, &mut self.profiles),
            ),
            id if id == play::PLAYER_INFO_REMOVE.current() && lists_players => (
                play::PLAYER_INFO.to_id(version),
                player_info::removed_player_infos_from_current(
                    payload,
                    version,
                    &mut self.profiles,
                ),
            ),
            id if id == play::MOVE_ENTITY_POS.current() && moves_in_steps => (
                play::MOVE_ENTITY_POS.to_id(version),
                movement::pos_moves_from_current(payload, version, &mut self.entities),
            ),
            id if id == play::MOVE_ENTITY_POS_ROT.current() && moves_in_steps => (
                play::MOVE_ENTITY_POS_ROT.to_id(version),
                movement::pos_rot_moves_from_current(payload, version, &mut self.entities),
            ),
            _ => return None,
        })
    }

    /// The parts of a packet that older clients get in packets of their own.
    fn packets_after(&mut self, current_id: i32, payload: &[u8]) -> Vec<(i32, Vec<u8>)> {
        use ids::clientbound::play;

        let version = self.version;
        if current_id == play::ADD_ENTITY.current() {
            let id = play::SET_ENTITY_DATA.to_id(version);
            return entity_data::entity_data_from_type(payload, version, &self.entities)
                .map(|payload| (id, payload))
                .into_iter()
                .collect();
        }
        if current_id == play::SET_EQUIPMENT.current() && version < JavaMinecraftVersion::V_1_21_5 {
            let id = play::SET_ENTITY_DATA.to_id(version);
            let entities = &mut self.entities;
            return entity_data::entity_data_from_equipment(payload, version, entities)
                .unwrap_or_default()
                .into_iter()
                .map(|payload| (id, payload))
                .collect();
        }
        if current_id == play::CONTAINER_SET_CONTENT.current()
            && version < JavaMinecraftVersion::V_1_17_1
        {
            return inventory::cursor_item_from_content(payload, version)
                .into_iter()
                .collect();
        }
        if current_id == play::ENTITY_POSITION_SYNC.current() {
            return movement::head_rotation_from_sync(payload, version)
                .into_iter()
                .collect();
        }
        if version >= JavaMinecraftVersion::V_1_18 {
            return Vec::new();
        }
        if current_id == play::LEVEL_CHUNK_WITH_LIGHT.current() {
            if version < JavaMinecraftVersion::V_1_9_3 {
                return chunk::block_entity_updates_from_current(
                    payload,
                    version,
                    &self.world.dimension,
                )
                .unwrap_or_default();
            }
            return self.light_after(payload).into_iter().collect();
        }
        if version >= JavaMinecraftVersion::V_1_13 {
            return Vec::new();
        }
        let blocks = if current_id == play::BLOCK_UPDATE.current() {
            block::updated_block(payload).map(|block| vec![block])
        } else if current_id == play::SECTION_BLOCKS_UPDATE.current() {
            block::section_updates(payload)
        } else {
            None
        };
        blocks
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(position, state)| block_entity::state_update(position, state, version))
            .collect()
    }

    /// The client's id and payload of a current packet; `None` drops it.
    fn translate_packet<'a>(
        &mut self,
        current_id: i32,
        payload: &'a [u8],
    ) -> Option<(i32, Cow<'a, [u8]>)> {
        use ids::clientbound::play;

        let version = self.version;
        if shares_current_layouts(version) {
            return Some((current_id, payload.into()));
        }
        let entities = &mut self.entities;
        if current_id == play::ADD_ENTITY.current() {
            let (id, payload) =
                entity::add_entity_from_current(payload, version, entities, &self.profiles)?;
            return Some((id, payload.into()));
        }
        if current_id == play::MOUNT_SCREEN_OPEN.current() {
            self.open_menu = OpenMenu::default();
            let mount = |id| entities.get(id);
            let (id, payload) = container::mount_screen_from_current(payload, version, mount)?;
            return Some((id, payload.into()));
        }
        if current_id == play::ENTITY_POSITION_SYNC.current() {
            let (id, payload) = movement::position_sync_from_current(payload, version, entities)?;
            return Some((id, payload.into()));
        }
        if border::is_border_packet(current_id) {
            let (id, payload) = border::border_from_current(current_id, payload, version)?;
            return Some((id, payload.into()));
        }
        if let Some(translate) = play_packet(current_id) {
            let (id, payload) = translate(payload, version)?;
            return Some((id, payload.into()));
        }

        let client_id = ids::clientbound_id(ConnectionState::Play, current_id, version)?;
        // A payload the client cannot read is dropped, not sent
        let payload = match current_id {
            id if id == play::LOGIN.current() => {
                player_spawn::login_from_current(payload, version, entities, &mut self.world)?
                    .into()
            }
            id if id == play::LEVEL_CHUNK_WITH_LIGHT.current() => {
                chunk::chunk_from_current(payload, version, &self.world.dimension)?.into()
            }
            id if id == play::LIGHT_UPDATE.current() => {
                light::light_update_from_current(payload, version, &self.world.dimension)?.into()
            }
            id if id == play::SET_TIME.current() => {
                entities.game_time = time::game_time(payload)?;
                time::set_time_from_current(payload, version)?.into()
            }
            id if id == play::SET_ENTITY_DATA.current() => {
                entity_data::set_entity_data_from_current(payload, version, entities)?.into()
            }
            id if id == play::UPDATE_ATTRIBUTES.current() => {
                attribute::update_attributes_from_current(payload, version, entities)?.into()
            }
            id if id == play::TELEPORT_ENTITY.current() => {
                movement::teleport_entity_from_current(payload, version, entities)?.into()
            }
            id if id == play::MOVE_ENTITY_ROT.current()
                && version < JavaMinecraftVersion::V_1_9 =>
            {
                movement::turn_from_current(payload, version, entities)?.into()
            }
            id if id == play::OPEN_SCREEN.current() => {
                self.open_menu.open(payload);
                menu::open_screen_from_current(payload, version)?.into()
            }
            id if id == play::CONTAINER_SET_DATA.current() => {
                container::set_data_from_current(payload, version, &mut self.open_menu)?.into()
            }
            _ => match play_payload(current_id) {
                Some(translate) => translate(payload, version)?.into(),
                None => payload.into(),
            },
        };
        Some((client_id, payload))
    }

    /// Sends passengers before 1.9, one link each.
    fn track_passengers<E>(
        &mut self,
        current_id: i32,
        payload: &[u8],
        mut send: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        use ids::clientbound::play;

        if current_id == play::LOGIN.current() || current_id == play::RESPAWN.current() {
            self.passengers.clear();
        }
        if current_id != play::SET_PASSENGERS.current() {
            return Ok(());
        }
        let mut buffer = Vec::new();
        for link in self
            .passengers
            .links_from_current(payload)
            .unwrap_or_default()
        {
            write_packet(
                &mut buffer,
                play::SET_ENTITY_LINK.to_id(self.version),
                &link,
            );
            send(&buffer)?;
        }
        Ok(())
    }

    /// The light of a chunk packet for clients that get it as its own packet.
    fn light_after(&self, payload: &[u8]) -> Option<(i32, Vec<u8>)> {
        use ids::clientbound::play;

        let light = chunk::light_from_current(payload, self.version, &self.world.dimension)?;
        let id = play::LIGHT_UPDATE.current();
        let id = ids::clientbound_id(ConnectionState::Play, id, self.version)?;
        Some((id, light))
    }
}

fn write_packet(buffer: &mut Vec<u8>, id: i32, payload: &[u8]) {
    buffer.clear();
    // Writing to a `Vec` can't fail
    let _ = buffer.write_var_int(&VarInt(id));
    buffer.extend_from_slice(payload);
}

/// Packets whose client id depends on the version or payload.
fn play_packet(current_id: i32) -> Option<IdAndPayloadTranslator> {
    use ids::clientbound::play;

    Some(match current_id {
        id if id == play::SWING_ANIMATION.current() => animation::swing_from_current,
        id if id == play::DAMAGE_EVENT.current() => animation::damage_from_current,
        id if id == play::OPEN_BOOK.current() => plugin_message::open_book_from_current,
        id if id == play::HURT_ANIMATION.current() => animation::hurt_from_current,
        id if id == play::RESET_SCORE.current() => chat::reset_score_from_current,
        id if id == play::SYSTEM_CHAT.current() => chat::system_chat_from_current,
        id if id == play::PLAYER_CHAT.current() => chat_message::player_chat_from_current,
        id if id == play::DISGUISED_CHAT.current() => chat_message::disguised_chat_from_current,
        id if id == play::SET_CURSOR_ITEM.current() => {
            inventory::set_cursor_item_packet_from_current
        }
        id if id == play::SET_PLAYER_INVENTORY.current() => {
            inventory::set_player_inventory_packet_from_current
        }
        id if id == play::SET_TITLE_TEXT.current() => title::title_from_current,
        id if id == play::SET_SUBTITLE_TEXT.current() => title::subtitle_from_current,
        id if id == play::SET_ACTION_BAR_TEXT.current() => title::action_bar_from_current,
        id if id == play::SET_TITLES_ANIMATION.current() => title::times_from_current,
        id if id == play::CLEAR_TITLES.current() => title::clear_from_current,
        id if id == play::PLAYER_COMBAT_ENTER.current() => combat::enter_from_current,
        id if id == play::PLAYER_COMBAT_END.current() => combat::end_from_current,
        id if id == play::PLAYER_COMBAT_KILL.current() => combat::kill_from_current,
        id if id == play::MERCHANT_OFFERS.current() => trade::merchant_offers_from_current,
        id if id == play::BLOCK_ENTITY_DATA.current() => {
            block_entity::block_entity_data_from_current
        }
        _ => return None,
    })
}

/// Payload translation of packets whose layout changed since the client's version.
fn play_payload(current_id: i32) -> Option<PayloadTranslator> {
    use ids::clientbound::play;

    Some(match current_id {
        id if id == play::COMMANDS.current() => commands::commands_from_current,
        id if id == play::COMMAND_SUGGESTIONS.current() => suggestion::suggestions_from_current,
        id if id == play::SET_DEFAULT_SPAWN_POSITION.current() => {
            player_spawn::spawn_position_from_current
        }
        id if id == play::UPDATE_ADVANCEMENTS.current() => {
            advancement::update_advancements_from_current
        }
        id if id == play::FORGET_LEVEL_CHUNK.current() => chat::forget_level_chunk_from_current,
        id if id == play::SET_PLAYER_TEAM.current() => team::set_player_team_from_current,
        id if id == play::CUSTOM_PAYLOAD.current() => plugin_message::play_from_current,
        id if id == play::TRANSFER.current() => transfer::transfer_from_current,
        id if id == play::DISCONNECT.current() => chat::component_from_current,
        id if id == play::TAB_LIST.current() => chat::tab_list_from_current,
        id if id == play::SERVER_DATA.current() => chat::server_data_from_current,
        id if id == play::CHANGE_DIFFICULTY.current() => chat::change_difficulty_from_current,
        id if id == play::KEEP_ALIVE.current() => chat::keep_alive_from_current,
        id if id == play::SET_HELD_SLOT.current() => chat::set_held_slot_from_current,
        id if id == play::SET_HEALTH.current() => chat::set_health_from_current,
        id if id == play::SET_EXPERIENCE.current() => chat::set_experience_from_current,
        id if id == play::ROTATE_HEAD.current() => chat::rotate_head_from_current,
        id if id == play::TAKE_ITEM_ENTITY.current() => chat::take_item_entity_from_current,
        id if id == play::SET_ENTITY_LINK.current() => chat::set_entity_link_from_current,
        id if id == play::SET_DISPLAY_OBJECTIVE.current() => chat::display_objective_from_current,
        id if id == play::SET_OBJECTIVE.current() => chat::set_objective_from_current,
        id if id == play::SET_SCORE.current() => chat::set_score_from_current,
        id if id == play::OPEN_SIGN_EDITOR.current() => chat::open_sign_editor_from_current,
        id if id == play::UPDATE_MOB_EFFECT.current() => effect::update_mob_effect_from_current,
        id if id == play::REMOVE_MOB_EFFECT.current() => effect::remove_mob_effect_from_current,
        id if id == play::BLOCK_EVENT.current() => chat::block_event_from_current,
        id if id == play::BLOCK_DESTRUCTION.current() => chat::block_destruction_from_current,
        id if id == play::LEVEL_EVENT.current() => chat::level_event_from_current,
        id if id == play::MOVE_ENTITY_POS.current() => movement::pos_from_current,
        id if id == play::MOVE_ENTITY_POS_ROT.current() => movement::pos_rot_from_current,
        id if id == play::MOVE_ENTITY_ROT.current() => movement::rot_from_current,
        id if id == play::SET_ENTITY_MOTION.current() => movement::entity_motion_from_current,
        id if id == play::PLAYER_ROTATION.current() => movement::player_rotation_from_current,
        id if id == play::PLAYER_POSITION.current() => movement::player_position_from_current,
        id if id == play::ANIMATE.current() => animation::animate_from_current,
        id if id == play::RECIPE_BOOK_ADD.current() => recipe::recipe_book_add_from_current,
        id if id == play::PLACE_GHOST_RECIPE.current() => recipe::place_ghost_recipe_from_current,
        id if id == play::UPDATE_RECIPES.current() => recipe::update_recipes_from_current,
        id if id == play::UPDATE_TAGS.current() => tags::play_update_tags_from_current,
        id if id == play::BLOCK_UPDATE.current() => block::block_update_from_current,
        id if id == play::SECTION_BLOCKS_UPDATE.current() => {
            block::section_blocks_update_from_current
        }
        id if id == play::CONTAINER_CLOSE.current() => container::close_from_current,
        id if id == play::BOSS_EVENT.current() => boss_bar::boss_event_from_current,
        id if id == play::COOLDOWN.current() => cooldown::cooldown_from_current,
        id if id == play::MAP_ITEM_DATA.current() => map::map_from_current,
        id if id == play::AWARD_STATS.current() => stats::award_stats_from_current,
        id if id == play::RESOURCE_PACK_PUSH.current() => resource_pack::push_from_current,
        id if id == play::TAG_QUERY.current() => tag_query::tag_query_from_current,
        id if id == play::PROJECTILE_POWER.current() => movement::projectile_power_from_current,
        id if id == play::CONTAINER_SET_CONTENT.current() => {
            inventory::container_set_content_from_current
        }
        id if id == play::CONTAINER_SET_SLOT.current() => {
            inventory::container_set_slot_from_current
        }
        id if id == play::PLAYER_INFO_UPDATE.current() => {
            player_info::player_info_update_from_current
        }
        id if id == play::SOUND.current() => sound::sound_from_current,
        id if id == play::EXPLODE.current() => explosion::explode_from_current,
        id if id == play::GAME_EVENT.current() => game_event::game_event_from_current,
        id if id == play::LEVEL_PARTICLES.current() => particle::level_particles_from_current,
        id if id == play::SOUND_ENTITY.current() => sound::sound_entity_from_current,
        id if id == play::STOP_SOUND.current() => sound::stop_sound_from_current,
        _ => return None,
    })
}

/// What a client expects back for a play packet and the current protocol no longer has: packet id
/// and payload in the client's format.
#[must_use]
pub fn play_packet_answer(
    packet_id: i32,
    raw_payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let new_id = ids::serverbound_to_current(ConnectionState::Play, packet_id, version)?;
    (new_id == ids::serverbound::play::CONTAINER_CLICK.current())
        .then(|| inventory::click_answer(raw_payload, version))?
}

/// A play packet of an older client as the current id and payload; `None` drops it. `rotation` is
/// the player's yaw and pitch, only read for packets that lack them.
#[must_use]
pub fn play_packet_to_current(
    packet_id: i32,
    raw_payload: &[u8],
    version: JavaMinecraftVersion,
    rotation: impl FnOnce() -> (f32, f32),
) -> Option<(i32, Vec<u8>)> {
    let new_id = ids::serverbound_to_current(ConnectionState::Play, packet_id, version)?;
    // Dropped when unreadable: core would take the rule's name for an id
    if new_id == ids::serverbound::play::SET_GAME_RULE.current() {
        return serverbound::set_game_rule_to_current(raw_payload, version)
            .map(|payload| (new_id, payload));
    }
    if shares_current_layouts(version) {
        return Some((new_id, raw_payload.to_vec()));
    }
    if serverbound::has_no_counterpart(new_id, version) {
        return None;
    }
    if new_id == ids::serverbound::play::INTERACT.current() {
        return serverbound::interact_to_current(raw_payload, version);
    }
    if new_id == ids::serverbound::play::PLAYER_COMMAND.current() {
        return serverbound::player_command_to_current(raw_payload, version);
    }
    if new_id == ids::serverbound::play::CLIENT_COMMAND.current() {
        return serverbound::client_command_to_current(raw_payload, version);
    }
    if new_id == ids::serverbound::play::USE_ITEM_ON.current() {
        return serverbound::use_item_on_to_current(raw_payload, version, rotation);
    }
    // Dropped for chat, which core would take for a command
    if new_id == ids::serverbound::play::COMMAND_SUGGESTION.current()
        && version < JavaMinecraftVersion::V_1_13
    {
        return suggestion::request_to_current(raw_payload, version);
    }
    if new_id == ids::serverbound::play::CUSTOM_PAYLOAD.current()
        && let Some(packet) = plugin_message::play_packet_to_current(raw_payload, version)
    {
        return Some(packet);
    }
    // Dropped when unreadable: the item would be taken for the pages
    if new_id == ids::serverbound::play::EDIT_BOOK.current()
        && version < JavaMinecraftVersion::V_1_17_1
    {
        return serverbound::edit_book_to_current(raw_payload, version)
            .map(|payload| (new_id, payload));
    }
    // Dropped when unreadable: kept as is, the client's item ids would be stored
    if new_id == ids::serverbound::play::SET_CREATIVE_MODE_SLOT.current() {
        return inventory::creative_slot_to_current(raw_payload, version)
            .map(|payload| (new_id, payload));
    }
    if new_id == ids::serverbound::play::CONTAINER_CLICK.current() {
        return inventory::container_click_to_current(raw_payload, version)
            .map(|payload| (new_id, payload));
    }
    let translated_payload = serverbound::play_to_current(new_id, raw_payload, version, rotation)
        .unwrap_or_else(|| raw_payload.to_vec());
    Some((new_id, translated_payload))
}

/// A packet an older client sent before play as the current id and payload; `None` drops it.
#[must_use]
pub fn connection_packet_to_current(
    state: ConnectionState,
    packet_id: i32,
    raw_payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let state = phase(state);
    let new_id = ids::serverbound_to_current(state, packet_id, version)?;
    if shares_current_layouts(version) {
        return Some((new_id, raw_payload.to_vec()));
    }

    let translated_payload = match state {
        ConnectionState::Login if new_id == ids::serverbound::login::HELLO.current() => {
            login::hello_to_current(raw_payload, version)
        }
        ConnectionState::Login if new_id == ids::serverbound::login::KEY.current() => {
            login::key_to_current(raw_payload, version)
        }
        ConnectionState::Config if new_id == ids::serverbound::config::RESOURCE_PACK.current() => {
            resource_pack::response_to_current(raw_payload, version)
        }
        ConnectionState::Config if new_id == ids::serverbound::config::CUSTOM_PAYLOAD.current() => {
            plugin_message::to_current(raw_payload, version)
        }
        _ => None,
    };
    Some((
        new_id,
        translated_payload.unwrap_or_else(|| raw_payload.to_vec()),
    ))
}

/// A transferred client logs in like any other.
const fn phase(state: ConnectionState) -> ConnectionState {
    match state {
        ConnectionState::Transfer => ConnectionState::Login,
        state => state,
    }
}

/// A current packet as the older client's id and payload; `None` drops it. For the packets of a
/// joined player, use [`PlayTranslator`].
#[must_use]
pub fn connection_packet_from_current(
    state: ConnectionState,
    current_id: i32,
    raw_payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let state = phase(state);
    if state == ConnectionState::Play {
        let (id, payload) =
            PlayTranslator::new(version).translate_packet(current_id, raw_payload)?;
        return Some((id, payload.into_owned()));
    }
    let client_id = ids::clientbound_id(state, current_id, version)?;
    if shares_current_layouts(version) {
        return Some((client_id, raw_payload.to_vec()));
    }
    if version < JavaMinecraftVersion::V_1_8
        && current_id == ids::clientbound::login::LOGIN_COMPRESSION.current()
    {
        return None;
    }
    if state == ConnectionState::Config
        && current_id == ids::clientbound::config::REGISTRY_DATA.current()
    {
        let payload = registry::registry_data_from_current(raw_payload, version)?;
        return Some((client_id, payload));
    }
    let payload = connection_payload_from_current(state, current_id, raw_payload, version)
        .unwrap_or_else(|| raw_payload.to_vec());
    Some((client_id, payload))
}

fn connection_payload_from_current(
    state: ConnectionState,
    current_id: i32,
    raw_payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    match state {
        ConnectionState::Login if current_id == ids::clientbound::login::KEY.current() => {
            login::encryption_request_from_current(raw_payload, version)
        }
        ConnectionState::Login
            if current_id == ids::clientbound::login::LOGIN_FINISHED.current() =>
        {
            login::login_success_from_current(raw_payload, version)
        }
        ConnectionState::Config if current_id == ids::clientbound::config::DISCONNECT.current() => {
            chat::component_from_current(raw_payload, version)
        }
        ConnectionState::Config
            if current_id == ids::clientbound::config::RESOURCE_PACK_PUSH.current() =>
        {
            resource_pack::push_from_current(raw_payload, version)
        }
        ConnectionState::Config
            if current_id == ids::clientbound::config::UPDATE_TAGS.current() =>
        {
            tags::update_tags_from_current(raw_payload, version)
        }
        ConnectionState::Config
            if current_id == ids::clientbound::config::CUSTOM_PAYLOAD.current() =>
        {
            plugin_message::from_current(raw_payload, version)
        }
        ConnectionState::Config if current_id == ids::clientbound::config::TRANSFER.current() => {
            transfer::transfer_from_current(raw_payload, version)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::packet::CURRENT_MC_VERSION;

    use super::*;

    const V1_21_11: JavaMinecraftVersion = JavaMinecraftVersion::V_1_21_11;

    #[test]
    fn renamed_packets_use_the_older_row() {
        use ids::{clientbound, serverbound};

        assert_eq!(
            ids::clientbound_id(
                ConnectionState::Play,
                clientbound::play::SET_HELD_SLOT.current(),
                V1_21_11
            ),
            Some(clientbound::play::SET_CARRIED_ITEM.to_id(V1_21_11))
        );
        assert_eq!(
            ids::serverbound_to_current(
                ConnectionState::Play,
                serverbound::play::SWING.to_id(V1_21_11),
                V1_21_11
            ),
            Some(serverbound::play::PUNCH.current())
        );
        let v1_20 = JavaMinecraftVersion::V_1_20;
        assert_eq!(
            ids::clientbound_id(
                ConnectionState::Login,
                clientbound::login::LOGIN_FINISHED.current(),
                v1_20
            ),
            Some(clientbound::login::GAME_PROFILE.to_id(v1_20))
        );
    }

    #[test]
    fn a_world_from_before_keeps_the_own_player_and_the_dimension() {
        let own_id = 7;
        let play = ids::clientbound::play::SET_ENTITY_DATA;
        // A byte without any flags as the first value
        let data = [0, 0, 0, u8::MAX];
        let mut packet = Vec::new();
        for value in [play.current(), own_id] {
            packet.write_var_int(&VarInt(value)).unwrap();
        }
        packet.extend_from_slice(&data);

        let nether = Dimension::THE_NETHER;
        let mut translator = PlayTranslator::in_world(V1_21_11, own_id, nether.clone());
        assert!((translator.for_chunks()).is_some_and(|chunks| chunks.dimension == nether));
        let mut sent = Vec::new();
        translator
            .translate(&packet, |packet| {
                sent.push(packet.to_vec());
                Ok::<_, ()>(())
            })
            .unwrap();
        let id = u8::try_from(play.to_id(V1_21_11)).unwrap();
        assert_eq!(sent, [[&[id, 7], &data[..]].concat()]);
    }

    #[test]
    fn every_removed_entity_reaches_the_client() {
        let play = ids::clientbound::play::REMOVE_ENTITIES;
        let mut packet = Vec::new();
        packet.write_var_int(&VarInt(play.current())).unwrap();
        packet.write_var_int(&VarInt(200)).unwrap();
        for id in 0..200 {
            packet.write_var_int(&VarInt(id)).unwrap();
        }
        let sent = |version| {
            let mut sent = Vec::new();
            PlayTranslator::new(version)
                .translate(&packet, |packet| {
                    let mut packet = packet;
                    assert_eq!(packet.get_var_int().unwrap().0, play.to_id(version));
                    sent.push(packet.to_vec());
                    Ok::<_, ()>(())
                })
                .unwrap();
            sent
        };

        // One entity per packet, without a count
        let v1_17 = sent(JavaMinecraftVersion::V_1_17);
        assert_eq!(v1_17.len(), 200);
        assert_eq!(v1_17[0], [0]);
        assert_eq!(v1_17[199], [0xC8 - 1, 1]);
        // A signed byte as count
        let v1_7 = sent(JavaMinecraftVersion::V_1_7_6);
        let counts: Vec<_> = v1_7.iter().map(|packet| packet[0]).collect();
        assert_eq!(counts, [127, 73]);
        assert_eq!(v1_7[1].len(), 1 + 73 * 4);
        assert!(v1_7[1].ends_with(&[0, 0, 0, 199]));
        assert_eq!(sent(JavaMinecraftVersion::V_1_16_4).len(), 1);
    }

    #[test]
    fn only_new_play_packets_are_missing_for_1_21_11() {
        use ids::clientbound::play;

        let new = [
            play::ADD_ENTITY_MOTION.current(),
            play::ADD_TRANSIENT_BLOCK.current(),
            play::GAME_RULE_VALUES.current(),
            play::LOW_DISK_SPACE_WARNING.current(),
            play::POST_EFFECTS.current(),
            play::SWING_ANIMATION.current(),
        ];
        let current_ids = (0..256).filter(|&id| {
            ids::clientbound_id(ConnectionState::Play, id, CURRENT_MC_VERSION).is_some()
        });
        for current in current_ids {
            let id = ids::clientbound_id(ConnectionState::Play, current, V1_21_11);
            assert_eq!(id.is_none(), new.contains(&current), "{current}");
        }
    }

    #[test]
    fn every_1_21_11_serverbound_play_packet_maps() {
        let mapped =
            |id| ids::serverbound_to_current(ConnectionState::Play, id, V1_21_11).is_some();
        let last = (0..256)
            .rfind(|&id| mapped(id))
            .expect("1.21.11 has play packets");
        assert!((0..=last).all(mapped));
    }
}
