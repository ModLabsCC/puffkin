use pumpkin_data::block_state::PistonBehavior;
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};

use crate::entity::living::{LivingEntity, prevents_equipment_drop};
use crate::entity::mob::equipment::get_equipment_slot_for_item;
use crate::entity::player::Player;
use crate::entity::{Entity, EntityBase, interact_with_shears};
use crate::plugin::api::events::player::PlayerArmorStandManipulateEvent;
use crate::world::game_event::GameEventContext;
use crossbeam::atomic::AtomicCell;
use pumpkin_data::item_stack::ItemStack;
use pumpkin_data::{
    Block,
    attributes::Attributes,
    damage::DamageType,
    data_component_impl::{EquipmentSlot, EquipmentType, EquippableImpl},
    entity::{EntityStatus, EntityType},
    game_event::GameEvent,
    item::Item,
    sound::{Sound, SoundCategory},
    tag::{self, Taggable},
    tracked_data,
};
use pumpkin_inventory::entity_equipment::EntityEquipment;
use pumpkin_nbt::{compound::NbtCompound, tag::NbtTag};
use pumpkin_protocol::bedrock::server::actor_event::ActorEventID;
use pumpkin_util::Hand;
use pumpkin_util::math::{
    boundingbox::EntityDimensions, euler_angle::EulerAngle, vector3::Vector3,
};

const FEET_OFFSET: f64 = 0.1;
const CHEST_OFFSET: f64 = 0.9;
const LEGS_OFFSET: f64 = 0.4;
const HEAD_OFFSET: f64 = 1.6;
const DISABLE_TAKING_OFFSET: i32 = 8;
const DISABLE_PUTTING_OFFSET: i32 = 16;

#[derive(Debug, Clone, Copy)]
pub struct PackedRotation {
    pub head: EulerAngle,
    pub body: EulerAngle,
    pub left_arm: EulerAngle,
    pub right_arm: EulerAngle,
    pub left_leg: EulerAngle,
    pub right_leg: EulerAngle,
}

impl Default for PackedRotation {
    fn default() -> Self {
        Self {
            head: EulerAngle::new(0.0, 0.0, 0.0),
            body: EulerAngle::new(0.0, 0.0, 0.0),
            left_arm: EulerAngle::new(-10.0, 0.0, -10.0),
            right_arm: EulerAngle::new(-15.0, 0.0, 10.0),
            left_leg: EulerAngle::new(-1.0, 0.0, -1.0),
            right_leg: EulerAngle::new(1.0, 0.0, 1.0),
        }
    }
}

impl From<PackedRotation> for NbtTag {
    fn from(val: PackedRotation) -> Self {
        let mut compound = NbtCompound::new();
        compound.put("Head", val.head);
        compound.put("Body", val.body);
        compound.put("LeftArm", val.left_arm);
        compound.put("RightArm", val.right_arm);
        compound.put("LeftLeg", val.left_leg);
        compound.put("RightLeg", val.right_leg);
        Self::Compound(compound)
    }
}

impl From<NbtTag> for PackedRotation {
    #[expect(clippy::unnecessary_fallible_conversions)]
    fn from(tag: NbtTag) -> Self {
        if let NbtTag::Compound(compound) = tag {
            fn get_rotation(
                compound: &NbtCompound,
                key: &'static str,
                default: EulerAngle,
            ) -> EulerAngle {
                compound
                    .get(key)
                    .and_then(|tag| tag.clone().try_into().ok())
                    .unwrap_or(default)
            }

            let default = Self::default();

            Self {
                head: get_rotation(&compound, "Head", default.head),
                body: get_rotation(&compound, "Body", default.body),
                left_arm: get_rotation(&compound, "LeftArm", default.left_arm),
                right_arm: get_rotation(&compound, "RightArm", default.right_arm),
                left_leg: get_rotation(&compound, "LeftLeg", default.left_leg),
                right_leg: get_rotation(&compound, "RightLeg", default.right_leg),
            }
        } else {
            Self::default()
        }
    }
}

pub struct ArmorStandEntity {
    pub(crate) last_damage: std::sync::OnceLock<super::LastDamage>,
    living_entity: LivingEntity,

    armor_stand_flags: AtomicU8,
    last_hit_time: AtomicI64,
    disabled_slots: AtomicI32,

    rotation: AtomicCell<PackedRotation>,
}

impl ArmorStandEntity {
    pub fn new(entity: Entity) -> Self {
        let living_entity = LivingEntity::new(entity);
        let packed_rotation = PackedRotation::default();

        Self {
            last_damage: std::sync::OnceLock::new(),
            living_entity,
            armor_stand_flags: AtomicU8::new(0),
            last_hit_time: AtomicI64::new(0),
            disabled_slots: AtomicI32::new(0),
            rotation: AtomicCell::new(packed_rotation),
        }
    }

    pub fn set_small(&self, small: bool) {
        self.set_bit_field(ArmorStandFlags::Small, small);
    }

    pub fn is_small(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::Small as u8) != 0
    }

    pub fn set_show_arms(&self, show_arms: bool) {
        self.set_bit_field(ArmorStandFlags::ShowArms, show_arms);
    }

    pub fn should_show_arms(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::ShowArms as u8) != 0
    }

    pub fn set_hide_base_plate(&self, hide_base_plate: bool) {
        self.set_bit_field(ArmorStandFlags::HideBasePlate, hide_base_plate);
    }

    pub fn should_show_base_plate(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::HideBasePlate as u8) == 0
    }

    pub fn set_marker(&self, marker: bool) {
        self.set_bit_field(ArmorStandFlags::Marker, marker);
    }

    pub fn is_marker(&self) -> bool {
        (self.armor_stand_flags.load(Ordering::Relaxed) & ArmorStandFlags::Marker as u8) != 0
    }

    fn set_bit_field(&self, bit_field: ArmorStandFlags, set: bool) {
        let current = self.armor_stand_flags.load(Ordering::Relaxed);
        let new_value = if set {
            current | bit_field as u8
        } else {
            current & !(bit_field as u8)
        };
        self.set_flags(new_value);
    }

    fn set_flags(&self, flags: u8) {
        self.armor_stand_flags.store(flags, Ordering::Relaxed);
        self.get_entity()
            .set_synced_data(tracked_data::armor_stand::DATA_CLIENT_FLAGS, flags as i8);
        self.update_dimensions();
    }

    /// Vanilla `ArmorStand.getDefaultDimensions`: a marker has no size, a small stand half.
    fn update_dimensions(&self) {
        let dimensions = if self.is_marker() {
            EntityDimensions::new(0.0, 0.0, 0.0)
        } else if self.is_small() {
            let size = Entity::type_dimensions(&EntityType::ARMOR_STAND).scale(0.5);
            EntityDimensions::new(size.width, size.height, 0.9875)
        } else {
            Entity::type_dimensions(&EntityType::ARMOR_STAND)
        };
        self.living_entity.entity.set_default_dimensions(dimensions);
    }

    pub fn can_use_slot(&self, slot: &EquipmentSlot) -> bool {
        !matches!(slot, EquipmentSlot::Body(_) | EquipmentSlot::Saddle(_))
            && !self.is_slot_disabled(slot)
    }

    pub fn is_slot_disabled(&self, slot: &EquipmentSlot) -> bool {
        has_slot_flag(self.disabled_slots.load(Ordering::Relaxed), slot, 0)
            || (slot.slot_type() == EquipmentType::Hand && !self.should_show_arms())
    }

    pub fn set_slot_disabled(&self, slot: &EquipmentSlot, disabled: bool) {
        let slot_bit = 1 << slot.get_slot_index();
        let current = self.disabled_slots.load(Ordering::Relaxed);

        let new_val = if disabled {
            current | slot_bit
        } else {
            current & !slot_bit
        };

        self.disabled_slots.store(new_val, Ordering::Relaxed);
    }

    /// Vanilla `ArmorStand.interact`, past its marker and name tag checks.
    fn interact_with_equipment(
        &self,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        location: Option<Vector3<f64>>,
    ) -> bool {
        let mut slot = get_equipment_slot_for_item(item_stack);
        if !self.can_use_slot(&slot) {
            slot = EquipmentSlot::MAIN_HAND;
        }
        if item_stack.is_empty() {
            let clicked_slot = self.get_clicked_slot(location.map_or(0.0, |location| location.y));
            if !self.is_slot_disabled(&clicked_slot) {
                slot = clicked_slot;
            }
        } else if self.is_slot_disabled(&slot) {
            return false;
        }

        let old_stack = self.lock_equipment().get(&slot);
        if item_stack.is_empty() && old_stack.is_empty() {
            return false;
        }
        let mut hand_stack = item_stack.clone();
        let Some(new_stack) = swap_item(
            self.disabled_slots.load(Ordering::Relaxed),
            &slot,
            &old_stack,
            &mut hand_stack,
            player.is_creative(),
        ) else {
            return false;
        };

        let entity = self.get_entity();
        if let Some(server) = entity.world.load().server.upgrade() {
            let event = server.plugin_manager.fire_blocking(
                &server,
                PlayerArmorStandManipulateEvent {
                    player: player.clone(),
                    armor_stand_id: entity.entity_id,
                    slot: slot.get_slot_index() as u8,
                    cancelled: false,
                },
            );
            if event.cancelled {
                return false;
            }
        }

        {
            // A broken stand is removed before its equipment is taken, so nothing is lost or doubled.
            let mut equipment = self.lock_equipment();
            if entity.is_removed() || !equipment.get(&slot).are_equal(&old_stack) {
                return false;
            }
            equipment.put(&slot, new_stack.clone())
        };
        *item_stack = hand_stack;
        self.living_entity
            .send_equipment_changes(&[(slot.clone(), new_stack.clone())]);
        self.on_equip_item(&slot, &old_stack, &new_stack);
        true
    }

    fn lock_equipment(&self) -> MutexGuard<'_, EntityEquipment> {
        self.living_entity
            .entity_equipment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn get_clicked_slot(&self, y: f64) -> EquipmentSlot {
        let small = self.is_small();
        let age_scale = if small { 0.5 } else { 1.0 };
        let scale = self.living_entity.get_attribute_value(&Attributes::SCALE);
        clicked_slot(y / (scale * age_scale), small, &self.lock_equipment())
    }

    /// Vanilla `LivingEntity.onEquipItem`.
    fn on_equip_item(&self, slot: &EquipmentSlot, old_stack: &ItemStack, stack: &ItemStack) {
        if old_stack.are_items_and_components_equal(stack) {
            return;
        }
        let entity = self.get_entity();
        let equippable = stack.get_data_component::<EquippableImpl>();
        if !entity.is_silent()
            && let Some(equippable) = equippable
            && *equippable.slot == *slot
            && let Some(sound) = &equippable.equip_sound
        {
            entity
                .world
                .load()
                .play_sound_event(sound, SoundCategory::Neutral, &entity.pos.load());
        }
        let event = if equippable.is_some() {
            GameEvent::Equip
        } else {
            GameEvent::Unequip
        };
        entity.emit_own_game_event(self, event);
    }

    pub fn is_invisible(&self) -> bool {
        self.get_entity().invisible.load(Ordering::Relaxed)
    }

    pub fn pack_rotation(&self) -> PackedRotation {
        self.rotation.load()
    }

    pub fn unpack_rotation(&self, packed: &PackedRotation) {
        self.rotation.store(packed.to_owned());
        for (tracked, pose) in [
            (tracked_data::armor_stand::DATA_HEAD_POSE, packed.head),
            (tracked_data::armor_stand::DATA_BODY_POSE, packed.body),
            (
                tracked_data::armor_stand::DATA_LEFT_ARM_POSE,
                packed.left_arm,
            ),
            (
                tracked_data::armor_stand::DATA_RIGHT_ARM_POSE,
                packed.right_arm,
            ),
            (
                tracked_data::armor_stand::DATA_LEFT_LEG_POSE,
                packed.left_leg,
            ),
            (
                tracked_data::armor_stand::DATA_RIGHT_LEG_POSE,
                packed.right_leg,
            ),
        ] {
            self.get_entity()
                .set_synced_data(tracked, Vector3::new(pose.pitch, pose.yaw, pose.roll));
        }
    }

    /// Vanilla `ArmorStand.causeDamage`.
    fn cause_damage(&self, amount: f32, cause: Option<&dyn EntityBase>) {
        let health = self.living_entity.health.load() - amount;
        if health <= 0.5 {
            if super::kill_with_damage(self, &self.last_damage, cause) {
                self.broken_by_anything();
            }
            return;
        }
        self.living_entity.set_health(health);
        let entity = self.get_entity();
        entity.world.load().emit_game_event_with_context(
            GameEvent::EntityDamage.name(),
            entity.pos.load(),
            &GameEventContext::new(cause, None),
        );
    }

    /// Vanilla `ArmorStand.brokenByPlayer`.
    fn broken_by_player(&self) {
        let entity = self.get_entity();
        //let name = entity.custom_name.unwrap_or(entity.get_name());

        //TODO: i am stupid! let armor_stand_item = ItemStack::new_with_component(1, &Item::ARMOR_STAND, vec![(DataComponent::CustomName, self.get_custom_name())]);
        let armor_stand_item = ItemStack::new(1, &Item::ARMOR_STAND);
        entity
            .world
            .load()
            .drop_stack(&entity.block_pos.load(), armor_stand_item);

        self.broken_by_anything();
    }

    /// Vanilla `ArmorStand.brokenByAnything`.
    fn broken_by_anything(&self) {
        let entity = self.get_entity();
        Self::play_broken_sound(entity);

        let equipment = std::mem::take(&mut self.lock_equipment().equipment);
        let world = entity.world.load();
        let drop_pos = entity.block_pos.load().up();
        for stack in equipment.into_values() {
            if !prevents_equipment_drop(&stack) {
                world.drop_stack(&drop_pos, stack);
            }
        }
    }

    fn play_broken_sound(entity: &Entity) {
        entity.world.load().play_sound(
            Sound::EntityArmorStandBreak,
            SoundCategory::Neutral,
            &entity.pos.load(),
        );
    }

    /// Spawns break particles at the armor stand's position.
    fn spawn_break_particles(entity: &Entity) {
        let world = entity.world.load();
        let pos = entity.pos.load();
        let width = entity.width();
        let height = entity.height();

        // ArmorStand.showBreakingParticles
        world.spawn_block_particle(
            Vector3::new(pos.x, pos.y + f64::from(height) / 1.5, pos.z),
            Vector3::new(width / 4.0, height / 4.0, width / 4.0),
            0.05,
            10,
            Block::OAK_PLANKS.default_state.id.as_u16(),
        );
    }
}

const fn has_slot_flag(disabled_slots: i32, slot: &EquipmentSlot, offset: i32) -> bool {
    disabled_slots & (1 << (slot.get_slot_index() + offset)) != 0
}

/// Vanilla `ArmorStand.getClickedSlot` for a click at `y`, without the stand's scale.
fn clicked_slot(y: f64, small: bool, equipment: &EntityEquipment) -> EquipmentSlot {
    let has_item = |slot: &EquipmentSlot| !equipment.get(slot).is_empty();
    let feet = FEET_OFFSET..FEET_OFFSET + if small { 0.8 } else { 0.45 };
    let chest =
        CHEST_OFFSET + if small { 0.3 } else { 0.0 }..CHEST_OFFSET + if small { 1.0 } else { 0.7 };
    let legs = LEGS_OFFSET..LEGS_OFFSET + if small { 1.0 } else { 0.8 };
    if feet.contains(&y) && has_item(&EquipmentSlot::FEET) {
        EquipmentSlot::FEET
    } else if chest.contains(&y) && has_item(&EquipmentSlot::CHEST) {
        EquipmentSlot::CHEST
    } else if legs.contains(&y) && has_item(&EquipmentSlot::LEGS) {
        EquipmentSlot::LEGS
    } else if y >= HEAD_OFFSET && has_item(&EquipmentSlot::HEAD) {
        EquipmentSlot::HEAD
    } else if !has_item(&EquipmentSlot::MAIN_HAND) && has_item(&EquipmentSlot::OFF_HAND) {
        EquipmentSlot::OFF_HAND
    } else {
        EquipmentSlot::MAIN_HAND
    }
}

/// Vanilla `ArmorStand.swapItem`: updates the hand and returns the slot's new stack, or `None`
/// if the stand refuses the swap.
fn swap_item(
    disabled_slots: i32,
    slot: &EquipmentSlot,
    old_stack: &ItemStack,
    hand_stack: &mut ItemStack,
    infinite_materials: bool,
) -> Option<ItemStack> {
    let disable_offset = if old_stack.is_empty() {
        DISABLE_PUTTING_OFFSET
    } else {
        DISABLE_TAKING_OFFSET
    };
    if has_slot_flag(disabled_slots, slot, disable_offset) {
        return None;
    }
    if infinite_materials && old_stack.is_empty() && !hand_stack.is_empty() {
        return Some(hand_stack.copy_with_count(1));
    }
    if hand_stack.is_empty() || hand_stack.item_count <= 1 {
        return Some(std::mem::replace(hand_stack, old_stack.clone()));
    }
    old_stack.is_empty().then(|| hand_stack.split(1))
}

impl EntityBase for ArmorStandEntity {
    fn get_pick_result(&self) -> Option<ItemStack> {
        Some(ItemStack::new(1, &Item::ARMOR_STAND))
    }

    fn ignore_explosion(
        &self,
        explosion: &crate::world::Explosion<'_>,
        world: &crate::world::World,
    ) -> bool {
        self.is_invisible() || !explosion.should_affect_blocklike_entities(world)
    }

    fn piston_push_reaction(&self) -> PistonBehavior {
        if self.is_marker() {
            PistonBehavior::Ignore
        } else {
            PistonBehavior::Normal
        }
    }

    fn can_hit(&self) -> bool {
        !self.get_entity().is_removed() && !self.is_marker()
    }

    fn can_be_seen_by_anyone(&self) -> bool {
        !self.is_invisible() && !self.is_marker()
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        let disabled_slots = self.disabled_slots.load(Ordering::Relaxed);
        // ...

        nbt.put_bool("Invisible", self.is_invisible());
        nbt.put_bool("Small", self.is_small());
        nbt.put_bool("ShowArms", self.should_show_arms());
        nbt.put_int("DisabledSlots", disabled_slots);
        nbt.put_bool("NoBasePlate", !self.should_show_base_plate());
        if self.is_marker() {
            nbt.put_bool("Marker", true);
        }

        nbt.put("Pose", self.pack_rotation());
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        let mut flags = 0u8;
        // ...

        if let Some(invisible) = nbt.get_bool("Invisible")
            && invisible
        {
            self.get_entity().set_invisible(invisible);
        }

        if let Some(small) = nbt.get_bool("Small")
            && small
        {
            flags |= ArmorStandFlags::Small as u8;
        }

        if let Some(show_arms) = nbt.get_bool("ShowArms")
            && show_arms
        {
            flags |= ArmorStandFlags::ShowArms as u8;
        }

        if let Some(disabled_slots) = nbt.get_int("DisabledSlots") {
            self.disabled_slots.store(disabled_slots, Ordering::Relaxed);
        }

        if nbt.get_bool("NoBasePlate").unwrap_or(false) {
            flags |= ArmorStandFlags::HideBasePlate as u8;
        }

        if let Some(marker) = nbt.get_bool("Marker")
            && marker
        {
            flags |= ArmorStandFlags::Marker as u8;
        }

        self.set_flags(flags);

        if let Some(pose_tag) = nbt.get("Pose") {
            let packed: PackedRotation = pose_tag.clone().into();
            self.unpack_rotation(&packed);
        }
    }

    fn get_entity(&self) -> &Entity {
        &self.living_entity.entity
    }

    fn get_living_entity(&self) -> Option<&LivingEntity> {
        Some(&self.living_entity)
    }

    fn interact_with_hand(
        &self,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        hand: Hand,
    ) -> Option<bool> {
        self.interact_with_hand_at(player, item_stack, hand, None)
    }

    fn interact_with_hand_at(
        &self,
        player: &Arc<Player>,
        item_stack: &mut ItemStack,
        hand: Hand,
        location: Option<Vector3<f64>>,
    ) -> Option<bool> {
        if !self.is_marker()
            && item_stack.item != &Item::NAME_TAG
            && self.interact_with_equipment(player, item_stack, location)
        {
            return Some(true);
        }
        interact_with_shears(self, player, item_stack, hand)
    }

    fn kill(&self, _caller: &dyn EntityBase) {
        let entity = self.get_entity();
        let world = entity.world.load_full();
        let context = GameEventContext::new(Some(self), None);
        if world.discard_entity(self) {
            world.emit_game_event_with_context(
                GameEvent::EntityDie.name(),
                entity.pos.load(),
                &context,
            );
        }
    }

    fn damage_with_context(
        &self,
        _caller: &dyn EntityBase,
        _amount: f32,
        damage_type: DamageType,
        _position: Option<Vector3<f64>>,
        source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    ) -> bool {
        let entity = self.get_entity();
        if entity.is_removed() {
            return false;
        }

        let world = entity.world.load();

        let mob_griefing_gamerule = {
            let game_rules = &world.level_info.load().game_rules;
            game_rules.mob_griefing
        };

        // Vanilla: only mob attackers are stopped by `mobGriefing`.
        if !mob_griefing_gamerule && cause.is_some_and(|cause| cause.get_mob().is_some()) {
            return false;
        }

        if damage_type.has_tag(&tag::DamageType::MINECRAFT_BYPASSES_INVULNERABILITY) {
            super::kill_with_damage(self, &self.last_damage, cause);
            return false;
        }

        if entity.is_invulnerable_to(&damage_type, cause) || self.is_invisible() || self.is_marker()
        {
            return false;
        }

        if damage_type.has_tag(&tag::DamageType::MINECRAFT_IS_EXPLOSION) {
            if super::kill_with_damage(self, &self.last_damage, cause) {
                self.broken_by_anything();
            }
            return false;
        }

        if damage_type.has_tag(&tag::DamageType::MINECRAFT_IGNITES_ARMOR_STANDS) {
            if entity.is_on_fire() {
                self.cause_damage(0.15, cause);
            } else {
                self.set_on_fire_for(5.0);
            }
            return false;
        }
        if damage_type.has_tag(&tag::DamageType::MINECRAFT_BURNS_ARMOR_STANDS)
            && self.living_entity.health.load() > 0.5
        {
            self.cause_damage(4.0, cause);
            return false;
        }

        let can_break = damage_type.has_tag(&tag::DamageType::MINECRAFT_CAN_BREAK_ARMOR_STAND);
        let always_kills =
            damage_type.has_tag(&tag::DamageType::MINECRAFT_ALWAYS_KILLS_ARMOR_STANDS);

        if !can_break && !always_kills {
            return false;
        }

        let attacker = cause.or(source);
        if let Some(attacker) = attacker
            && let Some(player) = attacker.get_player()
        {
            if !player
                .abilities
                .try_lock()
                .is_ok_and(|a| a.allow_modify_world)
            {
                return false;
            } else if player.is_creative() {
                Self::play_broken_sound(entity);
                Self::spawn_break_particles(entity);
                super::kill_with_damage(self, &self.last_damage, cause);
                return true;
            }
        }

        let time = world
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .query_gametime();

        if time - self.last_hit_time.load(Ordering::Relaxed) > 5 && !always_kills {
            // The client plays the hit sound with this status.
            world.send_entity_status(entity, EntityStatus::ArmorstandWobble, ActorEventID::None);
            world.emit_game_event_with_context(
                GameEvent::EntityDamage.name(),
                entity.pos.load(),
                &GameEventContext::new(cause, None),
            );
            self.last_hit_time.store(time, Ordering::Relaxed);
        } else {
            Self::spawn_break_particles(entity);
            if super::kill_with_damage(self, &self.last_damage, cause) {
                self.broken_by_player();
            }
        }

        true
    }

    fn get_gravity(&self) -> f64 {
        0.08
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub enum ArmorStandFlags {
    /// Small armor stand Flag
    Small = 1,
    /// Show arms Flag
    ShowArms = 4,
    /// Hide base plate fLag
    HideBasePlate = 8,
    /// Marker Flag
    Marker = 16,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicked_height_selects_the_equipped_slot() {
        let mut equipment = EntityEquipment::new();
        for slot in [
            EquipmentSlot::FEET,
            EquipmentSlot::LEGS,
            EquipmentSlot::CHEST,
        ] {
            equipment.put(&slot, ItemStack::new(1, &Item::STONE));
        }
        for (y, small, expected) in [
            (0.5, false, EquipmentSlot::FEET),
            (0.6, false, EquipmentSlot::LEGS),
            (1.0, false, EquipmentSlot::CHEST),
            (1.7, false, EquipmentSlot::MAIN_HAND),
            (0.6, true, EquipmentSlot::FEET),
            (1.0, true, EquipmentSlot::LEGS),
            (1.3, true, EquipmentSlot::CHEST),
        ] {
            assert_eq!(
                clicked_slot(y, small, &equipment).get_slot_index(),
                expected.get_slot_index(),
                "y {y}, small {small}"
            );
        }
    }

    #[test]
    fn disabled_slots_separate_putting_from_taking() {
        let slot = EquipmentSlot::HEAD;
        // The values maps use to lock a head slot.
        let (no_taking, no_putting) = (1 << 12, 1 << 20);
        let empty = ItemStack::EMPTY.clone();
        let worn = ItemStack::new(1, &Item::IRON_HELMET);
        let held = ItemStack::new(1, &Item::GOLDEN_HELMET);

        for (disabled_slots, old_stack, held, allowed) in [
            (no_putting, &empty, &held, false),
            (no_putting, &worn, &held, true),
            (no_putting, &worn, &empty, true),
            (no_taking, &empty, &held, true),
            (no_taking, &worn, &held, false),
            (no_taking, &worn, &empty, false),
        ] {
            let swapped = swap_item(disabled_slots, &slot, old_stack, &mut held.clone(), false);
            assert_eq!(
                swapped.is_some(),
                allowed,
                "disabled slots {disabled_slots}"
            );
        }
    }

    #[test]
    fn a_held_stack_only_fills_an_empty_slot() {
        let slot = EquipmentSlot::HEAD;
        let worn = ItemStack::new(1, &Item::IRON_HELMET);
        let mut held = ItemStack::new(3, &Item::CARVED_PUMPKIN);

        assert!(swap_item(0, &slot, &worn, &mut held, false).is_none());
        assert_eq!(held.item_count, 3);

        let placed = swap_item(0, &slot, ItemStack::EMPTY, &mut held, false);
        assert_eq!(placed.map(|stack| stack.item_count), Some(1));
        assert_eq!(held.item_count, 2);

        let placed = swap_item(0, &slot, ItemStack::EMPTY, &mut held, true);
        assert_eq!(placed.map(|stack| stack.item_count), Some(1));
        assert_eq!(held.item_count, 2);
    }
}
