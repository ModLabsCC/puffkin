use std::sync::Arc;

use puffkin_data::entity::EntityType;
use puffkin_data::loaded_tags::HolderSet;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::math::wrap_degrees;
use puffkin_util::random::RandomSource;
use uuid::Uuid;

use crate::entity::lightning::LightningBoltEntity;
use crate::entity::mob::spawn::{EntitySpawnReason, finalize_spawn};
use crate::entity::player::Player;
use crate::entity::{Entity, EntityBase};
use crate::world::World;

/// Enchantment entity effect that summons an entity (such as lightning) at a given position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummonEntityEffect {
    pub entity_types: HolderSet,
    pub join_team: bool,
}

impl SummonEntityEffect {
    #[must_use]
    pub const fn new(entity_types: HolderSet, join_team: bool) -> Self {
        Self {
            entity_types,
            join_team,
        }
    }

    #[must_use]
    pub fn select_random_entity_type(&self, random: &RandomSource) -> Option<&'static EntityType> {
        EntityType::from_raw(*random.choose(&self.entity_types.ids())?)
    }

    /// Applies the summon entity effect at the given position in the world.
    pub fn apply(
        &self,
        world: &Arc<World>,
        position: Vector3<f64>,
        owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
    ) -> Option<Arc<dyn EntityBase>> {
        let block_pos = BlockPos::floored_v(position);
        if !world.is_in_build_limit(block_pos) {
            return None;
        }

        let entity_type = self.select_random_entity_type(world.random())?;
        let spawned =
            crate::entity::r#type::from_type(entity_type, position, world, Uuid::new_v4());
        let yaw = wrap_degrees(world.random().next_f32() * 360.0);
        spawned.get_entity().set_rotation(yaw, 0.0);
        finalize_spawn(&spawned, world, EntitySpawnReason::Triggered, None);

        if let Some(bolt) = spawned.cast_any().downcast_ref::<LightningBoltEntity>()
            && let Some(player) = owner
        {
            bolt.set_cause(Some(player));
        }

        if self.join_team
            && let Some(entity) = entity.and_then(|entity| world.get_entity_by_id(entity.entity_id))
            && let Some(team) = entity.get_team_name()
        {
            spawned.get_entity().join_team(&team);
        }

        world.spawn_entity(spawned.clone());
        Some(spawned)
    }
}

impl super::EnchantmentEntityEffectExt for SummonEntityEffect {
    fn apply(
        &self,
        world: &Arc<World>,
        _enchantment_level: i32,
        owner: Option<&Arc<Player>>,
        entity: Option<&Entity>,
        position: Vector3<f64>,
    ) {
        let _ = self.apply(world, position, owner, entity);
    }
}
