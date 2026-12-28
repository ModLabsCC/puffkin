use std::sync::Arc;

use puffkin_data::sound::Sound;
use puffkin_util::math::float_provider::FloatProvider;
use puffkin_util::math::vector3::Vector3;

use super::EnchantmentEntityEffectExt;
use crate::entity::Entity;
use crate::entity::player::Player;
use crate::world::World;

#[derive(Clone, Debug, PartialEq)]
pub struct PlaySound {
    pub sounds: &'static [&'static str],
    pub volume: FloatProvider,
    pub pitch: FloatProvider,
}

impl PlaySound {
    #[must_use]
    pub const fn new(
        sounds: &'static [&'static str],
        volume: FloatProvider,
        pitch: FloatProvider,
    ) -> Self {
        Self {
            sounds,
            volume,
            pitch,
        }
    }
}

impl EnchantmentEntityEffectExt for PlaySound {
    fn apply(
        &self,
        world: &Arc<World>,
        enchantment_level: i32,
        _owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        position: Vector3<f64>,
    ) {
        let Some(entity) = entity else {
            return;
        };
        if entity.is_silent() {
            return;
        }
        let volume = self.volume.get(&mut &entity.random);
        let pitch = self.pitch.get(&mut &entity.random);
        let index = usize::try_from(enchantment_level.saturating_sub(1))
            .unwrap_or(0)
            .min(self.sounds.len().saturating_sub(1));
        let Some(name) = self.sounds.get(index) else {
            return;
        };
        let category = world
            .get_entity_by_id(entity.entity_id)
            .map_or(entity.entity_type.sound_source, |base| base.sound_source());
        match Sound::from_name(name.strip_prefix("minecraft:").unwrap_or(name)) {
            Some(sound) => world.play_sound_fine(sound, category, &position, volume, pitch),
            None => world.play_custom_sound(name, category, &position, volume, pitch),
        }
    }
}
