use crate::entity::projectile::{
    ProjectileHit, ThrownItemEntity, get_hit_result_on_move_vector, hit_target_or_deflect_self,
    owner::ProjectileOwner, update_rotation,
};
use crate::{
    entity::{Entity, EntityBase, block_effects::InsideBlockEffects},
    server::Server,
    world::{World, game_event::GameEventContext},
};
use puffkin_data::damage::DamageType;
use puffkin_data::data_component_impl::FireworksImpl;
use puffkin_data::entity::EntityStatus;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::bedrock::server::actor_event::ActorEventID;
use puffkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
use puffkin_protocol::codec::optional_int::OptionalInt;
use puffkin_util::{
    math::vector3::Vector3,
    random::{RandomGenerator, RandomImpl, get_seed, xoroshiro128::Xoroshiro},
};
use puffkin_world::clip::{ClipBlock, ClipContext, ClipFluid};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, AtomicI32, Ordering},
};

const GRAVITY: f64 = 0.0;
/// How far the explosion reaches.
const EXPLOSION_RADIUS: f64 = 5.0;

pub struct FireworkRocketEntity {
    pub entity: ThrownItemEntity,
    life: AtomicI32,
    life_time: AtomicI32,
    item_stack: RwLock<ItemStack>,
    attached_to_entity: Option<i32>,
    shot_at_angle: AtomicBool,
}

impl FireworkRocketEntity {
    /// A rocket that explodes in its first tick unless its data says otherwise.
    #[must_use]
    pub fn new(entity: Entity) -> Self {
        Self {
            entity: ThrownItemEntity {
                entity,
                owner: ProjectileOwner::none(),
                gravity: GRAVITY,
            },
            life: AtomicI32::new(0),
            life_time: AtomicI32::new(0),
            item_stack: RwLock::new(ItemStack::new(1, &Item::FIREWORK_ROCKET)),
            attached_to_entity: None,
            shot_at_angle: AtomicBool::new(false),
        }
    }

    /// A rocket that flies up by itself.
    #[must_use]
    pub fn new_with_stack(entity: Entity, stack: ItemStack) -> Self {
        let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(get_seed()));
        let flight_count = 1 + stack
            .get_data_component::<FireworksImpl>()
            .map_or(0, |fireworks| fireworks.flight_duration);
        entity.velocity.store(Vector3::new(
            random.next_triangular(0.0, 0.002_297),
            0.05,
            random.next_triangular(0.0, 0.002_297),
        ));
        let life_time = 10 * flight_count + random.next_bounded_i32(6) + random.next_bounded_i32(7);

        let mut rocket = Self::new(entity);
        rocket.life_time = life_time.into();
        rocket.item_stack = RwLock::new(stack);
        rocket
    }

    #[must_use]
    pub fn new_with_owner(entity: Entity, owner: &Entity, stack: ItemStack) -> Self {
        let mut rocket = Self::new_with_stack(entity, stack);
        rocket.entity.owner = ProjectileOwner::new(Some(owner));
        rocket
    }

    /// A rocket that carries its shooter along while they glide.
    #[must_use]
    pub fn new_shot_with_stack(entity: Entity, shooter: &Entity, stack: ItemStack) -> Self {
        let mut rocket = Self::new_with_owner(entity, shooter, stack);
        rocket.attached_to_entity = Some(shooter.entity_id);
        rocket
    }

    #[must_use]
    pub fn new_shot_at_angle(entity: Entity, shooter: &Entity, stack: ItemStack) -> Self {
        let rocket = Self::new_with_owner(entity, shooter, stack);
        rocket.set_shot_at_angle(true);
        rocket
    }

    pub fn set_shot_at_angle(&self, shot_at_angle: bool) {
        self.shot_at_angle.store(shot_at_angle, Ordering::Relaxed);
    }

    pub fn explode_and_remove(&self, world: &World) {
        let entity = self.get_entity();
        if let Some(server) = world.server.upgrade() {
            let mut event =
                crate::plugin::api::events::entity::firework_explode::FireworkExplodeEvent {
                    entity_id: entity.entity_id,
                    cancelled: false,
                };
            event = server.plugin_manager.fire_blocking(&server, event);
            if event.cancelled {
                return;
            }
        }
        world.send_entity_status(
            entity,
            EntityStatus::FireworksExplode,
            ActorEventID::FireworksExplode,
        );
        let owner = self.entity.owner.get(world);
        world.emit_game_event_with_context(
            GameEvent::Explode.name(),
            entity.pos.load(),
            &GameEventContext::from_source(owner.as_ref(), None),
        );
        self.deal_explosion_damage(world, owner.as_deref());

        entity.remove();
    }

    fn item_stack(&self) -> ItemStack {
        self.item_stack
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn explosion_count(&self) -> usize {
        self.item_stack()
            .get_data_component::<FireworksImpl>()
            .map_or(0, |fireworks| fireworks.explosions.len())
    }

    fn deal_explosion_damage(&self, world: &World, owner: Option<&dyn EntityBase>) {
        let explosion_count = self.explosion_count();
        if explosion_count == 0 {
            return;
        }

        let damage_amount = 5.0 + (explosion_count as f32) * 2.0;
        let entity = self.get_entity();
        let rocket_pos = entity.pos.load();
        let hurt = |target: &dyn EntityBase, damage: f32| {
            target.damage_with_context(
                target,
                damage,
                DamageType::FIREWORKS,
                Some(rocket_pos),
                Some(self),
                owner,
            );
        };

        if let Some(attached_id) = self.attached_to_entity
            && let Some(attached) = world.get_entity_by_id(attached_id)
        {
            hurt(attached.as_ref(), damage_amount);
        }

        let search_box = entity.bounding_box.load().expand_all(EXPLOSION_RADIUS);
        let mut targets = world.get_entities_at_box(&search_box);
        for player in world.get_players_at_box(&search_box) {
            targets.push(player as Arc<dyn EntityBase>);
        }

        for target in targets {
            let target_entity = target.get_entity();
            if Some(target_entity.entity_id) == self.attached_to_entity
                || target.get_living_entity().is_none()
            {
                continue;
            }
            let offset = rocket_pos - target_entity.pos.load();
            if offset.length_squared() > EXPLOSION_RADIUS * EXPLOSION_RADIUS
                || !explosion_reaches(world, rocket_pos, target_entity)
            {
                continue;
            }
            let distance = f64::from(offset.to_f32_lossy().length());
            let strength = ((EXPLOSION_RADIUS - distance) / EXPLOSION_RADIUS).sqrt() as f32;
            hurt(target.as_ref(), damage_amount * strength);
        }
    }

    fn find_hit(&self, caller: &dyn EntityBase, world: &World) -> Option<ProjectileHit> {
        get_hit_result_on_move_vector(
            caller,
            |other| self.entity.can_hit_entity(world, other),
            ClipBlock::Collider,
        )
    }

    /// Pushes a gliding `shooter` and stays at its hand.
    fn follow(&self, shooter: &dyn EntityBase, world: &World) {
        let entity = self.get_entity();
        let shooter_entity = shooter.get_entity();
        let mut offset = Vector3::default();
        if shooter_entity.is_fall_flying() {
            if !self.is_boost_cancelled(world) {
                let look = shooter_entity.rotation().to_f64();
                // Boost from the client motion, the server doesn't simulate player flight
                let movement = shooter_entity.known_movement();
                let boosted = movement + (look * 0.1 + (look * 1.5 - movement) * 0.5);
                if shooter
                    .get_player()
                    .is_some_and(|player| player.client.bedrock().is_none())
                {
                    // Java clients boost themselves.
                    shooter_entity.velocity.store(boosted);
                } else {
                    shooter_entity.set_velocity(boosted);
                }
            }
            if let Some(player) = shooter.get_player() {
                offset = player.hand_holding_item_angle(&Item::FIREWORK_ROCKET);
            }
        }
        entity.set_pos(shooter_entity.pos.load() + offset);
        entity.velocity.store(shooter_entity.velocity.load());
    }

    fn is_boost_cancelled(&self, world: &World) -> bool {
        let (Some(player), Some(server)) =
            (self.entity.owner.get_player(world), world.server.upgrade())
        else {
            return false;
        };
        let event =
            crate::plugin::api::events::player::player_elytra_boost::PlayerElytraBoostEvent {
                player,
                firework_id: self.get_entity().entity_id,
                cancelled: false,
            };
        server
            .plugin_manager
            .fire_blocking(&server, event)
            .cancelled
    }
}

/// Whether nothing solid is between the explosion and the target's feet or middle.
fn explosion_reaches(world: &World, from: Vector3<f64>, target: &Entity) -> bool {
    let feet = target.pos.load();
    let height = f64::from(target.height());
    [0.0, 0.5].into_iter().any(|part| {
        let to = feet.add_raw(0.0, height * part, 0.0);
        !world
            .clip(&ClipContext::new(
                from,
                to,
                ClipBlock::Collider,
                ClipFluid::None,
            ))
            .is_hit()
    })
}

impl EntityBase for FireworkRocketEntity {
    fn hurt_knockback_direction(&self, hurt: &Entity) -> Option<(f64, f64)> {
        super::knockback_away_from(self.get_entity(), hurt)
    }

    fn get_projectile_owner(&self) -> Option<&ProjectileOwner> {
        Some(&self.entity.owner)
    }

    fn init_data_tracker(&self) {
        let entity = self.get_entity();
        entity.set_synced_data(
            puffkin_data::tracked_data::firework_rocket::ID_FIREWORKS_ITEM,
            ItemStackSerializer::from(self.item_stack()),
        );
        if let Some(attached_id) = self.attached_to_entity {
            entity.set_synced_data(
                puffkin_data::tracked_data::firework_rocket::ATTACHED_TO_TARGET,
                OptionalInt(Some(attached_id)),
            );
        }
        if self.shot_at_angle.load(Ordering::Relaxed) {
            entity.set_synced_data(
                puffkin_data::tracked_data::firework_rocket::SHOT_AT_ANGLE,
                true,
            );
        }
    }

    fn clear_motion_on_chunk_load(&self) {
        // Rockets resume flight with their saved motion.
    }

    fn write_custom_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_int("Life", self.life.load(Ordering::Relaxed));
        nbt.put_int("LifeTime", self.life_time.load(Ordering::Relaxed));
        if let Some(item) = self.item_stack().to_nbt() {
            nbt.put_compound("FireworksItem", item);
        }
        nbt.put_bool("ShotAtAngle", self.shot_at_angle.load(Ordering::Relaxed));
    }

    fn read_custom_nbt(&self, nbt: &NbtCompound) {
        self.life
            .store(nbt.get_int("Life").unwrap_or(0), Ordering::Relaxed);
        self.life_time
            .store(nbt.get_int("LifeTime").unwrap_or(0), Ordering::Relaxed);
        *self
            .item_stack
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = nbt
            .get_compound("FireworksItem")
            .and_then(ItemStack::read_item_stack)
            .unwrap_or_else(|| ItemStack::new(1, &Item::FIREWORK_ROCKET));
        self.set_shot_at_angle(nbt.get_bool("ShotAtAngle").unwrap_or(false));
    }

    fn tick(&self, caller: &dyn EntityBase, server: &Server) {
        let entity = self.get_entity();
        // The base tick stores the last position, so it has to run before the move.
        entity.tick(caller, server);
        if entity.is_removed() {
            return;
        }
        self.entity.owner.tick(entity);

        let world = entity.world.load_full();
        if let Some(shooter) = self
            .attached_to_entity
            .and_then(|id| world.get_entity_by_id(id))
        {
            self.follow(shooter.as_ref(), &world);
        }
        let hit = if self.attached_to_entity.is_some() {
            self.find_hit(caller, &world)
        } else {
            if !self.shot_at_angle.load(Ordering::Relaxed) {
                let acceleration = if entity.horizontal_collision.load(Ordering::Relaxed) {
                    1.0
                } else {
                    1.15
                };
                let velocity = entity.velocity.load();
                entity.velocity.store(
                    velocity
                        .multiply(acceleration, 1.0, acceleration)
                        .add_raw(0.0, 0.04, 0.0),
                );
            }
            let movement = entity.velocity.load();
            let hit = self.find_hit(caller, &world);
            entity.move_entity(caller, movement);
            entity.apply_effects_from_blocks(caller);
            // It keeps pushing against what stopped it.
            entity.velocity.store(movement);
            hit
        };

        if !entity.no_physics.load(Ordering::Relaxed)
            && entity.is_alive()
            && let Some(hit) = hit
        {
            hit_target_or_deflect_self(caller, hit, server);
            entity.velocity_dirty.store(true, Ordering::Relaxed);
        }

        update_rotation(entity, false);
        let life = self.life.fetch_add(1, Ordering::Relaxed);
        if life == 0 && !entity.is_silent() {
            world.play_sound_fine(
                Sound::EntityFireworkRocketLaunch,
                SoundCategory::Ambient,
                &entity.pos.load(),
                3.0,
                1.0,
            );
        }
        if life + 1 > self.life_time.load(Ordering::Relaxed) {
            self.explode_and_remove(&world);
        }
    }

    fn get_entity(&self) -> &crate::entity::Entity {
        &self.entity.entity
    }

    fn get_living_entity(&self) -> Option<&crate::entity::living::LivingEntity> {
        None
    }

    fn cast_any(&self) -> &dyn std::any::Any {
        self
    }

    fn on_hit(&self, hit: ProjectileHit) {
        let world = self.get_entity().world.load_full();
        if let ProjectileHit::Block { pos, .. } = hit {
            let (block, state) = world.get_block_and_state(&pos);
            if let Some(server) = world.server.upgrade() {
                world.block_registry.on_entity_collision(
                    block,
                    &world,
                    self,
                    &pos,
                    state,
                    &server,
                    &mut InsideBlockEffects::default(),
                    true,
                );
            }
            if self.explosion_count() == 0 {
                return;
            }
        }
        self.explode_and_remove(&world);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{ai::test_support, r#type::load_entity};
    use puffkin_data::entity::EntityType;

    #[tokio::test]
    async fn a_saved_rocket_keeps_its_fuse_and_its_item() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let world = test_support::world(&folder);
        let load = |nbt: &NbtCompound| {
            let position = Vector3::new(0.0, 64.0, 0.0);
            let rocket = load_entity(&EntityType::FIREWORK_ROCKET, position, nbt, &world);
            let mut saved = NbtCompound::new();
            rocket.write_custom_nbt(&mut saved);
            saved
        };

        let summoned = load(&NbtCompound::new());
        assert_eq!(summoned.get_int("LifeTime"), Some(0));
        let item = summoned.get_compound("FireworksItem").ok_or("no item")?;
        assert_eq!(item.get_string("id"), Some("minecraft:firework_rocket"));

        let mut nbt = NbtCompound::new();
        nbt.put_int("Life", 7);
        nbt.put_int("LifeTime", 25);
        nbt.put_bool("ShotAtAngle", true);
        let mut paper = NbtCompound::new();
        paper.put_string("id", "minecraft:paper".to_string());
        paper.put_int("count", 1);
        nbt.put_compound("FireworksItem", paper);
        let saved = load(&nbt);
        assert_eq!(saved.get_int("Life"), Some(7));
        assert_eq!(saved.get_int("LifeTime"), Some(25));
        assert_eq!(saved.get_bool("ShotAtAngle"), Some(true));
        let item = saved.get_compound("FireworksItem").ok_or("no item")?;
        assert_eq!(item.get_string("id"), Some("minecraft:paper"));

        world.level.shutdown().await;
        Ok(())
    }
}
