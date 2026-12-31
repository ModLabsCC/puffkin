use crate::data_component_impl::basic::SoundEvent;
use crate::data_component_impl::{
    DataComponentImpl, IDSet, IdOr, full_id, get_idor, get_optional_idor, put_idor,
    put_unless_default,
};
use crate::effect::StatusEffect;
use crate::item::Item;
use crate::item_stack::ItemStack;
use crate::potion::Potion;
use crate::sound::Sound;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq)]
pub struct FoodImpl {
    pub nutrition: i32,
    pub saturation: f32,
    pub can_always_eat: bool,
}
impl FoodImpl {
    pub fn read_data(data: &NbtTag) -> Option<Self> {
        let compound = data.extract_compound()?;
        let nutrition = compound.get_numeric_int("nutrition")?;
        let saturation = compound
            .get_numeric_float("saturation")
            .filter(|value| value.is_finite())?;
        let can_always_eat = compound.get_bool("can_always_eat").unwrap_or(false);
        Some(Self {
            nutrition,
            saturation,
            can_always_eat,
        })
    }
}
impl DataComponentImpl for FoodImpl {
    fn write_data(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        compound.put_int("nutrition", self.nutrition);
        compound.put_float("saturation", self.saturation);
        put_unless_default(&mut compound, "can_always_eat", self.can_always_eat, false);
        NbtTag::Compound(compound)
    }
    default_impl!(Food);
}
impl Hash for FoodImpl {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.nutrition.hash(state);
        unsafe { (*(&raw const self.saturation).cast::<u32>()).hash(state) };
        self.can_always_eat.hash(state);
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct StatusEffectInstance {
    pub effect_id: Cow<'static, str>,
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub show_particles: bool,
    pub show_icon: bool,
}

/// The full ID of the effect, which can be saved without its namespace.
fn effect_id(compound: &NbtCompound) -> Option<Cow<'static, str>> {
    let id = compound.get_string("id")?;
    let effect = StatusEffect::from_name(id.strip_prefix("minecraft:").unwrap_or(id))?;
    Some(Cow::Borrowed(effect.minecraft_name))
}

impl StatusEffectInstance {
    pub fn read_data(nbt: &NbtTag) -> Option<Self> {
        let compound = nbt.extract_compound()?;
        let effect_id = effect_id(compound)?;
        // An unsigned byte. Puffkin used to save it as an int.
        let amplifier = compound
            .get("amplifier")
            .map_or(Some(0), NbtTag::as_numeric_int)?;
        let amplifier = i32::from(amplifier as u8);
        let duration = compound
            .get("duration")
            .map_or(Some(0), NbtTag::as_numeric_int)?;
        let ambient = compound
            .get("ambient")
            .map_or(Some(false), NbtTag::extract_bool)?;
        let show_particles = compound
            .get("show_particles")
            .map_or(Some(true), NbtTag::extract_bool)?;
        let show_icon = compound
            .get("show_icon")
            .map_or(Some(show_particles), NbtTag::extract_bool)?;
        Some(Self {
            effect_id,
            amplifier,
            duration,
            ambient,
            show_particles,
            show_icon,
        })
    }

    pub fn as_nbt(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        compound.put_string("id", self.effect_id.to_string());
        if self.amplifier != 0 {
            compound.put_byte("amplifier", self.amplifier as i8);
        }
        put_unless_default(&mut compound, "duration", self.duration, 0);
        put_unless_default(&mut compound, "ambient", self.ambient, false);
        put_unless_default(&mut compound, "show_particles", self.show_particles, true);
        compound.put_bool("show_icon", self.show_icon);
        NbtTag::Compound(compound)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConsumeAnimation {
    None,
    Eat,
    Drink,
    Block,
    Bow,
    Spear,
    Crossbow,
    Spyglass,
    Horn,
    Brush,
}

impl ConsumeAnimation {
    #[must_use]
    pub const fn to_str(&self) -> &'static str {
        match self {
            ConsumeAnimation::None => "none",
            ConsumeAnimation::Eat => "eat",
            ConsumeAnimation::Drink => "drink",
            ConsumeAnimation::Block => "block",
            ConsumeAnimation::Bow => "bow",
            ConsumeAnimation::Spear => "spear",
            ConsumeAnimation::Crossbow => "crossbow",
            ConsumeAnimation::Spyglass => "spyglass",
            ConsumeAnimation::Horn => "horn",
            ConsumeAnimation::Brush => "brush",
        }
    }
}
impl TryFrom<i32> for ConsumeAnimation {
    type Error = ();
    fn try_from(value: i32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::Eat),
            2 => Ok(Self::Drink),
            3 => Ok(Self::Block),
            4 => Ok(Self::Bow),
            5 => Ok(Self::Spear),
            6 => Ok(Self::Crossbow),
            7 => Ok(Self::Spyglass),
            8 => Ok(Self::Horn),
            9 => Ok(Self::Brush),
            _ => Err(()),
        }
    }
}
impl FromStr for ConsumeAnimation {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "none" => Ok(Self::None),
            "eat" => Ok(Self::Eat),
            "drink" => Ok(Self::Drink),
            "block" => Ok(Self::Block),
            "bow" => Ok(Self::Bow),
            "spear" => Ok(Self::Spear),
            "crossbow" => Ok(Self::Crossbow),
            "spyglass" => Ok(Self::Spyglass),
            "horn" => Ok(Self::Horn),
            "brush" => Ok(Self::Brush),
            _ => Err(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConsumeEffect {
    ApplyEffects((Cow<'static, [StatusEffectInstance]>, f32)),
    RemoveEffects(IDSet<StatusEffect>),
    ClearAllEffects,
    TeleportRandomly(f32),
    PlaySound(IdOr<SoundEvent>),
}
impl Hash for ConsumeEffect {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.to_str().hash(state);
        match self {
            ConsumeEffect::ApplyEffects(tuple) => {
                tuple.0.hash(state);
                unsafe { (*(&raw const tuple.1).cast::<u32>()).hash(state) };
            }
            ConsumeEffect::RemoveEffects(status_effect_instances) => {
                status_effect_instances.hash(state)
            }
            ConsumeEffect::ClearAllEffects => (),
            ConsumeEffect::TeleportRandomly(dst) => unsafe {
                (*(&raw const dst).cast::<u32>()).hash(state)
            },
            ConsumeEffect::PlaySound(id_or) => id_or.hash(state),
        }
    }
}
impl ConsumeEffect {
    const DEFAULT_DIAMETER: f32 = 16.0;

    pub fn to_str(&self) -> &str {
        match self {
            ConsumeEffect::ApplyEffects(_) => "apply_effects",
            ConsumeEffect::RemoveEffects(_) => "remove_effects",
            ConsumeEffect::ClearAllEffects => "clear_all_effects",
            ConsumeEffect::TeleportRandomly(_) => "teleport_randomly",
            ConsumeEffect::PlaySound(_) => "play_sound",
        }
    }
    pub fn registry_id(&self) -> u8 {
        match self {
            ConsumeEffect::ApplyEffects(_) => 0,
            ConsumeEffect::RemoveEffects(_) => 1,
            ConsumeEffect::ClearAllEffects => 2,
            ConsumeEffect::TeleportRandomly(_) => 3,
            ConsumeEffect::PlaySound(_) => 4,
        }
    }
    pub fn read_data(nbt: &NbtTag) -> Option<Self> {
        let compound = nbt.extract_compound()?;
        let r#type = compound.get_string("type")?;
        match r#type.strip_prefix("minecraft:").unwrap_or(r#type) {
            "remove_effects" => {
                let idset = IDSet::read(compound.get("effects")?)?;
                Some(Self::RemoveEffects(idset))
            }
            "clear_all_effects" => Some(Self::ClearAllEffects),
            "teleport_randomly" => {
                let dst = compound
                    .get("diameter")
                    .map_or(Some(Self::DEFAULT_DIAMETER), NbtTag::as_numeric_float)
                    .filter(|value| value.is_finite())?;
                Some(Self::TeleportRandomly(dst))
            }
            "play_sound" => {
                let sound = get_idor(compound, "sound", Sound::EntityGenericEat);
                Some(Self::PlaySound(sound))
            }
            "apply_effects" => {
                let probability = compound
                    .get("probability")
                    .map_or(Some(1.0), NbtTag::as_numeric_float)
                    .filter(|value| value.is_finite())?;
                let effects_vec: Vec<StatusEffectInstance> = compound
                    .get_list("effects")?
                    .iter()
                    .filter_map(StatusEffectInstance::read_data)
                    .collect();
                let effects: Cow<'static, [StatusEffectInstance]> = Cow::Owned(effects_vec);
                Some(Self::ApplyEffects((effects, probability)))
            }
            _ => None,
        }
    }
    pub fn as_nbt(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        compound.put_string("type", format!("minecraft:{}", self.to_str()));
        match self {
            ConsumeEffect::ApplyEffects(data) => {
                let nbt_arr = data.0.iter().map(|x| x.as_nbt()).collect();
                compound.put_list("effects", nbt_arr);
                put_unless_default(&mut compound, "probability", data.1, 1.0);
            }
            ConsumeEffect::RemoveEffects(idset) => idset.write(&mut compound, "effects"),
            ConsumeEffect::ClearAllEffects => (),
            ConsumeEffect::TeleportRandomly(dst) => {
                put_unless_default(&mut compound, "diameter", *dst, Self::DEFAULT_DIAMETER);
            }
            ConsumeEffect::PlaySound(id_or) => {
                put_idor(&mut compound, "sound", id_or);
            }
        }
        NbtTag::Compound(compound)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConsumableImpl {
    pub consume_seconds: f32,
    pub animation: ConsumeAnimation,
    pub sound_event: Option<IdOr<SoundEvent>>,
    pub consume_particles: bool,
    pub effects: Cow<'static, [ConsumeEffect]>,
}
impl ConsumableImpl {
    const DEFAULT_CONSUME_SECONDS: f32 = 1.6;

    pub const fn new(
        consume_seconds: f32,
        animation: ConsumeAnimation,
        sound_event: Option<IdOr<SoundEvent>>,
        consume_particles: bool,
        effects: Cow<'static, [ConsumeEffect]>,
    ) -> Self {
        Self {
            consume_seconds,
            animation,
            sound_event,
            consume_particles,
            effects,
        }
    }
    #[must_use]
    pub fn consume_ticks(&self) -> i32 {
        (self.consume_seconds * 20.0) as i32
    }

    #[must_use]
    pub fn should_emit_particles_and_sounds(&self, use_item_remaining_ticks: i32) -> bool {
        let item_used_for_ticks = self.consume_ticks() - use_item_remaining_ticks;
        let wait_ticks_before_use_effects = (self.consume_ticks() as f32 * 0.218_75) as i32;
        item_used_for_ticks > wait_ticks_before_use_effects && use_item_remaining_ticks % 4 == 0
    }
    pub fn read_data(data: &NbtTag) -> Option<Self> {
        let compound = data.extract_compound()?;
        let consume_seconds = compound
            .get_numeric_float("consume_seconds")
            .unwrap_or(Self::DEFAULT_CONSUME_SECONDS);
        if !(0.0..=f32::MAX).contains(&consume_seconds) {
            return None;
        }
        let animation = match compound.get_string("animation") {
            Some(animation) => animation.parse::<ConsumeAnimation>().ok()?,
            None => ConsumeAnimation::Eat,
        };
        let sound_event = get_optional_idor(compound, "sound");
        let consume_particles = compound.get_bool("has_consume_particles").unwrap_or(true);
        let opt_list = compound.get_list("on_consume_effects");
        let effects: Cow<'static, [ConsumeEffect]> = if let Some(effect_list) = opt_list {
            effect_list
                .iter()
                .filter_map(ConsumeEffect::read_data)
                .collect()
        } else {
            Cow::Borrowed(&[])
        };
        Some(Self {
            consume_seconds,
            animation,
            sound_event,
            consume_particles,
            effects,
        })
    }
}
impl DataComponentImpl for ConsumableImpl {
    fn write_data(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        put_unless_default(
            &mut compound,
            "consume_seconds",
            self.consume_seconds,
            Self::DEFAULT_CONSUME_SECONDS,
        );
        if self.animation != ConsumeAnimation::Eat {
            compound.put_string("animation", self.animation.to_str().to_string());
        }
        if let Some(sound_event) = &self.sound_event {
            put_idor(&mut compound, "sound", sound_event);
        }
        put_unless_default(
            &mut compound,
            "has_consume_particles",
            self.consume_particles,
            true,
        );
        if !self.effects.is_empty() {
            compound.put_list(
                "on_consume_effects",
                self.effects.iter().map(ConsumeEffect::as_nbt).collect(),
            );
        }
        NbtTag::Compound(compound)
    }
    default_impl!(Consumable);
}
impl Hash for ConsumableImpl {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        unsafe { (*(&raw const self.consume_seconds).cast::<u32>()).hash(state) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UseEffectsImpl {
    pub can_sprint: bool,
    pub interact_vibrations: bool,
    pub speed_multiplier: f32,
}
impl Default for UseEffectsImpl {
    fn default() -> Self {
        Self::DEFAULT
    }
}
impl Eq for UseEffectsImpl {}
impl Hash for UseEffectsImpl {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.can_sprint.hash(state);
        self.interact_vibrations.hash(state);
        self.speed_multiplier.to_bits().hash(state);
    }
}
impl UseEffectsImpl {
    pub const DEFAULT: Self = Self {
        can_sprint: false,
        interact_vibrations: true,
        speed_multiplier: 0.2,
    };

    pub fn read_data(data: &NbtTag) -> Option<Self> {
        let Some(compound) = data.extract_compound() else {
            return Some(Self::DEFAULT);
        };
        Some(Self {
            can_sprint: compound.get_bool("can_sprint").unwrap_or(false),
            interact_vibrations: compound.get_bool("interact_vibrations").unwrap_or(true),
            speed_multiplier: compound
                .get_numeric_float("speed_multiplier")
                .filter(|value| value.is_finite())
                .unwrap_or(0.2),
        })
    }
}
impl DataComponentImpl for UseEffectsImpl {
    fn write_data(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        let default = Self::DEFAULT;
        put_unless_default(
            &mut compound,
            "can_sprint",
            self.can_sprint,
            default.can_sprint,
        );
        put_unless_default(
            &mut compound,
            "interact_vibrations",
            self.interact_vibrations,
            default.interact_vibrations,
        );
        put_unless_default(
            &mut compound,
            "speed_multiplier",
            self.speed_multiplier,
            default.speed_multiplier,
        );
        NbtTag::Compound(compound)
    }
    default_impl!(UseEffects);
}

#[derive(Clone)]
pub struct UseRemainderImpl {
    pub remainder: Option<ItemStack>,
}
impl std::fmt::Debug for UseRemainderImpl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UseRemainderImpl")
            .field(
                "remainder",
                &self.remainder.as_ref().map(|s| s.item.registry_key),
            )
            .finish()
    }
}
impl PartialEq for UseRemainderImpl {
    fn eq(&self, other: &Self) -> bool {
        match (&self.remainder, &other.remainder) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.item_count == b.item_count && a.are_items_and_components_equal(b)
            }
            _ => false,
        }
    }
}
impl Eq for UseRemainderImpl {}
impl UseRemainderImpl {
    pub fn read_data(data: &NbtTag) -> Option<Self> {
        Some(Self {
            remainder: Some(ItemStack::read_item_stack_template(data)?),
        })
    }

    /// Mirrors vanilla's `UseRemainder.convertIntoRemainder`.
    pub fn convert_into_remainder(
        &self,
        used_stack: ItemStack,
        stack_count_before_using: u8,
        has_infinite_materials: bool,
        on_extra_created_remainder: impl FnOnce(ItemStack),
    ) -> ItemStack {
        if has_infinite_materials || used_stack.item_count >= stack_count_before_using {
            return used_stack;
        }
        let Some(remainder_stack) = self.remainder.clone() else {
            return used_stack;
        };
        if used_stack.is_empty() {
            return remainder_stack;
        }
        on_extra_created_remainder(remainder_stack);
        used_stack
    }
}
impl DataComponentImpl for UseRemainderImpl {
    fn write_data(&self) -> NbtTag {
        self.remainder.as_ref().map_or_else(
            || NbtTag::Compound(NbtCompound::new()),
            ItemStack::write_item_stack_template,
        )
    }
    default_impl!(UseRemainder);
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct VillagerFoodImpl {
    pub nutrition: i32,
}
impl VillagerFoodImpl {
    pub fn read_data(data: &NbtTag) -> Option<Self> {
        let nutrition = match data {
            NbtTag::Int(n) => *n,
            NbtTag::Compound(c) => c.get_numeric_int("nutrition")?,
            _ => return None,
        };
        Some(Self { nutrition })
    }
}
impl DataComponentImpl for VillagerFoodImpl {
    fn write_data(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        compound.put_int("nutrition", self.nutrition);
        NbtTag::Compound(compound)
    }
    default_impl!(VillagerFood);
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UseCooldownImpl {
    pub seconds: f32,
    pub cooldown_group: Option<String>,
}
impl UseCooldownImpl {
    pub fn new(seconds: f32, cooldown_group: Option<String>) -> Self {
        Self {
            seconds,
            cooldown_group,
        }
    }
    pub fn read_data(data: &NbtTag) -> Option<Self> {
        let compound = data.extract_compound()?;
        let seconds = compound.get_numeric_float("seconds")?;
        let cooldown_group = compound.get_string("cooldown_group").map(full_id);
        Some(Self {
            seconds,
            cooldown_group,
        })
    }
}
impl DataComponentImpl for UseCooldownImpl {
    fn write_data(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        compound.put_float("seconds", self.seconds);
        if let Some(group) = &self.cooldown_group {
            compound.put_string("cooldown_group", group.clone());
        }
        NbtTag::Compound(compound)
    }
    default_impl!(UseCooldown);
}
impl Eq for UseCooldownImpl {}
impl Hash for UseCooldownImpl {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.seconds.to_bits().hash(state);
        self.cooldown_group.hash(state);
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct PotionContentsImpl {
    pub potion_id: Option<i32>,
    pub custom_color: Option<i32>,
    pub custom_effects: Vec<StatusEffectInstance>,
    pub custom_name: Option<String>,
}
impl PotionContentsImpl {
    pub fn read_data(tag: &NbtTag) -> Option<Self> {
        let potion_id = |name: &str| {
            let name = name.strip_prefix("minecraft:").unwrap_or(name);
            Potion::from_name(name).map(|potion| i32::from(potion.id))
        };
        // Vanilla's codec also takes only the name of the potion.
        if let Some(name) = tag.extract_string() {
            return Some(Self {
                potion_id: Some(potion_id(name)?),
                custom_color: None,
                custom_effects: Vec::new(),
                custom_name: None,
            });
        }
        let compound = tag.extract_compound()?;
        // Puffkin used to save the number of the potion.
        let potion_id = compound
            .get_numeric_int("potion")
            .or_else(|| compound.get_string("potion").and_then(potion_id));
        let custom_color = compound.get_numeric_int("custom_color");
        let custom_name = compound.get_string("custom_name").map(|s| s.to_string());
        let custom_effects = compound
            .get_list("custom_effects")
            .map(|list| {
                list.iter()
                    .filter_map(StatusEffectInstance::read_data)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Some(Self {
            potion_id,
            custom_color,
            custom_effects,
            custom_name,
        })
    }
}
impl DataComponentImpl for PotionContentsImpl {
    fn write_data(&self) -> NbtTag {
        let mut compound = NbtCompound::new();
        if let Some(potion) = self
            .potion_id
            .and_then(|id| Potion::from_id(u8::try_from(id).ok()?))
        {
            compound.put_string("potion", format!("minecraft:{}", potion.name));
        }
        if let Some(color) = self.custom_color {
            compound.put_int("custom_color", color);
        }
        if !self.custom_effects.is_empty() {
            compound.put_list(
                "custom_effects",
                self.custom_effects
                    .iter()
                    .map(StatusEffectInstance::as_nbt)
                    .collect(),
            );
        }
        if let Some(name) = &self.custom_name {
            compound.put_string("custom_name", name.clone());
        }
        NbtTag::Compound(compound)
    }
    default_impl!(PotionContents);
}

#[derive(Clone, Debug, PartialEq)]
pub struct PotionDurationScaleImpl {
    pub scale: f32,
}
impl PotionDurationScaleImpl {
    pub fn read_data(data: &NbtTag) -> Option<Self> {
        data.as_numeric_float().map(|scale| Self { scale })
    }
}
impl DataComponentImpl for PotionDurationScaleImpl {
    fn write_data(&self) -> NbtTag {
        NbtTag::Float(self.scale)
    }
    default_impl!(PotionDurationScale);
}
impl Hash for PotionDurationScaleImpl {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.scale.to_bits().hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DataComponentImpl, PotionContentsImpl, PotionDurationScaleImpl, StatusEffectInstance,
    };
    use crate::item::Item;
    use crate::potion::Potion;
    use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

    #[test]
    fn potions_are_saved_by_name_and_old_numbers_still_load() {
        let weakness = i32::from(Potion::WEAKNESS.id);
        let mut old = NbtCompound::new();
        old.put_int("potion", weakness);
        let contents = PotionContentsImpl::read_data(&old.into()).expect("old potion");
        assert_eq!(contents.potion_id, Some(weakness));

        let mut named = NbtCompound::new();
        named.put_string("potion", "minecraft:weakness".to_owned());
        assert_eq!(contents.write_data(), named.into());

        let short = NbtTag::String("weakness".into());
        let contents = PotionContentsImpl::read_data(&short).expect("only the name");
        assert_eq!(contents.potion_id, Some(weakness));
    }

    #[test]
    fn effects_can_be_named_without_their_namespace() {
        let mut effect = NbtCompound::new();
        effect.put_string("id", "levitation".to_owned());
        let instance = StatusEffectInstance::read_data(&effect.clone().into()).expect("effect");
        assert_eq!(instance.effect_id, "minecraft:levitation");

        let mut potion = NbtCompound::new();
        potion.put_list("custom_effects", vec![effect.into()]);
        let contents = PotionContentsImpl::read_data(&potion.into()).expect("potion");
        assert_eq!(contents.custom_effects[0].effect_id, "minecraft:levitation");
    }

    #[test]
    fn potion_duration_scale_round_trips_as_a_float() {
        let scale = PotionDurationScaleImpl { scale: 0.125 };
        let encoded = scale.write_data();
        let decoded = PotionDurationScaleImpl::read_data(&encoded).expect("scale should decode");

        assert_eq!(decoded, scale);
    }

    #[test]
    fn generated_arrow_duration_scale_is_data_driven() {
        let scale = Item::TIPPED_ARROW
            .components
            .iter()
            .find_map(|(id, component)| {
                (*id == crate::data_component::DataComponent::PotionDurationScale)
                    .then(|| component.as_any().downcast_ref::<PotionDurationScaleImpl>())
                    .flatten()
            })
            .expect("tipped arrows should have a duration scale");

        assert_eq!(scale.scale, 0.125);
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct SuspiciousStewEffect {
    pub effect: Cow<'static, str>,
    pub duration: i32,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct SuspiciousStewEffectsImpl {
    pub effects: Cow<'static, [SuspiciousStewEffect]>,
}
impl SuspiciousStewEffectsImpl {
    /// Vanilla `SuspiciousStewEffects.DEFAULT_DURATION`.
    const DEFAULT_DURATION: i32 = 160;

    pub const EMPTY: Self = Self {
        effects: Cow::Borrowed(&[]),
    };

    pub fn read_data(data: &NbtTag) -> Option<Self> {
        Some(Self {
            effects: Cow::Owned(
                data.extract_list()?
                    .iter()
                    .filter_map(|tag| {
                        let effect = tag.extract_compound()?;
                        Some(SuspiciousStewEffect {
                            effect: Cow::Owned(full_id(effect.get_string("id")?)),
                            duration: effect
                                .get_numeric_int("duration")
                                .unwrap_or(Self::DEFAULT_DURATION),
                        })
                    })
                    .collect(),
            ),
        })
    }
}
impl DataComponentImpl for SuspiciousStewEffectsImpl {
    fn write_data(&self) -> NbtTag {
        NbtTag::List(
            self.effects
                .iter()
                .map(|effect| {
                    let mut nbt = NbtCompound::new();
                    nbt.put_string("id", effect.effect.to_string());
                    put_unless_default(
                        &mut nbt,
                        "duration",
                        effect.duration,
                        Self::DEFAULT_DURATION,
                    );
                    NbtTag::Compound(nbt)
                })
                .collect(),
        )
    }
    default_impl!(SuspiciousStewEffects);
}
