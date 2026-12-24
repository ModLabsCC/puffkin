//! Item component payloads between 26.4's layout and the client's, for clients since 1.20.5.

use std::{mem, ops::Range};

use puffkin_data::{
    block_properties::BLOCK_ENTITY_TYPES, data_component::DataComponent, entity::EntityType,
    item::Item, map_decoration::MapDecorationType, packet::CURRENT_MC_VERSION,
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::{
    IdOr, VarInt,
    codec::data_component::deserialize,
    ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;
use uuid::{Uuid, uuid};

use super::ids::{Registry, position};
use crate::legacy::text;
use crate::translate::{
    inventory::nested_item_to_current,
    nbt::split_network_nbt,
    sound::{SILENT, read_sound, silent, write_sound},
};

use JavaMinecraftVersion as V;

/// Show-in-tooltip flags moved from the components to the tooltip display.
const TOOLTIP_DISPLAY: V = V::V_1_21_5;
/// Entity and block entity data got a type id. Before, the type was the NBT's `id`.
const TYPED_DATA: V = V::V_1_21_9;
/// Components lost their `EitherHolder`, and holder sets replaced tags.
const HOLDERS: V = V::V_26_1;

/// Seconds to eat something, vanilla's default.
const EAT_SECONDS: f32 = 1.6;
/// Slot group id of saddles, new in 1.21.5.
const SADDLE_SLOT: i32 = 10;
/// Display ids of attribute modifiers.
const HIDDEN_MODIFIER: i32 = 1;
const OVERRIDDEN_MODIFIER: i32 = 2;

/// Modifiers 1.20.5 recognizes by their UUID, `Item.BASE_ATTACK_DAMAGE_UUID` and
/// `Item.BASE_ATTACK_SPEED_UUID`.
const MODIFIER_UUIDS: [(&str, Uuid); 2] = [
    (
        "minecraft:base_attack_damage",
        uuid!("cb3f55d3-645c-4f38-a497-9c13a33db5cf"),
    ),
    (
        "minecraft:base_attack_speed",
        uuid!("fa233e1c-4180-4865-b01b-bcce9785aca3"),
    ),
];

/// Components `hide_additional_tooltip` hid, as `ViaVersion` maps them.
const HIDE_ADDITIONAL: [DataComponent; 17] = [
    DataComponent::BannerPatterns,
    DataComponent::Bees,
    DataComponent::BlockEntityData,
    DataComponent::BlockState,
    DataComponent::BundleContents,
    DataComponent::ChargedProjectiles,
    DataComponent::Container,
    DataComponent::ContainerLoot,
    DataComponent::FireworkExplosion,
    DataComponent::Fireworks,
    DataComponent::Instrument,
    DataComponent::MapId,
    DataComponent::PaintingVariant,
    DataComponent::PotDecorations,
    DataComponent::PotionContents,
    DataComponent::TropicalFishPattern,
    DataComponent::WrittenBookContent,
];

/// The tooltip display of a stack, which before 1.21.5 is spread over its components.
#[derive(Default)]
pub struct Tooltip {
    pub hide: bool,
    pub hidden: Vec<DataComponent>,
}

impl Tooltip {
    fn hide_component(&mut self, id: DataComponent) {
        if !self.hidden.contains(&id) {
            self.hidden.push(id);
        }
    }

    pub fn hide_additional(&mut self) {
        for id in HIDE_ADDITIONAL {
            self.hide_component(id);
        }
    }

    pub fn hides_additional(&self) -> bool {
        self.hidden.iter().any(|id| HIDE_ADDITIONAL.contains(id))
    }
}

/// Ids of the components `hide_tooltip` and `hide_additional_tooltip`, gone since 1.21.5.
pub fn hide_tooltip_ids(version: V) -> Option<(i32, i32)> {
    if version < V::V_1_21_2 {
        Some((15, 14))
    } else if version < TOOLTIP_DISPLAY {
        Some((16, 15))
    } else {
        None
    }
}

/// The UUID 1.20.5 has for an attribute modifier.
fn modifier_uuid(id: &str) -> Uuid {
    MODIFIER_UUIDS
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, uuid)| *uuid)
        .or_else(|| Uuid::parse_str(id.strip_prefix("minecraft:").unwrap_or(id)).ok())
        // As core does for the attributes of entities
        .unwrap_or_else(|| Uuid::new_v3(&Uuid::NAMESPACE_OID, id.as_bytes()))
}

/// Rewrites the payload of `id` read off `read`. One of the versions is 26.4. The inner `None`
/// leaves the component out, as the other version cannot hold it; the outer one means that the
/// payload is unreadable.
///
/// Components with items in them only work towards 26.4, `write_items` writes them for clients.
/// `depth` counts the stacks around the one with the component.
pub fn convert(
    id: DataComponent,
    read: &mut &[u8],
    from: V,
    to: V,
    tooltip: &mut Tooltip,
    depth: u8,
) -> Option<Option<Vec<u8>>> {
    let mut converter = Converter {
        read,
        out: Vec::new(),
        from,
        to,
        lost: false,
        tooltip,
        depth,
    };
    converter.component(id)?;
    Some((!converter.lost).then_some(converter.out))
}

struct Converter<'a, 'b> {
    read: &'a mut &'b [u8],
    out: Vec<u8>,
    from: V,
    to: V,
    /// Something the other version cannot hold was read. Reading goes on, as before 1.21.5
    /// nothing else tells where a component ends. [`Self::list`] leaves out just the entry.
    lost: bool,
    tooltip: &'a mut Tooltip,
    /// How many stacks this one is inside of.
    depth: u8,
}

impl Converter<'_, '_> {
    fn to_client(&self) -> bool {
        self.from >= CURRENT_MC_VERSION
    }

    /// The version that is not 26.4.
    fn client(&self) -> V {
        self.from.min(self.to)
    }

    fn read_var_int(&mut self) -> Option<i32> {
        Some(self.read.get_var_int().ok()?.0)
    }

    fn write_var_int(&mut self, value: i32) -> Option<()> {
        self.out.write_var_int(&VarInt(value)).ok()
    }

    fn var_int(&mut self) -> Option<i32> {
        let value = self.read_var_int()?;
        self.write_var_int(value)?;
        Some(value)
    }

    /// Bytes that are the same for both.
    fn bytes(&mut self, count: usize) -> Option<()> {
        let (bytes, rest) = self.read.split_at_checked(count)?;
        self.out.extend_from_slice(bytes);
        *self.read = rest;
        Some(())
    }

    fn float(&mut self) -> Option<()> {
        self.bytes(size_of::<f32>())
    }

    fn bool(&mut self) -> Option<bool> {
        let value = self.read.get_bool().ok()?;
        self.out.write_bool(value).ok()?;
        Some(value)
    }

    fn string(&mut self) -> Option<()> {
        self.out
            .write_string(self.read.get_str_borrowed().ok()?)
            .ok()
    }

    fn nbt(&mut self) -> Option<()> {
        self.out.extend_from_slice(split_network_nbt(self.read)?);
        Some(())
    }

    fn read_compound(&mut self) -> Option<NbtCompound> {
        let nbt = self.read.get_nbt_with_version(&CURRENT_MC_VERSION).ok()??;
        nbt.extract_compound().cloned()
    }

    fn write_nbt(&mut self, nbt: &NbtTag) -> Option<()> {
        self.out
            .write_nbt_with_version(Some(nbt), &CURRENT_MC_VERSION)
            .ok()
    }

    /// A text component.
    fn text(&mut self) -> Option<()> {
        if !self.to_client() {
            return self.nbt();
        }
        let mut nbt = self.read.get_nbt_with_version(&CURRENT_MC_VERSION).ok()??;
        text::downgrade(&mut nbt, self.to);
        self.write_nbt(&nbt)
    }

    fn option(&mut self, inner: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        if self.bool()? { inner(self) } else { Some(()) }
    }

    /// A field added in `since`, `missing` when the client does not send it.
    fn since_bool(&mut self, since: V, missing: bool) -> Option<()> {
        let value = if self.from >= since {
            self.read.get_bool().ok()?
        } else {
            missing
        };
        if self.to >= since {
            self.out.write_bool(value).ok()?;
        }
        Some(())
    }

    /// Reads without keeping anything.
    fn skip(&mut self, inner: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        let (len, lost) = (self.out.len(), self.lost);
        inner(self)?;
        self.out.truncate(len);
        self.lost = lost;
        Some(())
    }

    /// A list without the entries the other version cannot hold.
    fn list(&mut self, mut entry: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        let count = self.read_var_int()?;
        let before = mem::take(&mut self.out);
        let lost = mem::take(&mut self.lost);
        let mut kept = 0;
        for _ in 0..count {
            let start = self.out.len();
            entry(self)?;
            if mem::take(&mut self.lost) {
                self.out.truncate(start);
            } else {
                kept += 1;
            }
        }
        self.lost = lost;
        let entries = mem::replace(&mut self.out, before);
        self.write_var_int(kept)?;
        self.out.extend(entries);
        Some(())
    }

    /// Writes an id of the version read as the other's.
    fn write_id(&mut self, registry: Registry, id: i32, offset: i32) -> Option<()> {
        let id = u32::try_from(id).ok()?;
        if let Some(id) = registry.convert(id, self.from, self.to) {
            self.write_var_int(id as i32 + offset)
        } else {
            self.lost = true;
            Some(())
        }
    }

    fn id(&mut self, registry: Registry) -> Option<()> {
        let id = self.read_var_int()?;
        self.write_id(registry, id, 0)
    }

    /// An entry of a synced registry by id. The ids are `offset` higher where 0 marks an entry
    /// sent in full, which neither side does here. Versions of `either` can send a name instead.
    fn synced(&mut self, name: &'static str, offset: i32, either: Range<V>) -> Option<()> {
        let id = if either.contains(&self.from) && !self.read.get_bool().ok()? {
            let entry = self.read.get_str_borrowed().ok()?;
            position(name, entry, self.from).map(|id| id as i32)
        } else {
            let id = self.read_var_int()?.checked_sub(offset)?;
            Some(id)
        };
        if either.contains(&self.to) {
            self.out.write_bool(true).ok()?;
        }
        if let Some(id) = id {
            self.write_id(Registry::Synced(name), id, offset)
        } else {
            self.lost = true;
            Some(())
        }
    }

    /// A tag, or the ids the client has. An id of the client can stand for several, which would
    /// change the set.
    fn holder_set(&mut self, registry: Registry) -> Option<()> {
        let len = self.read_var_int()?;
        if len == 0 {
            self.write_var_int(0)?;
            return self.string();
        }
        let mut ids = Vec::new();
        for _ in 1..len {
            let id = u32::try_from(self.read_var_int()?).ok()?;
            let id = registry.convert(id, self.from, self.to);
            self.lost |= id.is_none() && !self.to_client();
            ids.extend(id);
        }
        self.write_var_int(ids.len() as i32 + 1)?;
        ids.into_iter()
            .try_for_each(|id| self.write_var_int(id as i32))
    }

    /// A holder set that was just the name of a tag before 26.1.
    fn former_tag(&mut self, registry: Registry) -> Option<()> {
        if self.client() >= HOLDERS {
            return self.holder_set(registry);
        }
        if !self.to_client() {
            self.write_var_int(0)?;
            return self.string();
        }
        if self.read.starts_with(&[0]) {
            self.read_var_int()?;
            return self.string();
        }
        self.lost = true;
        self.holder_set(registry)
    }

    fn sound(&mut self) -> Option<()> {
        match read_sound(self.read)? {
            IdOr::Id(id) => self.write_id(Registry::Sound, i32::from(id), 1),
            sound @ IdOr::Value(_) => write_sound(&sound, &mut self.out),
        }
    }

    /// A sound that is optional since 26.4 and before a silent one.
    fn newly_optional_sound(&mut self) -> Option<()> {
        if self.client() >= CURRENT_MC_VERSION {
            return self.option(Self::sound);
        }
        if !self.to_client() {
            let start = *self.read;
            if matches!(read_sound(self.read)?, IdOr::Value(sound) if sound.sound_name == SILENT) {
                return self.out.write_bool(false).ok();
            }
            *self.read = start;
            let (len, lost) = (self.out.len(), mem::take(&mut self.lost));
            self.out.write_bool(true).ok()?;
            self.sound()?;
            if mem::replace(&mut self.lost, lost) {
                self.out.truncate(len);
                self.out.write_bool(false).ok()?;
            }
            return Some(());
        }
        let lost = mem::take(&mut self.lost);
        let present = self.read.get_bool().ok()?;
        if present {
            self.sound()?;
        }
        if mem::replace(&mut self.lost, lost) || !present {
            write_sound(&silent(), &mut self.out)?;
        }
        Some(())
    }

    /// A sound the other version may lack.
    fn optional_sound(&mut self) -> Option<()> {
        let len = self.out.len();
        let lost = mem::take(&mut self.lost);
        self.option(Self::sound)?;
        if mem::replace(&mut self.lost, lost) {
            self.out.truncate(len);
            self.out.write_bool(false).ok()?;
        }
        Some(())
    }

    /// The show-in-tooltip flag at the end of `id` before 1.21.5.
    fn show_in_tooltip(&mut self, id: DataComponent) -> Option<()> {
        if self.from < TOOLTIP_DISPLAY && !self.read.get_bool().ok()? {
            self.tooltip.hide_component(id);
        }
        if self.to < TOOLTIP_DISPLAY {
            let shown = !self.tooltip.hidden.contains(&id);
            self.out.write_bool(shown).ok()?;
        }
        Some(())
    }

    fn enchantments(&mut self) -> Option<()> {
        self.list(|this| {
            this.id(Registry::Enchantment)?;
            this.var_int()?; // level
            Some(())
        })
    }

    /// Amplifier, duration, three flags and, after a flag, the same of an effect hidden behind
    /// this one.
    fn effect_details(&mut self) -> Option<()> {
        loop {
            self.var_int()?;
            self.var_int()?;
            self.bytes(3)?;
            if !self.bool()? {
                return Some(());
            }
        }
    }

    fn effects(&mut self) -> Option<()> {
        self.list(|this| {
            this.id(Registry::Effect)?;
            this.effect_details()
        })
    }

    /// What consuming or being saved by an item does.
    fn consume_effects(&mut self) -> Option<()> {
        self.list(|this| match this.var_int()? {
            0 => {
                this.effects()?;
                this.float() // probability
            }
            1 => this.holder_set(Registry::Effect),
            2 => Some(()), // clear all effects
            3 => {
                this.float()?; // diameter
                this.since_bool(V::V_26_3, true) // directional particles
            }
            4 => this.sound(),
            _ => None,
        })
    }

    /// Lines of a sign and what a filtering client shows instead of them.
    fn sign_text(&mut self) -> Option<()> {
        let lines = |this: &mut Self| (0..4).try_for_each(|_| this.text());
        lines(self)?;
        self.option(lines)?;
        self.var_int()?; // color
        self.bool()?; // glowing
        Some(())
    }

    fn block_predicates(&mut self) -> Option<()> {
        self.list(|this| {
            this.option(|this| this.holder_set(Registry::Block))?;
            this.option(|this| {
                this.list(|this| {
                    this.string()?;
                    if this.bool()? {
                        return this.string();
                    }
                    this.option(Self::string)?; // lowest and highest value
                    this.option(Self::string)
                })
            })?;
            this.option(Self::nbt)?;
            // Exact and partial components: core writes and keeps none
            if this.from >= TOOLTIP_DISPLAY
                && !(this.read_var_int()? == 0 && this.read_var_int()? == 0)
            {
                return None;
            }
            if this.to >= TOOLTIP_DISPLAY {
                this.write_var_int(0)?;
                this.write_var_int(0)?;
            }
            Some(())
        })
    }

    fn attribute_modifiers(&mut self) -> Option<()> {
        self.list(|this| {
            this.id(Registry::Attribute)?;
            this.modifier_id()?;
            this.bytes(size_of::<f64>())?; // amount
            this.var_int()?; // operation
            let slot = this.var_int()?;
            if slot == SADDLE_SLOT && this.to < TOOLTIP_DISPLAY {
                this.lost = true;
            }
            let displays = V::V_1_21_6;
            let display = if this.from >= displays {
                this.read_var_int()?
            } else {
                0
            };
            if this.to >= displays {
                this.write_var_int(display)?;
            } else if display == HIDDEN_MODIFIER {
                this.lost = true;
            }
            if display == OVERRIDDEN_MODIFIER {
                if this.to >= displays {
                    this.text()?;
                } else {
                    this.skip(Self::text)?;
                }
            }
            Some(())
        })
    }

    /// The id of an attribute modifier, a UUID and a name before 1.21.
    fn modifier_id(&mut self) -> Option<()> {
        if self.client() >= V::V_1_21 {
            return self.string();
        }
        if self.to_client() {
            let id = self.read.get_str_borrowed().ok()?;
            self.out.write_uuid(&modifier_uuid(id)).ok()?;
            return self.out.write_string(id).ok();
        }
        let uuid = self.read.get_uuid().ok()?;
        let name = self.read.get_str_borrowed().ok()?;
        if let Some((name, _)) = MODIFIER_UUIDS.iter().find(|(_, known)| *known == uuid) {
            return self.out.write_string(name).ok();
        }
        // What the server sent comes back as it was, the rest like in vanilla's datafixer
        if modifier_uuid(name) == uuid {
            return self.out.write_string(name).ok();
        }
        self.out.write_string(&format!("minecraft:{uuid}")).ok()
    }

    fn food(&mut self) -> Option<()> {
        let consumables = V::V_1_21_2;
        self.var_int()?; // nutrition
        self.float()?; // saturation
        self.bool()?; // can always eat
        if self.from < consumables {
            let client = self.from;
            self.skip(|this| {
                this.float()?;
                if client >= V::V_1_21 && this.bool()? {
                    // What remains after eating
                    nested_item_to_current(this.read, client, this.depth, &mut this.out)?;
                }
                this.list(|this| {
                    this.id(Registry::Effect)?;
                    this.effect_details()?;
                    this.float() // probability
                })
            })?;
        }
        if self.to < consumables {
            self.out.write_f32_be(EAT_SECONDS).ok()?;
            if self.to >= V::V_1_21 {
                self.out.write_bool(false).ok()?;
            }
            self.write_var_int(0)?;
        }
        Some(())
    }

    fn equippable(&mut self) -> Option<()> {
        self.var_int()?; // slot
        self.newly_optional_sound()?;
        self.option(Self::string)?; // asset
        self.option(Self::string)?; // camera overlay
        self.option(|this| this.holder_set(Registry::Entity))?;
        self.bytes(3)?; // dispensable, swappable, damage on hurt
        self.since_bool(V::V_1_21_5, false)?; // equip on interact
        let shearing = V::V_1_21_6;
        self.since_bool(shearing, false)?;
        if self.client() >= shearing {
            self.newly_optional_sound()
        } else if self.to_client() {
            self.skip(|this| this.option(Self::sound))
        } else {
            self.out.write_bool(false).ok()
        }
    }

    fn blocks_attacks(&mut self) -> Option<()> {
        self.float()?; // delay
        self.float()?; // cooldown scale
        self.list(|this| {
            this.float()?; // angle
            this.option(|this| this.holder_set(Registry::Synced("damage_type")))?;
            this.float()?; // base
            this.float() // factor
        })?;
        for _ in 0..3 {
            self.float()?; // threshold, base and factor of the item's damage
        }
        let len = self.out.len();
        let lost = mem::take(&mut self.lost);
        self.option(|this| this.former_tag(Registry::Synced("damage_type")))?;
        if mem::replace(&mut self.lost, lost) {
            self.out.truncate(len);
            self.out.write_bool(false).ok()?;
        }
        self.optional_sound()?;
        self.optional_sound()
    }

    fn kinetic_weapon(&mut self) -> Option<()> {
        self.var_int()?; // cooldown
        self.var_int()?; // delay
        for _ in 0..3 {
            // When it dismounts, knocks back and damages
            self.option(|this| {
                this.var_int()?;
                this.float()?;
                this.float()
            })?;
        }
        self.float()?; // forward movement
        self.float()?; // damage multiplier
        self.optional_sound()?;
        self.optional_sound()
    }

    /// NBT of an entity or block entity with its type.
    fn typed_data(&mut self, registry: Registry) -> Option<()> {
        if self.client() >= TYPED_DATA {
            self.id(registry)?;
            return self.nbt();
        }
        let is_entity = matches!(registry, Registry::Entity);
        if self.to_client() {
            let id = usize::try_from(self.read_var_int()?).ok()?;
            let name = if is_entity {
                EntityType::from_raw(u16::try_from(id).ok()?)?.resource_name
            } else {
                BLOCK_ENTITY_TYPES.get(id)?
            };
            let mut nbt = self.read_compound()?;
            nbt.put_string("id", format!("minecraft:{name}"));
            return self.write_nbt(&NbtTag::Compound(nbt));
        }
        let mut nbt = self.read_compound()?;
        let name = nbt.get_string("id").unwrap_or_default();
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let id = if is_entity {
            EntityType::from_name(name).map(|entity| i32::from(entity.id))
        } else {
            let mut types = BLOCK_ENTITY_TYPES.iter();
            types.position(|entry| *entry == name).map(|id| id as i32)
        };
        let Some(id) = id else {
            self.lost = true;
            return Some(());
        };
        nbt.child_tags.remove("id");
        self.write_var_int(id)?;
        self.write_nbt(&NbtTag::Compound(nbt))
    }

    /// A player, whose skin parts only exist since 1.21.9.
    fn profile(&mut self) -> Option<()> {
        let patches = TYPED_DATA;
        // A complete profile has an id and a name, else each one is optional
        let complete = self.from >= patches && self.read.get_bool().ok()?;
        if self.to >= patches {
            self.out.write_bool(complete).ok()?;
        }
        if complete {
            let id = self.read.get_uuid().ok()?;
            let name = self.read.get_str_borrowed().ok()?;
            if self.to >= patches {
                self.out.write_uuid(&id).ok()?;
                self.out.write_string(name).ok()?;
            } else {
                self.out.write_bool(true).ok()?;
                self.out.write_string(name).ok()?;
                self.out.write_bool(true).ok()?;
                self.out.write_uuid(&id).ok()?;
            }
        } else {
            self.option(Self::string)?;
            self.option(|this| this.bytes(size_of::<Uuid>()))?;
        }
        self.list(|this| {
            this.string()?;
            this.string()?;
            this.option(Self::string) // signature
        })?;
        let skin = |this: &mut Self| {
            for _ in 0..3 {
                this.option(Self::string)?; // texture, cape, elytra
            }
            this.option(|this| this.bool().map(|_| ())) // slim
        };
        if self.client() >= patches {
            skin(self)
        } else if self.to_client() {
            self.skip(skin)
        } else {
            (0..4).try_for_each(|_| self.out.write_bool(false).ok())
        }
    }

    fn potion_contents(&mut self) -> Option<()> {
        let len = self.out.len();
        let lost = mem::take(&mut self.lost);
        self.option(|this| this.id(Registry::Potion))?;
        if mem::replace(&mut self.lost, lost) {
            self.out.truncate(len);
            self.out.write_bool(false).ok()?;
        }
        self.option(|this| this.bytes(size_of::<i32>()))?; // color
        self.effects()?;
        let names = V::V_1_21_2;
        if self.client() >= names {
            self.option(Self::string)
        } else if self.to_client() {
            self.skip(|this| this.option(Self::string))
        } else {
            self.out.write_bool(false).ok()
        }
    }

    /// Maps fail to load with a marker the client does not know.
    fn map_decorations(&mut self) -> Option<()> {
        if self.client() >= V::V_26_3 || !self.to_client() {
            return self.nbt();
        }
        let mut nbt = self.read_compound()?;
        nbt.child_tags.retain(|_, marker| {
            let kind = marker.extract_compound().and_then(|marker| {
                let name = marker.get_string("type")?;
                MapDecorationType::from_name(name.strip_prefix("minecraft:").unwrap_or(name))
            });
            kind.is_some_and(|kind| kind.id <= MapDecorationType::TRIAL_CHAMBERS.id)
        });
        self.write_nbt(&NbtTag::Compound(nbt))
    }

    /// The first float is what was the only value before 1.21.4, as `ViaBackwards` maps it.
    fn custom_model_data(&mut self) -> Option<()> {
        if self.client() >= V::V_1_21_4 {
            return self.copy(DataComponent::CustomModelData);
        }
        if !self.to_client() {
            let value = self.read_var_int()?;
            self.write_var_int(1)?;
            self.out.write_f32_be(value as f32).ok()?;
            // No flags, strings and colors
            return (0..3).try_for_each(|_| self.write_var_int(0));
        }
        if self.read_var_int()? == 0 {
            self.lost = true;
            return Some(());
        }
        let first = self.read.get_f32_be().ok()?;
        self.write_var_int(first as i32)
    }

    fn tooltip_display(&mut self) -> Option<()> {
        self.since_bool(CURRENT_MC_VERSION, true)?; // split lines
        self.bool()?; // hide the tooltip
        self.list(|this| this.id(Registry::Component))
    }

    /// The items inside a component of the client.
    fn items(&mut self, id: DataComponent) -> Option<()> {
        if self.to_client() {
            return None;
        }
        let client = self.from;
        let item =
            |this: &mut Self| nested_item_to_current(this.read, client, this.depth, &mut this.out);
        match id {
            DataComponent::Container if client < V::V_26_1 => self.list(|this| {
                // Empty slots are a 0 count, left unread for a stack
                let present = !this.read.starts_with(&[0]);
                this.out.write_bool(present).ok()?;
                if present {
                    item(this)
                } else {
                    this.read_var_int().map(|_| ())
                }
            }),
            DataComponent::Container => self.list(|this| this.option(item)),
            DataComponent::PotDecorations if client < V::V_26_3 => {
                // Item ids of the sides, bricks where one is missing as in vanilla's datafixer
                let mut sides = [u32::from(Item::BRICK.id); 4];
                for side in 0..self.read_var_int()? {
                    let id = u32::try_from(self.read_var_int()?).ok()?;
                    let side = sides.get_mut(usize::try_from(side).ok()?)?;
                    *side = Registry::Item
                        .convert(id, self.from, self.to)
                        .unwrap_or(*side);
                }
                sides.into_iter().try_for_each(|id| {
                    self.out.write_bool(true).ok()?;
                    self.write_var_int(id as i32)?;
                    // One, without components
                    [1, 0, 0]
                        .into_iter()
                        .try_for_each(|value| self.write_var_int(value))
                })
            }
            DataComponent::PotDecorations => (0..4).try_for_each(|_| self.option(item)),
            DataComponent::BundleContents | DataComponent::ChargedProjectiles => self.list(item),
            _ => item(self),
        }
    }

    /// A payload that is the same for both.
    fn copy(&mut self, id: DataComponent) -> Option<()> {
        let start = *self.read;
        if self.to_client() {
            *self.read = &[];
        } else {
            deserialize(id, self.read).ok()?;
        }
        self.out
            .extend_from_slice(&start[..start.len() - self.read.len()]);
        Some(())
    }

    #[expect(clippy::too_many_lines, reason = "One arm for each component")]
    fn component(&mut self, id: DataComponent) -> Option<()> {
        use DataComponent as C;

        let never = HOLDERS..HOLDERS;
        let mut variant = |registry| self.synced(registry, 0, never.clone());
        match id {
            C::WolfVariant => variant("wolf_variant"),
            C::WolfSoundVariant => variant("wolf_sound_variant"),
            C::PigVariant => variant("pig_variant"),
            C::PigSoundVariant => variant("pig_sound_variant"),
            C::CowVariant => variant("cow_variant"),
            C::CowSoundVariant => variant("cow_sound_variant"),
            C::ChickenSoundVariant => variant("chicken_sound_variant"),
            C::FrogVariant => variant("frog_variant"),
            C::CatVariant => variant("cat_variant"),
            C::CatSoundVariant => variant("cat_sound_variant"),
            C::ProvidesPotteryPattern => variant("decorated_pot_pattern"),
            C::BlockTransformer => variant("block_transformer"),
            C::ChickenVariant => self.synced("chicken_variant", 0, V::V_1_21_5..HOLDERS),
            C::ZombieNautilusVariant => {
                self.synced("zombie_nautilus_variant", 0, V::V_1_21_11..HOLDERS)
            }
            C::DamageType => self.synced("damage_type", 0, V::V_1_21_11..HOLDERS),
            C::PaintingVariant => self.synced("painting_variant", 1, never),
            C::Instrument => self.synced("instrument", 1, V::V_1_21_5..HOLDERS),
            C::ProvidesTrimMaterial => self.synced("trim_material", 1, V::V_1_21_5..HOLDERS),
            C::JukeboxPlayable => {
                self.synced("jukebox_song", 1, V::V_1_21..HOLDERS)?;
                self.show_in_tooltip(id)
            }
            C::Trim => {
                self.synced("trim_material", 1, never.clone())?;
                self.synced("trim_pattern", 1, never)?;
                self.show_in_tooltip(id)
            }

            C::CustomName | C::ItemName => self.text(),
            C::Lore => self.list(Self::text),
            C::WrittenBookContent => {
                self.string()?; // title
                self.option(Self::string)?;
                self.string()?; // author
                self.var_int()?; // generation
                self.list(|this| {
                    this.text()?;
                    this.option(Self::text)
                })?;
                self.bool()?; // resolved
                Some(())
            }
            C::SignTextFront | C::SignTextBack => self.sign_text(),

            C::Unbreakable => self.show_in_tooltip(id),
            C::DyedColor => {
                self.bytes(size_of::<i32>())?;
                self.show_in_tooltip(id)
            }
            C::Enchantments | C::StoredEnchantments => {
                self.enchantments()?;
                self.show_in_tooltip(id)
            }
            C::CanPlaceOn | C::CanBreak => {
                self.block_predicates()?;
                self.show_in_tooltip(id)
            }
            C::AttributeModifiers => {
                self.attribute_modifiers()?;
                self.show_in_tooltip(id)
            }
            C::TooltipDisplay => self.tooltip_display(),

            C::Food => self.food(),
            C::Consumable => {
                self.float()?; // seconds
                self.var_int()?; // animation
                self.newly_optional_sound()?;
                self.bool()?; // particles
                self.consume_effects()
            }
            C::DeathProtection => self.consume_effects(),
            C::PotionContents => self.potion_contents(),
            C::SuspiciousStewEffects => self.list(|this| {
                this.id(Registry::Effect)?;
                this.var_int()?; // duration
                Some(())
            }),

            C::Tool => {
                self.list(|this| {
                    this.holder_set(Registry::Block)?;
                    this.option(Self::float)?; // speed
                    this.option(|this| this.bool().map(|_| ())) // correct for drops
                })?;
                self.float()?; // default speed
                self.var_int()?; // damage per block
                self.since_bool(V::V_1_21_5, true) // can destroy blocks in creative
            }
            C::Equippable => self.equippable(),
            C::Repairable => self.holder_set(Registry::Item),
            C::DamageResistant => self.former_tag(Registry::Synced("damage_type")),
            C::BlocksAttacks => self.blocks_attacks(),
            C::KineticWeapon => self.kinetic_weapon(),
            C::PiercingWeapon => {
                self.bytes(2)?; // knockback, dismounts
                self.optional_sound()?;
                self.optional_sound()
            }
            C::MobVisibility => {
                self.holder_set(Registry::Entity)?;
                self.float()
            }

            C::EntityData => self.typed_data(Registry::Entity),
            C::BlockEntityData => self.typed_data(Registry::BlockEntity),
            C::Bees => self.list(|this| {
                this.typed_data(Registry::Entity)?;
                this.var_int()?; // ticks in the hive
                this.var_int()?; // and the least
                Some(())
            }),
            C::Profile => self.profile(),
            C::BreakSound => self.sound(),
            C::ProvidesBannerPatterns => self.former_tag(Registry::Synced("banner_pattern")),
            C::BannerPatterns => self.list(|this| {
                match this.read_var_int()? {
                    0 => {
                        this.write_var_int(0)?;
                        this.string()?; // asset
                        this.string()?; // translation key
                    }
                    id => this.write_id(Registry::Synced("banner_pattern"), id - 1, 1)?,
                }
                this.var_int()?; // color
                Some(())
            }),
            C::MapDecorations => self.map_decorations(),
            C::CustomModelData => self.custom_model_data(),

            C::BundleContents
            | C::ChargedProjectiles
            | C::Container
            | C::UseRemainder
            | C::PotDecorations
            | C::SulfurCubeContent => self.items(id),

            // Predicates of items and names of blocks, which only the server needs
            C::Lock | C::DebugStickState if self.client() < CURRENT_MC_VERSION => {
                self.lost = true;
                self.nbt()
            }

            C::AdditionalTradeCost
            | C::AttackAnimation
            | C::AttackRange
            | C::AxolotlVariant
            | C::BaseColor
            | C::BlockState
            | C::BrewingFuel
            | C::BucketEntityData
            | C::CatCollar
            | C::Compostable
            | C::ContainerLoot
            | C::CookingFuel
            | C::CreativeSlotLock
            | C::CushionColor
            | C::CustomData
            | C::Damage
            | C::DebugStickState
            | C::DispenseBehavior
            | C::Dye
            | C::Enchantable
            | C::EnchantmentGlintOverride
            | C::FireworkExplosion
            | C::Fireworks
            | C::FoxVariant
            | C::Glider
            | C::HorseVariant
            | C::IntangibleProjectile
            | C::InteractAnimation
            | C::ItemModel
            | C::LlamaVariant
            | C::Lock
            | C::LodestoneTracker
            | C::MapId
            | C::MapPostProcessing
            | C::MaxDamage
            | C::MaxStackSize
            | C::MinimumAttackCharge
            | C::MooshroomVariant
            | C::NoteBlockSound
            | C::OminousBottleAmplifier
            | C::ParrotVariant
            | C::PotionDurationScale
            | C::RabbitVariant
            | C::Rarity
            | C::Recipes
            | C::RepairCost
            | C::SalmonSize
            | C::SheepColor
            | C::ShulkerColor
            | C::TooltipStyle
            | C::TropicalFishBaseColor
            | C::TropicalFishPattern
            | C::TropicalFishPatternColor
            | C::UseCooldown
            | C::UseEffects
            | C::VillagerFood
            | C::VillagerVariant
            | C::Waxed
            | C::Weapon
            | C::WolfCollar
            | C::WritableBookContent => self.copy(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use puffkin_data::data_component_impl::{
        DataComponentImpl, EquipmentSlot, EquippableImpl, IDSet, TooltipDisplayImpl,
    };
    use puffkin_data::{attributes::Attributes, sound::Sound};
    use puffkin_protocol::codec::data_component::serialize;

    use crate::remap::entity_id_remap::remap_entity_id_for_version;

    use super::*;

    fn payload(id: DataComponent, data: &dyn DataComponentImpl) -> Vec<u8> {
        let mut out = Vec::new();
        serialize(id, data, &mut out).unwrap();
        out
    }

    fn to_client(id: DataComponent, current: &[u8], version: V) -> Option<Vec<u8>> {
        let mut read = current;
        let mut tooltip = Tooltip::default();
        let client = convert(id, &mut read, CURRENT_MC_VERSION, version, &mut tooltip, 0);
        assert!(read.is_empty(), "{id:?} {version:?}");
        client.unwrap()
    }

    fn to_current(id: DataComponent, client: &[u8], version: V) -> Option<Vec<u8>> {
        // What follows the component stays unread
        let mut more = client.to_vec();
        more.push(99);
        let mut read = more.as_slice();
        let mut tooltip = Tooltip::default();
        let current = convert(id, &mut read, version, CURRENT_MC_VERSION, &mut tooltip, 0);
        assert_eq!(read, [99], "{id:?} {version:?}");
        current.unwrap()
    }

    fn string(value: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.write_string(value).unwrap();
        out
    }

    #[test]
    fn tooltip_display_drops_split_lines_and_maps_hidden_ids() {
        let current = payload(
            DataComponent::TooltipDisplay,
            &TooltipDisplayImpl {
                split_lines: true,
                hide_tooltip: false,
                hidden_components: Cow::Owned(vec![DataComponent::StoredEnchantments]),
            },
        );
        let client = to_client(DataComponent::TooltipDisplay, &current, V::V_26_3).unwrap();
        // 26.4 added dispense behavior before stored enchantments
        assert_eq!(
            client,
            [0, 1, DataComponent::StoredEnchantments.to_id() - 1]
        );
        let back = to_current(DataComponent::TooltipDisplay, &client, V::V_26_3);
        assert_eq!(back, Some(current));
    }

    fn equippable(sound: Option<Sound>, entities: &[&'static EntityType]) -> EquippableImpl {
        EquippableImpl {
            slot: &EquipmentSlot::HEAD,
            equip_sound: sound.map(puffkin_data::data_component_impl::IdOr::Id),
            asset_id: Some(Cow::Borrowed("minecraft:iron")),
            camera_overlay: None,
            allowed_entities: Some(IDSet::IDs(entities.to_vec().into())),
            dispensable: true,
            swappable: false,
            damage_on_hurt: true,
            equip_on_interact: true,
            can_be_sheared: true,
            shearing_sound: None,
        }
    }

    /// Field order and presence as in the `Equippable` of the 1.21.2, 1.21.5, 1.21.6 and 26.3
    /// clients.
    #[test]
    fn equippable_has_the_clients_fields() {
        let current = payload(DataComponent::Equippable, &equippable(None, &[]));
        let mut silent = vec![0];
        silent.extend(string(SILENT));
        silent.push(0);

        for (version, flags, sheared) in [
            (V::V_1_21_2, &[1, 0, 1][..], false),
            (V::V_1_21_5, &[1, 0, 1, 1], false),
            (V::V_1_21_6, &[1, 0, 1, 1, 1], true),
            (V::V_26_3, &[1, 0, 1, 1, 1], true),
        ] {
            let client = to_client(DataComponent::Equippable, &current, version).unwrap();
            let back = to_current(DataComponent::Equippable, &client, version).unwrap();
            let mut expected = vec![current[0]];
            expected.extend_from_slice(&silent);
            expected.push(1);
            expected.extend(string("minecraft:iron"));
            // No overlay, an empty entity set
            expected.extend_from_slice(&[0, 1, 1]);
            expected.extend_from_slice(flags);
            if sheared {
                expected.extend_from_slice(&silent);
                assert_eq!(back, current, "{version:?}");
            }
            assert_eq!(client, expected, "{version:?}");
            // Whatever the client lacks still has to be a whole 26.4 component
            deserialize(DataComponent::Equippable, &mut back.as_slice()).unwrap();
        }
    }

    #[test]
    fn equippable_ids_are_the_clients() {
        let id = DataComponent::Equippable;
        let sound = Some(Sound::BlockAnvilUse);
        let current = payload(id, &equippable(sound, &[&EntityType::PIG]));
        let client = to_client(id, &current, V::V_26_3).unwrap();
        assert_ne!(client, current);
        assert_eq!(to_current(id, &client, V::V_26_3), Some(current));

        // Zombie and the new frostbite share an id, so the component is lost rather than changed
        assert_eq!(
            remap_entity_id_for_version(EntityType::ZOMBIE.id, V::V_26_3),
            remap_entity_id_for_version(EntityType::FROSTBITE.id, V::V_26_3)
        );
        let current = payload(id, &equippable(None, &[&EntityType::ZOMBIE]));
        let client = to_client(id, &current, V::V_26_3).unwrap();
        assert_eq!(to_current(id, &client, V::V_26_3), None);
    }

    #[test]
    fn consumable_sound_is_required_before_26_4() {
        // Seconds, animation, sound, particles, one effect: teleport randomly
        let effect = [1, 1, 3, 65, 0, 0, 0];
        let mut current = vec![63, 128, 0, 0, 1, 0];
        current.extend_from_slice(&effect);
        current.push(1); // directional particles
        for (version, effects) in [
            (V::V_1_21_2, &effect[..]),
            (V::V_26_3, &[1, 1, 3, 65, 0, 0, 0, 1]),
        ] {
            let client = to_client(DataComponent::Consumable, &current, version).unwrap();
            let mut expected = vec![63, 128, 0, 0, 1, 0];
            expected.extend(string(SILENT));
            expected.push(0);
            expected.extend_from_slice(effects);
            assert_eq!(client, expected, "{version:?}");
            let back = to_current(DataComponent::Consumable, &client, version);
            assert_eq!(back.as_ref(), Some(&current), "{version:?}");
        }
    }

    /// `ItemAttributeModifiers` of 1.20.5, 1.21, 1.21.5 and 1.21.6.
    #[test]
    fn attribute_modifiers_have_the_clients_fields() {
        let id = DataComponent::AttributeModifiers;
        let amount = 7.0f64.to_be_bytes();
        let attribute = Attributes::ATTACK_DAMAGE.id;
        let mut current = vec![1, attribute];
        current.extend(string("minecraft:base_attack_damage"));
        current.extend(amount);
        current.extend([0, 1, 0]); // operation, main hand, default display

        for version in [V::V_1_20_5, V::V_1_21, V::V_1_21_5, V::V_1_21_6] {
            let attribute = Registry::Attribute
                .convert(u32::from(attribute), CURRENT_MC_VERSION, version)
                .unwrap();
            let mut expected = vec![1, attribute as u8];
            if version == V::V_1_20_5 {
                expected.extend(uuid!("cb3f55d3-645c-4f38-a497-9c13a33db5cf").as_bytes());
            }
            expected.extend(string("minecraft:base_attack_damage"));
            expected.extend(amount);
            expected.extend([0, 1]);
            expected.push(1); // shown, or the default display
            if version == V::V_1_21_5 {
                expected.pop();
            } else if version == V::V_1_21_6 {
                *expected.last_mut().unwrap() = 0;
            }
            let client = to_client(id, &current, version).unwrap();
            assert_eq!(client, expected, "{version:?}");
            assert_eq!(to_current(id, &client, version).as_ref(), Some(&current));
        }
    }

    /// Modifiers of a slot or a display the client lacks are left out, not the whole component.
    #[test]
    fn attribute_modifiers_the_client_lacks_are_left_out() {
        let modifier = |slot: u8, display: &[u8]| {
            let mut out = vec![Attributes::ARMOR.id];
            out.extend(string("a:b"));
            out.extend(1.0f64.to_be_bytes());
            out.extend([0, slot]);
            out.extend_from_slice(display);
            out
        };
        // Any slot, a saddle, hidden, and with the text "x" instead
        let mut current = vec![4];
        current.extend(modifier(0, &[0]));
        current.extend(modifier(SADDLE_SLOT as u8, &[0]));
        current.extend(modifier(0, &[HIDDEN_MODIFIER as u8]));
        current.extend(modifier(0, &[OVERRIDDEN_MODIFIER as u8, 8, 0, 1, b'x']));
        let client = to_client(DataComponent::AttributeModifiers, &current, V::V_1_21).unwrap();
        let mut expected = vec![2];
        expected.extend(modifier(0, &[]));
        expected.extend(modifier(0, &[]));
        for start in [1, 1 + modifier(0, &[]).len()] {
            expected[start] = client[1];
        }
        expected.push(1);
        assert_eq!(client, expected);
    }

    /// Enchantments before 1.21.5 end with the show-in-tooltip flag, and use the ids of the
    /// registry their client has.
    #[test]
    fn enchantments_have_the_clients_ids_and_flag() {
        let id = DataComponent::Enchantments;
        let current_id = |name| position("enchantment", name, CURRENT_MC_VERSION).unwrap() as u8;
        let current = [2, current_id("sharpness"), 5, current_id("mending"), 1];
        // Ids of `Enchantments` in 1.20.5 and of the data generator's registry order in 1.21
        for (version, sharpness, mending) in [(V::V_1_20_5, 13, 40), (V::V_1_21, 32, 22)] {
            let client = to_client(id, &current, version).unwrap();
            assert_eq!(client, [2, sharpness, 5, mending, 1, 1], "{version:?}");
            assert_eq!(to_current(id, &client, version).unwrap(), current);
        }

        let mut tooltip = Tooltip::default();
        let mut client = [0, 0].as_slice();
        let converted = convert(
            id,
            &mut client,
            V::V_1_21,
            CURRENT_MC_VERSION,
            &mut tooltip,
            0,
        );
        assert_eq!(converted, Some(Some(vec![0])));
        assert_eq!(tooltip.hidden, [id]);
    }

    /// The type of entity data was the `id` of its NBT before 1.21.9.
    #[test]
    fn entity_data_names_its_type() {
        let id = DataComponent::EntityData;
        let mut data = NbtCompound::new();
        data.put_bool("Silent", true);
        let nbt = |data: NbtCompound| {
            let mut out = Vec::new();
            out.write_nbt_with_version(Some(&NbtTag::Compound(data)), &CURRENT_MC_VERSION)
                .unwrap();
            out
        };
        let mut current = Vec::new();
        let pig = VarInt(i32::from(EntityType::PIG.id));
        current.write_var_int(&pig).unwrap();
        current.extend(nbt(data.clone()));
        let client = to_client(id, &current, V::V_1_21_7).unwrap();
        data.put_string("id", "minecraft:pig".to_owned());
        let read = NetworkReadExt::get_nbt_with_version(&mut client.as_slice(), &V::V_1_21_7);
        assert_eq!(read.unwrap(), Some(NbtTag::Compound(data)));
        assert_eq!(to_current(id, &client, V::V_1_21_7), Some(current));
    }

    /// 26.3 added markers, without which the client reads the others.
    #[test]
    fn map_markers_the_client_lacks_are_left_out() {
        let marker = |kind: &MapDecorationType| {
            let mut marker = NbtCompound::new();
            marker.put_string("type", format!("minecraft:{}", kind.name));
            marker
        };
        let nbt = |markers: &[(&str, NbtCompound)]| {
            let mut all = NbtCompound::new();
            for (name, marker) in markers {
                all.put_compound(name, marker.clone());
            }
            let mut out = Vec::new();
            out.write_nbt_with_version(Some(&NbtTag::Compound(all)), &CURRENT_MC_VERSION)
                .unwrap();
            out
        };
        let old = marker(&MapDecorationType::RED_X);
        let new = marker(&MapDecorationType::MINESHAFT);
        let current = nbt(&[("a", old.clone()), ("b", new)]);
        let id = DataComponent::MapDecorations;
        assert_eq!(to_client(id, &current, V::V_26_2), Some(nbt(&[("a", old)])));
        assert_eq!(to_client(id, &current, V::V_26_3), Some(current));
    }

    /// Goat horns were a built-in registry in the order they were added.
    #[test]
    fn instruments_have_the_clients_order() {
        let id = DataComponent::Instrument;
        let ponder = position("instrument", "ponder_goat_horn", CURRENT_MC_VERSION).unwrap();
        let current = [ponder as u8 + 1];
        for (version, expected) in [
            (V::V_1_20_5, &[1][..]),
            (V::V_1_21_2, &current),
            // Since 1.21.5 an id or a name
            (V::V_1_21_5, &[1, current[0]]),
            (V::V_26_1, &current),
        ] {
            let client = to_client(id, &current, version).unwrap();
            assert_eq!(client, expected, "{version:?}");
            assert_eq!(to_current(id, &client, version).unwrap(), current);
        }
        let mut named = vec![0];
        named.extend(string("minecraft:ponder_goat_horn"));
        assert_eq!(to_current(id, &named, V::V_1_21_5).unwrap(), current);
    }

    /// 1.20.5 and 1.21 clients eat as fast as the food says, not the consumable component.
    #[test]
    fn food_has_seconds_and_effects_before_1_21_2() {
        let id = DataComponent::Food;
        let current = [4, 64, 0, 0, 0, 1]; // nutrition, saturation, can always eat
        let seconds = EAT_SECONDS.to_be_bytes();
        let eating = |rest: &[u8]| [&current[..], &seconds, rest].concat();
        for (version, expected) in [
            (V::V_1_20_5, eating(&[0])),
            // Nothing remains, no effects
            (V::V_1_21, eating(&[0, 0])),
            (V::V_1_21_2, current.to_vec()),
        ] {
            let client = to_client(id, &current, version).unwrap();
            assert_eq!(client, expected, "{version:?}");
            assert_eq!(to_current(id, &client, version).unwrap(), current);
        }
        // Two diamonds remain and an effect with a hidden one, as 1.21 sends them
        let effect = [1, 0, 0, 20, 0, 1, 1, 1, 0, 40, 0, 1, 1, 0, 63, 128, 0, 0];
        let client = [&current[..], &seconds, &[1, 2, 5, 0, 0], &effect].concat();
        assert_eq!(to_current(id, &client, V::V_1_21).unwrap(), current);
    }

    /// Tags instead of holder sets before 26.1.
    #[test]
    fn damage_resistance_is_a_tag_before_26_1() {
        let id = DataComponent::DamageResistant;
        let tag = string("minecraft:is_fire");
        let current = [&[0], tag.as_slice()].concat();
        let client = to_client(id, &current, V::V_1_21_11).unwrap();
        assert_eq!(client, tag);
        assert_eq!(to_current(id, &client, V::V_1_21_11), Some(current));
        // Single damage types have no counterpart
        assert_eq!(to_client(id, &[2, 0], V::V_1_21_11), None);
        assert_eq!(to_client(id, &[2, 0], V::V_26_3).unwrap()[0], 2);
    }

    /// A pot's sides are item ids before 26.3.
    #[test]
    fn pot_decorations_become_stacks() {
        let version = V::V_26_1;
        let var_ints = |values: &[u32]| {
            let mut out = Vec::new();
            for &value in values {
                out.write_var_int(&VarInt(value as i32)).unwrap();
            }
            out
        };
        let brick = u32::from(Item::BRICK.id);
        let sherd = u32::from(Item::ANGLER_POTTERY_SHERD.id);
        let client_id = |id| {
            Registry::Item
                .convert(id, CURRENT_MC_VERSION, version)
                .unwrap()
        };
        // The last side is missing
        let client = var_ints(&[3, client_id(brick), client_id(sherd), client_id(brick)]);
        let side = |id| var_ints(&[1, id, 1, 0, 0]);
        assert_eq!(
            to_current(DataComponent::PotDecorations, &client, version),
            Some([side(brick), side(sherd), side(brick), side(brick)].concat())
        );
    }

    /// Payloads from clients that end early or claim too much are refused, not trusted.
    #[test]
    fn broken_payloads_are_unreadable() {
        for id in (0..=u8::MAX).filter_map(DataComponent::try_from_id) {
            for client in [&[0xff, 0xff, 0xff, 0xff, 0x07][..], &[1]] {
                for version in [V::V_1_20_5, V::V_1_21_4, V::V_1_21_9, V::V_26_3] {
                    let mut tooltip = Tooltip::default();
                    let mut read = client;
                    let _ = convert(id, &mut read, version, CURRENT_MC_VERSION, &mut tooltip, 0);
                }
            }
        }
        let mut read = [0xff, 0xff, 0xff, 0xff, 0x07].as_slice();
        let mut tooltip = Tooltip::default();
        let lore = DataComponent::Lore;
        let converted = convert(
            lore,
            &mut read,
            V::V_26_3,
            CURRENT_MC_VERSION,
            &mut tooltip,
            0,
        );
        assert_eq!(converted, None);
    }
}
