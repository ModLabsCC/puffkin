use crate::block::common::campfire;
use crate::entity::projectile::owner::ProjectileOwner;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};

use crate::{
    block::common::candles,
    entity::{
        Entity, EntityBase,
        projectile::{ProjectileHit, ThrownItemEntity},
    },
    server::Server,
    world::{World, game_event::GameEventContext},
};
use puffkin_data::block_properties::{
    CampfireLikeProperties, CandleCakeProperties, CandleLikeProperties,
};
use puffkin_data::game_event::GameEvent;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::world::WorldEvent;
use puffkin_data::{BlockDirection, HorizontalFacingExt};
use puffkin_protocol::java::client::play::CWorldEvent;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::math::{boundingbox::BoundingBox, vector2::Vector2};
use puffkin_util::math::{position::BlockPos, vector2::to_chunk_pos};
use puffkin_world::world::BlockFlags;

const GRAVITY: f64 = 0.05;

pub struct SplashPotionEntity {
    pub thrown: ThrownItemEntity,
    pub item_stack: RwLock<ItemStack>,
}

impl SplashPotionEntity {
    pub fn new(entity: Entity) -> Self {
        entity.set_velocity(Vector3::new(0.0, 0.1, 0.0));
        let thrown = ThrownItemEntity {
            entity,
            owner: ProjectileOwner::none(),
            gravity: GRAVITY,
        };

        Self {
            thrown,
            item_stack: RwLock::new(ItemStack::new(1, &puffkin_data::item::Item::SPLASH_POTION)),
        }
    }

    pub fn new_shot(entity: Entity, shooter: &Entity) -> Self {
        let thrown = ThrownItemEntity::new(entity, shooter, GRAVITY);
        thrown.entity.set_velocity(Vector3::new(0.0, 0.1, 0.0));
        Self {
            thrown,
            item_stack: RwLock::new(ItemStack::new(1, &puffkin_data::item::Item::SPLASH_POTION)),
        }
    }

    pub fn set_item_stack(&self, item_stack: ItemStack) {
        let mut write = self
            .item_stack
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *write = item_stack;
    }
}

const SPLASH_RANGE_SQ: f64 = 16.0;

/// The break sound is its own world event, separate from the particles, and a silent potion skips it.
pub(crate) fn play_break_sound(
    entity: &Entity,
    world: &World,
    has_instant: bool,
    block_pos: BlockPos,
) {
    if entity.silent.load(Ordering::Relaxed) {
        return;
    }
    let sound = if has_instant {
        WorldEvent::SoundInstantPotionSplash
    } else {
        WorldEvent::SoundSpellPotionSplash
    };
    world.sync_world_event(sound, block_pos, 0);
}

fn potion_has_tag(stack: &ItemStack, tag: puffkin_data::tag::Tag) -> bool {
    stack
        .get_data_component::<puffkin_data::data_component_impl::PotionContentsImpl>()
        .and_then(|contents| contents.potion_id)
        .and_then(|id| u8::try_from(id).ok())
        .and_then(puffkin_data::potion::Potion::from_id)
        .is_some_and(|potion| {
            tag.values().contains(potion.name) || tag.contains(u16::from(potion.id))
        })
}

pub(crate) fn hurts_water_sensitive_entities(stack: &ItemStack) -> bool {
    potion_has_tag(
        stack,
        puffkin_data::tag::Potion::MINECRAFT_HURTS_WATER_SENSITIVE_ENTITIES,
    )
}

fn rehydrates_axolotls(stack: &ItemStack) -> bool {
    potion_has_tag(
        stack,
        puffkin_data::tag::Potion::MINECRAFT_REHYDRATES_AXOLOTLS,
    )
}

pub(crate) fn rehydrate_axolotls_around(
    world: &Arc<crate::world::World>,
    stack: &ItemStack,
    search_box: &BoundingBox,
) {
    if !rehydrates_axolotls(stack) {
        return;
    }
    for entity in world.get_all_at_box(search_box) {
        if let Some(axolotl) = entity
            .cast_any()
            .downcast_ref::<crate::entity::passive::axolotl::AxolotlEntity>()
        {
            axolotl.rehydrate();
        }
    }
}

/// Vanilla `AbstractThrownPotion.onHitBlock`: water puts out the fires around the hit face.
pub(crate) fn douse_fires_around(
    potion: &dyn EntityBase,
    world: &Arc<World>,
    stack: &ItemStack,
    hit: &ProjectileHit,
    owner: Option<&dyn EntityBase>,
) {
    let ProjectileHit::Block { pos, face, .. } = hit else {
        return;
    };
    if !potion_has_tag(stack, tag::Potion::MINECRAFT_DOUSES_FIRE) {
        return;
    }
    let effect_pos = pos.offset(face.to_offset());
    douse_fire(potion, world, &effect_pos, owner);
    douse_fire(potion, world, pos, owner);
    for direction in BlockDirection::horizontal() {
        douse_fire(
            potion,
            world,
            &effect_pos.offset(direction.to_block_direction().to_offset()),
            owner,
        );
    }
}

/// Vanilla `AbstractThrownPotion.douseFire`.
fn douse_fire(
    potion: &dyn EntityBase,
    world: &Arc<World>,
    pos: &BlockPos,
    owner: Option<&dyn EntityBase>,
) {
    let state_id = world.get_block_state_id(pos);
    let block = state_id.to_block();
    if block.has_tag(&tag::Block::MINECRAFT_FIRE) {
        world.break_block_if_state(
            pos,
            state_id,
            BlockFlags::NOTIFY_ALL | BlockFlags::SKIP_DROPS,
            Some(potion),
        );
    } else if block.has_tag(&tag::Block::MINECRAFT_CANDLES) {
        let mut candle = CandleLikeProperties::from_state_id(state_id);
        if candle.lit {
            candle.lit = false;
            candles::extinguish(world, pos, candle.to_state_id(block));
        }
    } else if block.has_tag(&tag::Block::MINECRAFT_CANDLE_CAKES) {
        let mut cake = CandleCakeProperties::from_state_id(state_id);
        if cake.lit {
            cake.lit = false;
            candles::extinguish(world, pos, cake.to_state_id(block));
        }
    } else if campfire::is_lit_campfire(block, state_id) {
        world.sync_world_event(WorldEvent::SoundExtinguishFire, *pos, 0);
        world.emit_game_event_with_context(
            GameEvent::BlockChange.name(),
            pos.to_centered_f64(),
            &GameEventContext::new(owner, None),
        );
        let mut campfire = CampfireLikeProperties::from_state_id(state_id);
        campfire.lit = false;
        world.set_block_state(pos, campfire.to_state_id(block), BlockFlags::NOTIFY_ALL);
    }
}

/// Hurts water sensitive entities and puts out burning ones within splash range.
pub(crate) fn affect_entities_around(
    potion: &dyn EntityBase,
    world: &Arc<crate::world::World>,
    stack: &ItemStack,
    owner: Option<&dyn EntityBase>,
) {
    let hurts_water_sensitive = hurts_water_sensitive_entities(stack);
    let extinguishes = potion_has_tag(
        stack,
        puffkin_data::tag::Potion::MINECRAFT_EXTINGUISHES_ENTITIES,
    );
    if !hurts_water_sensitive && !extinguishes {
        return;
    }
    let potion_entity = potion.get_entity();
    let potion_pos = potion_entity.pos.load();
    let search_box = potion_entity.bounding_box.load().expand(4.0, 2.0, 4.0);
    for entity in world.get_all_at_box(&search_box) {
        if entity.get_living_entity().is_none()
            || !(entity.is_sensitive_to_water() || entity.is_on_fire())
            || entity
                .get_entity()
                .pos
                .load()
                .squared_distance_to_vec(&potion_pos)
                >= SPLASH_RANGE_SQ
        {
            continue;
        }
        if hurts_water_sensitive && entity.is_sensitive_to_water() {
            entity.damage_with_context(
                entity.as_ref(),
                1.0,
                puffkin_data::damage::DamageType::INDIRECT_MAGIC,
                None,
                Some(potion),
                owner,
            );
        }
        // Health counts, so a target the water just killed isn't put out.
        if extinguishes
            && entity.is_on_fire()
            && entity
                .get_living_entity()
                .is_some_and(crate::entity::living::LivingEntity::is_alive)
        {
            entity.extinguish_fire();
        }
    }
}

impl EntityBase for SplashPotionEntity {
    fn hurt_knockback_direction(&self, hurt: &Entity) -> Option<(f64, f64)> {
        super::knockback_away_from(self.get_entity(), hurt)
    }

    fn get_projectile_owner(&self) -> Option<&ProjectileOwner> {
        Some(&self.thrown.owner)
    }

    fn init_data_tracker(&self) {
        let entity = self.get_entity();
        let stack = self
            .item_stack
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        // Sync the item stack
        entity.set_synced_data(
            puffkin_data::tracked_data::splash_potion::ITEM_STACK,
            puffkin_protocol::codec::item_stack_seralizer::ItemStackSerializer::from(stack.clone()),
        );
    }

    fn tick(&self, caller: &dyn EntityBase, server: &Server) {
        self.thrown.process_tick(caller, server);
    }

    fn get_entity(&self) -> &Entity {
        self.thrown.get_entity()
    }

    fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
        None
    }
    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    #[allow(clippy::too_many_lines)]
    fn on_hit(&self, hit: crate::entity::projectile::ProjectileHit) {
        let world = self.get_entity().world.load();
        let hit_pos = hit.hit_pos();

        let stack = self
            .item_stack
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let owner = self.thrown.owner.get(&world);
        douse_fires_around(self, &world, &stack, &hit, owner.as_deref());

        // Send impact entity status (plays break particles)
        world.send_entity_status(
            self.get_entity(),
            puffkin_data::entity::EntityStatus::Death,
            puffkin_protocol::bedrock::server::actor_event::ActorEventID::Death,
        );

        let effects = crate::item::potion::PotionContents::read_potion_effects(&stack);

        // Calculate color: custom_color if present, else blend of effects, else default water color
        let mut color = 0x385dc6; // default water-like color
        if let Some(pc) =
            stack.get_data_component::<puffkin_data::data_component_impl::PotionContentsImpl>()
        {
            if let Some(c) = pc.custom_color {
                color = c;
            } else if !effects.is_empty() {
                let mut r_sum = 0.0;
                let mut g_sum = 0.0;
                let mut b_sum = 0.0;
                let count = effects.len() as f32;
                for (eff, _, _, _, _, _) in &effects {
                    let c = eff.color;
                    r_sum += ((c >> 16) & 0xFF) as f32;
                    g_sum += ((c >> 8) & 0xFF) as f32;
                    b_sum += (c & 0xFF) as f32;
                }
                let r = (r_sum / count) as i32;
                let g = (g_sum / count) as i32;
                let b = (b_sum / count) as i32;
                color = (r << 16) | (g << 8) | b;
            }
        } else if !effects.is_empty() {
            let mut r_sum = 0.0;
            let mut g_sum = 0.0;
            let mut b_sum = 0.0;
            let count = effects.len() as f32;
            for (eff, _, _, _, _, _) in &effects {
                let c = eff.color;
                r_sum += ((c >> 16) & 0xFF) as f32;
                g_sum += ((c >> 8) & 0xFF) as f32;
                b_sum += (c & 0xFF) as f32;
            }
            let r = (r_sum / count) as i32;
            let g = (g_sum / count) as i32;
            let b = (b_sum / count) as i32;
            color = (r << 16) | (g << 8) | b;
        }

        // Play splash particles
        let has_instant = effects.iter().any(|(e, _, _, _, _, _)| {
            e.id == puffkin_data::effect::StatusEffect::INSTANT_DAMAGE.id
                || e.id == puffkin_data::effect::StatusEffect::INSTANT_HEALTH.id
        });
        let event_id = if has_instant { 2007 } else { 2002 };

        // Convert hit_pos to BlockPos
        let block_pos = BlockPos(Vector3::new(
            hit_pos.x.floor() as i32,
            hit_pos.y.floor() as i32,
            hit_pos.z.floor() as i32,
        ));
        world.broadcast_to_chunk(
            to_chunk_pos(&Vector2::new(block_pos.0.x, block_pos.0.z)),
            &CWorldEvent::new(event_id, block_pos, color, false),
        );
        play_break_sound(self.get_entity(), &world, has_instant, block_pos);

        let search_box = self.get_entity().bounding_box.load().expand(4.0, 2.0, 4.0);
        rehydrate_axolotls_around(&world, &stack, &search_box);
        affect_entities_around(self, &world, &stack, owner.as_deref());

        // If no effects, just splash (like water bottles)
        if effects.is_empty() {
            return;
        }

        let radius = 4.0f64;
        let min = Vector3::new(hit_pos.x - radius, hit_pos.y - radius, hit_pos.z - radius);
        let max = Vector3::new(hit_pos.x + radius, hit_pos.y + radius, hit_pos.z + radius);
        let aabb = BoundingBox::new(min, max);

        // Gather entity and player candidates
        let mut candidates = world.get_entities_at_box(&aabb);
        let players = world.get_players_at_box(&aabb);
        for p in players {
            candidates.push(p as Arc<dyn EntityBase>);
        }

        let mut affected: Vec<(Arc<dyn EntityBase>, f32)> = Vec::new();
        for cand in candidates {
            if cand.get_living_entity().is_some() {
                let pos = cand.get_entity().pos.load();
                let dx = pos.x - hit_pos.x;
                let dy = pos.y - hit_pos.y;
                let dz = pos.z - hit_pos.z;
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                if dist <= radius {
                    let scale = (1.0f32 - (dist as f32 / radius as f32)).max(0.0);
                    affected.push((cand, scale));
                }
            }
        }

        let affected_ids: Vec<i32> = affected
            .iter()
            .map(|(c, _)| c.get_entity().entity_id)
            .collect();
        if let Some(server) = world.server.upgrade() {
            let mut event =
                crate::plugin::api::events::entity::potion_splash::PotionSplashEvent::new(
                    self.get_entity().entity_id,
                    block_pos,
                    stack.item.registry_key.to_string(),
                    affected_ids,
                );
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
            affected.retain(|(c, _)| event.affected_entities.contains(&c.get_entity().entity_id));
        }

        let effect_source: &dyn crate::entity::EntityBase = owner.as_deref().unwrap_or(self);
        for (cand, scale) in affected {
            if let Some(living) = cand.get_living_entity() {
                crate::item::potion::PotionContents::apply_effects_to(
                    living,
                    effects.clone(),
                    scale,
                    crate::item::potion::PotionApplicationSource::Normal,
                    Some(crate::entity::living::EffectSource {
                        direct: self,
                        owner: owner.as_deref(),
                    }),
                    Some(effect_source),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use puffkin_data::{
        data_component::DataComponent, data_component_impl::PotionContentsImpl, entity::EntityType,
        item::Item, potion::Potion,
    };

    use super::*;
    use crate::entity::passive::axolotl::AxolotlEntity;
    use crate::test_support::world;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn potion_stack(potion: &Potion) -> ItemStack {
        ItemStack::new_with_component(
            1,
            &Item::SPLASH_POTION,
            vec![(
                DataComponent::PotionContents,
                Some(Box::new(PotionContentsImpl {
                    potion_id: Some(i32::from(potion.id)),
                    custom_color: None,
                    custom_effects: Vec::new(),
                    custom_name: None,
                }) as Box<_>),
            )],
        )
    }

    fn axolotl_at(world: &Arc<crate::world::World>, x: f64, y: f64) -> Arc<AxolotlEntity> {
        let axolotl = AxolotlEntity::new(Entity::new(
            world.clone(),
            Vector3::new(x, y, 0.0),
            &EntityType::AXOLOTL,
        ));
        axolotl
            .get_entity()
            .air_supply
            .store(100, Ordering::Relaxed);
        world.spawn_entity(axolotl.clone());
        axolotl
    }

    #[tokio::test]
    async fn a_thrown_water_potion_rehydrates_the_axolotls_it_lands_next_to() -> TestResult {
        let folder = tempfile::tempdir()?;
        let world = world(&folder);
        let throw = |stack: ItemStack| {
            let potion = SplashPotionEntity::new(Entity::new(
                world.clone(),
                Vector3::new(0.0, 64.0, 0.0),
                &EntityType::SPLASH_POTION,
            ));
            *potion
                .item_stack
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = stack;
            potion.on_hit(crate::entity::projectile::ProjectileHit::Block {
                pos: BlockPos(Vector3::new(0, 63, 0)),
                face: puffkin_data::BlockDirection::Up,
                hit_pos: Vector3::new(0.0, 64.0, 0.0),
                normal: Vector3::new(0.0, 1.0, 0.0),
                world_border: false,
            });
        };
        let air =
            |axolotl: &Arc<AxolotlEntity>| axolotl.get_entity().air_supply.load(Ordering::Relaxed);
        let near = axolotl_at(&world, 2.0, 64.0);
        let far = axolotl_at(&world, 9.0, 64.0);

        throw(potion_stack(&Potion::AWKWARD));
        let awkward = (air(&near), air(&far));
        throw(potion_stack(&Potion::WATER));
        let water = (air(&near), air(&far));
        near.get_entity().air_supply.store(100, Ordering::Relaxed);
        let lingering = super::super::lingering_potion::LingeringPotionEntity::new(Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::LINGERING_POTION,
        ));
        lingering.set_item_stack(potion_stack(&Potion::WATER));
        lingering.on_hit(crate::entity::projectile::ProjectileHit::Block {
            pos: BlockPos(Vector3::new(0, 63, 0)),
            face: puffkin_data::BlockDirection::Up,
            hit_pos: Vector3::new(0.0, 64.0, 0.0),
            normal: Vector3::new(0.0, 1.0, 0.0),
            world_border: false,
        });
        let lingering_water = (air(&near), air(&far));
        world.level.shutdown().await;

        assert_eq!(awkward, (100, 100));
        assert_eq!(water, (1900, 100));
        assert_eq!(lingering_water, (1900, 100));
        Ok(())
    }
}
