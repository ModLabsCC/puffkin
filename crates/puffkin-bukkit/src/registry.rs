//! The game's registries, tags and static facts.

use std::{borrow::Cow, path::PathBuf};

use puffkin_data::{
    Block, BlockId, BlockState, BlockStateId,
    attributes::Attributes,
    block_state::PistonBehavior,
    damage::DamageType,
    data_component::DataComponent,
    data_component_impl::{
        CompostableImpl, EquippableImpl, FoodImpl, JukeboxPlayableImpl, Operation,
    },
    effect::{MobEffectCategory, StatusEffect},
    entity::EntityType,
    game_event::GameEvent,
    game_rules::{GameRule, GameRuleRegistry, GameRuleValue},
    item::Item,
    item_stack::ItemStack,
    loaded_tags,
    particle::Particle,
    potion::Potion,
    registry::REGISTRY_V_26_4,
    sound::Sound,
    tag::RegistryKey,
};
use puffkin_nbt::{Nbt, deserializer::NbtReadHelperJava, tag::NbtTag};
use serde_json::{Value, json};
use soulshale_abi::{
    BlockState as StateId, Key, Str, block_state,
    data::{
        AttributeInfo, BlockStateInfo, BlockTypeInfo, EntityTypeInfo, ItemTypeInfo,
        block_state_flag, block_type_flag, entity_type_flag, item_type_flag, push_reaction,
    },
    key, status,
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{convert, items, server::GameServer};

pub fn block(kind: Key) -> Result<&'static Block> {
    Block::from_name(convert::short_name(kind)?).ok_or_else(|| Error::not_found("no such block"))
}

pub fn state(id: StateId) -> Result<&'static BlockState> {
    u16::try_from(id)
        .ok()
        .and_then(BlockStateId::new)
        .map(BlockStateId::to_state)
        .ok_or_else(|| Error::not_found("no such block state"))
}

pub fn entity_type(kind: Key) -> Result<&'static EntityType> {
    EntityType::from_name(convert::short_name(kind)?)
        .ok_or_else(|| Error::not_found("no such entity type"))
}

/// A damage type's name. The generated type only knows its number.
pub fn damage_name(damage: DamageType) -> &'static str {
    REGISTRY_V_26_4
        .iter()
        .find(|registry| registry.registry_id == "damage_type")
        .and_then(|registry| {
            registry.entries.iter().find(|entry| {
                DamageType::from_name(entry.name).is_some_and(|other| other.id == damage.id)
            })
        })
        .map_or("generic", |entry| entry.name)
}

pub fn attribute(kind: Key) -> Result<&'static Attributes> {
    let name = api::keys::require(kind)?;
    Attributes::ALL
        .iter()
        .find(|attribute| attribute.name == name)
        .ok_or_else(|| Error::not_found("no such attribute"))
}

pub fn effect(kind: Key) -> Result<&'static StatusEffect> {
    let name = api::keys::require(kind)?;
    StatusEffect::ALL
        .iter()
        .find(|effect| effect.minecraft_name == name)
        .copied()
        .ok_or_else(|| Error::not_found("no such effect"))
}

fn sound_key(sound: Option<Sound>) -> Result<Key> {
    sound.map_or(Ok(key::NONE), |sound| convert::key(sound.to_name()))
}

/// A flag set of the interface from its conditions.
fn flags<const N: usize>(flags: [(u32, bool); N]) -> u32 {
    flags
        .into_iter()
        .filter(|(_, set)| *set)
        .fold(0, |all, (flag, _)| all | flag)
}

/// Vanilla's `Fallable` blocks.
fn falls(name: &str) -> bool {
    name.ends_with("_concrete_powder")
        || name.ends_with("anvil")
        || matches!(
            name,
            "sand"
                | "red_sand"
                | "gravel"
                | "suspicious_sand"
                | "suspicious_gravel"
                | "dragon_egg"
                | "pointed_dripstone"
        )
}

/// Blocks whose Vanilla class declares `useWithoutItem` or `useItemOn`.
fn interactable(name: &str) -> bool {
    const KINDS: [&str; 17] = [
        "_door",
        "_trapdoor",
        "_fence_gate",
        "_fence",
        "_button",
        "_bed",
        "_sign",
        "_shelf",
        "anvil",
        "shulker_box",
        "chest",
        "candle",
        "candle_cake",
        "cauldron",
        "campfire",
        "command_block",
        "golem_statue",
    ];
    KINDS.iter().any(|kind| name.ends_with(kind))
        || name.starts_with("potted_")
        || matches!(
            name,
            "cake"
                | "furnace"
                | "blast_furnace"
                | "smoker"
                | "barrel"
                | "beacon"
                | "bee_nest"
                | "beehive"
                | "bell"
                | "brewing_stand"
                | "cartography_table"
                | "cave_vines"
                | "cave_vines_plant"
                | "chiseled_bookshelf"
                | "comparator"
                | "composter"
                | "crafter"
                | "crafting_table"
                | "daylight_detector"
                | "decorated_pot"
                | "dispenser"
                | "dragon_egg"
                | "dropper"
                | "enchanting_table"
                | "fletching_table"
                | "flower_pot"
                | "grindstone"
                | "hopper"
                | "jigsaw"
                | "jukebox"
                | "lectern"
                | "lever"
                | "light"
                | "loom"
                | "note_block"
                | "nether_brick_fence"
                | "pumpkin"
                | "redstone_ore"
                | "deepslate_redstone_ore"
                | "redstone_wire"
                | "repeater"
                | "respawn_anchor"
                | "smithing_table"
                | "stonecutter"
                | "structure_block"
                | "sweet_berry_bush"
                | "tnt"
                | "vault"
        )
}

/// The entries of a registry the server has as a table, in the order of their ids.
fn built_in(registry: &str) -> Option<Vec<Cow<'static, str>>> {
    let names: Vec<Cow<'static, str>> = match registry {
        "block" => (0..)
            .map_while(BlockId::new)
            .map(|id| id.to_block().name.into())
            .collect(),
        "item" => (0..Item::BUILT_IN_COUNT)
            .filter_map(Item::from_id)
            .map(|item| item.registry_key.into())
            .collect(),
        "entity_type" => {
            let mut kinds = EntityType::ALL.to_vec();
            kinds.sort_unstable_by_key(|kind| kind.id);
            kinds.iter().map(|kind| kind.resource_name.into()).collect()
        }
        "mob_effect" => {
            let mut effects = StatusEffect::ALL.to_vec();
            effects.sort_unstable_by_key(|effect| effect.id);
            effects
                .iter()
                .map(|effect| effect.minecraft_name.into())
                .collect()
        }
        "attribute" => Attributes::ALL
            .iter()
            .map(|attribute| attribute.name.into())
            .collect(),
        "sound_event" => Sound::NAMES.iter().map(|name| (*name).into()).collect(),
        "particle_type" => (0..)
            .map_while(Particle::from_id)
            .map(|particle| particle.to_name().into())
            .collect(),
        "potion" => (0..=u8::MAX)
            .map_while(Potion::from_id)
            .map(|potion| potion.name.into())
            .collect(),
        "data_component_type" => (0..=u8::MAX)
            .map_while(DataComponent::try_from_id)
            .map(|component| component.to_name().into())
            .collect(),
        "game_rule" => GameRule::all()
            .iter()
            .map(|rule| rule.to_string().into())
            .collect(),
        "block_entity_type" => puffkin_data::block_properties::BLOCK_ENTITY_TYPES
            .iter()
            .map(|name| (*name).into())
            .collect(),
        _ => return None,
    };
    Some(names)
}

/// Whether the server added this entry to a registry for itself. Plugins that use Minecraft's own
/// classes only run when both have the same entries.
fn is_puffkins(entry: &str) -> bool {
    entry == "minecraft:raw" || entry.starts_with("puffkin:")
}

/// The static facts the interface documents for entries of the built-in registries.
fn facts(registry: &str, entry: &str) -> Option<Value> {
    let short = entry.strip_prefix("minecraft:").unwrap_or(entry);
    Some(match registry {
        "game_rule" => {
            let rule = GameRule::all()
                .iter()
                .find(|rule| rule.to_string() == short)?;
            match GameRuleRegistry::default().get(rule) {
                GameRuleValue::Bool(value) => json!({"type": "bool", "default": value}),
                GameRuleValue::Int(value) => {
                    let (min, max) = rule.int_bounds().unwrap_or((i32::MIN, i32::MAX));
                    json!({"type": "int", "default": value, "min": min, "max": max})
                }
            }
        }
        "mob_effect" => {
            let effect = StatusEffect::ALL
                .iter()
                .find(|effect| effect.minecraft_name == entry)?;
            let modifiers: Vec<_> = effect
                .attribute_modifiers
                .iter()
                .map(|modifier| {
                    json!({
                        "attribute": modifier.attribute.name,
                        "id": modifier.id,
                        "amount": modifier.base_value,
                        "operation": match modifier.operation {
                            Operation::AddValue => "add_value",
                            Operation::AddMultipliedBase => "add_multiplied_base",
                            Operation::AddMultipliedTotal => "add_multiplied_total",
                        },
                    })
                })
                .collect();
            json!({
                "category": match effect.category {
                    MobEffectCategory::Beneficial => "beneficial",
                    MobEffectCategory::Harmful => "harmful",
                    MobEffectCategory::Neutral => "neutral",
                },
                "color": effect.color,
                "instantaneous": effect.instantaneous,
                "attribute_modifiers": modifiers,
            })
        }
        "game_event" => {
            let event = GameEvent::from_name(entry).or_else(|| GameEvent::from_name(short))?;
            json!({
                "notification_radius": event.notification_radius(),
                "vibration_frequency": event.vibration_frequency(),
            })
        }
        "item" => Item::from_registry_key(short)?
            .crafting_remainder
            .map_or_else(
                || json!({}),
                |left| json!({"crafting_remainder": convert::qualified(left.registry_key)}),
            ),
        "data_component_type" => {
            json!({"persistent": DataComponent::try_from_name(entry)?.is_persistent()})
        }
        "potion" => {
            let effects: Vec<_> = Potion::from_name(short)?
                .effects
                .iter()
                .map(|effect| {
                    json!({
                        "id": effect.effect_type.minecraft_name,
                        "duration": effect.duration,
                        "amplifier": effect.amplifier,
                        "ambient": effect.ambient,
                        "show_particles": effect.show_particles,
                        "show_icon": effect.show_icon,
                    })
                })
                .collect();
            json!({"effects": effects})
        }
        "entity_type" => {
            let attributes: serde_json::Map<_, _> = EntityType::from_name(short)?
                .attributes
                .iter()
                .map(|(attribute, base)| (attribute.name.to_owned(), json!(base)))
                .collect();
            json!({"attributes": attributes})
        }
        _ => return None,
    })
}

fn to_json(tag: &NbtTag) -> Value {
    match tag {
        NbtTag::End => Value::Null,
        NbtTag::Byte(v) => json!(v),
        NbtTag::Short(v) => json!(v),
        NbtTag::Int(v) => json!(v),
        NbtTag::Long(v) => json!(v),
        NbtTag::Float(v) => json!(v),
        NbtTag::Double(v) => json!(v),
        NbtTag::String(v) => json!(v),
        NbtTag::ByteArray(v) => json!(v),
        NbtTag::IntArray(v) => json!(v),
        NbtTag::LongArray(v) => json!(v),
        NbtTag::List(v) => v.iter().map(to_json).collect(),
        NbtTag::Compound(v) => v
            .child_tags
            .iter()
            .map(|(name, tag)| (name.to_string(), to_json(tag)))
            .collect(),
    }
}

impl GameServer {
    fn data_pack_folder(&self) -> PathBuf {
        self.server.basic_config.get_world_path().join("datapacks")
    }
}

impl api::DataGlobal for GameServer {
    fn registry_entries(
        &self,
        _: &Caller<'_>,
        registry: &str,
        out: &mut dyn FnMut(&Str),
    ) -> Result<()> {
        let short = registry.strip_prefix("minecraft:").unwrap_or(registry);
        if let Some(names) = built_in(short) {
            for name in names {
                out(&Str::new(&convert::qualified(&name)));
            }
            return Ok(());
        }
        let entries = self
            .server
            .datapack_manager
            .get_dynamic_registry_entries(registry);
        if entries.is_empty() {
            return Err(Error::not_found("no such registry"));
        }
        for entry in entries {
            let name = convert::qualified(&entry.entry_id);
            if !is_puffkins(&name) {
                out(&Str::new(&name));
            }
        }
        Ok(())
    }

    fn registry_entry(&self, _: &Caller<'_>, registry: &str, entry: &str) -> Result<String> {
        let short = registry.strip_prefix("minecraft:").unwrap_or(registry);
        let entry = convert::qualified(entry);
        if let Some(facts) = facts(short, &entry) {
            return Ok(facts.to_string());
        }
        let data = self
            .server
            .datapack_manager
            .get_dynamic_registry_entries(registry)
            .into_iter()
            .find(|known| convert::qualified(&known.entry_id) == entry)
            .and_then(|known| known.data)
            .ok_or_else(|| Error::not_found("no such registry entry"))?;
        let nbt = Nbt::read_unnamed(&mut NbtReadHelperJava::new(std::io::Cursor::new(&*data)))
            .map_err(|e| Error::invalid(e.to_string()))?;
        Ok(to_json(&NbtTag::Compound(nbt.root_tag)).to_string())
    }

    fn registry_tags(
        &self,
        _: &Caller<'_>,
        registry: &str,
        out: &mut dyn FnMut(&Str),
    ) -> Result<()> {
        let registry = registry.strip_prefix("minecraft:").unwrap_or(registry);
        let registry = RegistryKey::from_string(registry)
            .ok_or_else(|| Error::not_found("no such registry"))?;
        for (name, _) in loaded_tags::snapshot().all(registry) {
            out(&Str::new(name));
        }
        Ok(())
    }

    fn data_pack_dir(&self, _: &Caller<'_>) -> Result<String> {
        let folder = std::path::absolute(self.data_pack_folder())
            .map_err(|e| Error::new(status::ERROR, e.to_string()))?;
        Ok(folder.to_string_lossy().into_owned())
    }

    fn data_packs(&self, _: &Caller<'_>, out: &mut dyn FnMut(&Str)) -> Result<()> {
        out(&Str::new("vanilla"));
        // The server skips a selected pack that is gone, Mojang's loader refuses it.
        let folder = self.data_pack_folder();
        for pack in &self.server.level_info.load().data_packs.enabled {
            if let Some(file) = pack.strip_prefix("file/")
                && folder.join(file).exists()
            {
                out(&Str::new(pack));
            }
        }
        Ok(())
    }

    fn tag_entries(
        &self,
        _: &Caller<'_>,
        registry: &str,
        tag: &str,
        out: &mut dyn FnMut(&Str),
    ) -> Result<()> {
        let registry = registry.strip_prefix("minecraft:").unwrap_or(registry);
        let entries = RegistryKey::from_string(registry)
            .and_then(|registry| loaded_tags::values(registry, tag))
            .ok_or_else(|| Error::not_found("no such tag"))?;
        for entry in entries.iter() {
            out(&Str::new(&convert::qualified(entry)));
        }
        Ok(())
    }

    fn block_type(&self, _: &Caller<'_>, kind: Key) -> Result<BlockTypeInfo> {
        let block = block(kind)?;
        let state = block.default_state;
        let first = block.states.first().unwrap_or(state);
        Ok(BlockTypeInfo {
            size: convert::size_of::<BlockTypeInfo>(),
            default_state: state.id.as_u16().into(),
            state_count: convert::count(block.states.len()),
            flags: flags([
                (block_type_flag::AIR, state.is_air()),
                (block_type_flag::SOLID, state.is_solid()),
                (block_type_flag::OCCLUDING, state.is_solid_block()),
                (block_type_flag::FLAMMABLE, state.burnable()),
                (
                    block_type_flag::BURNABLE,
                    block
                        .flammable
                        .as_ref()
                        .is_some_and(|f| f.spread_chance > 0),
                ),
                (block_type_flag::GRAVITY, falls(block.name)),
                (block_type_flag::BLOCK_ENTITY, block.has_block_entity()),
                (block_type_flag::REPLACEABLE, state.replaceable()),
                (block_type_flag::LIQUID, state.is_liquid()),
                (block_type_flag::ITEM, block.item_id != 0),
                (
                    block_type_flag::COLLISION,
                    block.states.iter().any(|s| !s.collision_shapes.is_empty()),
                ),
                (block_type_flag::INTERACTABLE, interactable(block.name)),
            ]),
            hardness: block.hardness,
            blast_resistance: block.blast_resistance,
            friction: block.slipperiness,
            speed_factor: block.velocity_multiplier,
            jump_factor: block.jump_velocity_multiplier,
            first_state: first.id.as_u16().into(),
        })
    }

    fn item_type(&self, _: &Caller<'_>, kind: Key) -> Result<ItemTypeInfo> {
        let item = items::item(kind)?;
        let stack = ItemStack::new(1, item);
        Ok(ItemTypeInfo {
            size: convert::size_of::<ItemTypeInfo>(),
            max_stack_size: stack.get_max_stack_size().into(),
            max_damage: stack
                .get_max_damage()
                .and_then(|damage| u32::try_from(damage).ok())
                .unwrap_or(0),
            block_state: Block::from_item_id(item.id).map_or(block_state::NONE, |block| {
                block.default_state.id.as_u16().into()
            }),
            flags: flags([
                (
                    item_type_flag::EDIBLE,
                    stack.get_data_component::<FoodImpl>().is_some(),
                ),
                (
                    item_type_flag::RECORD,
                    stack.get_data_component::<JukeboxPlayableImpl>().is_some(),
                ),
                (
                    item_type_flag::COMPOSTABLE,
                    stack.get_data_component::<CompostableImpl>().is_some(),
                ),
            ]),
            rarity: stack.get_rarity() as u32,
            equip_slot: stack
                .get_data_component::<EquippableImpl>()
                .and_then(|equippable| u32::try_from(equippable.slot.discriminant()).ok())
                .unwrap_or(u32::MAX),
        })
    }

    fn block_state_info(&self, _: &Caller<'_>, id: StateId) -> Result<BlockStateInfo> {
        let state = state(id)?;
        let block = state.id.to_block();
        let sounds = state.get_sound_type();
        Ok(BlockStateInfo {
            size: convert::size_of::<BlockStateInfo>(),
            flags: flags([
                (block_state_flag::RANDOM_TICKS, state.has_random_ticks()),
                (block_state_flag::REQUIRES_TOOL, state.tool_required()),
                (block_state_flag::OCCLUDING, state.can_occlude()),
                (
                    block_state_flag::SIGNAL_SOURCE,
                    self.server.block_registry.is_signal_source(block, state),
                ),
                (
                    block_state_flag::ANALOG_OUTPUT,
                    state.has_analog_output_signal(),
                ),
                (block_state_flag::REDSTONE_CONDUCTOR, state.is_solid_block()),
            ]),
            light_emission: state.luminance.into(),
            map_color: block.map_color.into(),
            push_reaction: match block.piston_behavior {
                PistonBehavior::Normal | PistonBehavior::Ignore => push_reaction::NORMAL,
                PistonBehavior::Destroy => push_reaction::DESTROY,
                PistonBehavior::Block => push_reaction::BLOCK,
                PistonBehavior::PushOnly => push_reaction::PUSH_ONLY,
            },
            destroy_speed: block.hardness,
            sound_volume: sounds.volume,
            sound_pitch: sounds.pitch,
            break_sound: sound_key(sounds.break_sound)?,
            step_sound: sound_key(sounds.step_sound)?,
            place_sound: sound_key(sounds.place_sound)?,
            hit_sound: sound_key(sounds.hit_sound)?,
            fall_sound: sound_key(sounds.fall_sound)?,
        })
    }

    fn entity_type(&self, _: &Caller<'_>, kind: Key) -> Result<EntityTypeInfo> {
        let kind = entity_type(kind)?;
        let [width, height] = kind.dimension;
        Ok(EntityTypeInfo {
            size: convert::size_of::<EntityTypeInfo>(),
            category: convert::count(kind.category.id),
            flags: flags([
                (entity_type_flag::FIRE_IMMUNE, kind.fire_immune),
                (entity_type_flag::SUMMONABLE, kind.summonable),
                (entity_type_flag::SPAWNS_FAR, kind.can_spawn_far_from_player),
            ]),
            width,
            height,
            eye_height: kind.eye_height,
        })
    }

    fn attribute(&self, _: &Caller<'_>, kind: Key) -> Result<AttributeInfo> {
        let attribute = attribute(kind)?;
        Ok(AttributeInfo {
            size: convert::size_of::<AttributeInfo>(),
            syncable: attribute.client_syncable.into(),
            default_value: attribute.default_value,
            min: attribute.min_value,
            max: attribute.max_value,
        })
    }
}
