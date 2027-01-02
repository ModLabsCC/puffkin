use crate::entity::mob::spawn::{EntitySpawnReason, SpawnRuleLevel};
use crate::entity::mob::spawn_rules;
use crate::entity::projectile::owner::ProjectileOwner;
use std::sync::Arc;

use puffkin_data::entity::EntityType;
use puffkin_data::tag::Taggable;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use uuid::Uuid;

use crate::entity::decoration::{
    armor_stand::ArmorStandEntity,
    cushion::CushionEntity,
    display::{BlockDisplayEntity, ItemDisplayEntity, TextDisplayEntity},
    end_crystal::EndCrystalEntity,
    item_frame::ItemFrameEntity,
    leash_knot::LeashKnotEntity,
    mannequin::MannequinEntity,
    painting::PaintingEntity,
};
use crate::entity::experience_orb::ExperienceOrbEntity;
use crate::entity::falling::FallingEntity;
use crate::entity::interaction::InteractionEntity;
use crate::entity::item::ItemEntity;
use crate::entity::lightning::LightningBoltEntity;
use crate::entity::living::LivingEntity;
use crate::entity::marker::MarkerEntity;
use crate::entity::ominous_item_spawner::OminousItemSpawnerEntity;
use crate::entity::projectile::ThrownItemEntity;
use crate::entity::projectile::arrow::ArrowEntity;
use crate::entity::projectile::dragon_fireball::DragonFireballEntity;
use crate::entity::projectile::egg::EggEntity;
use crate::entity::projectile::ender_pearl::EnderPearlEntity;
use crate::entity::projectile::experience_bottle::ExperienceBottleEntity;
use crate::entity::projectile::eye_of_ender::EyeOfEnder;
use crate::entity::projectile::fireball::FireballEntity;
use crate::entity::projectile::firework_rocket::FireworkRocketEntity;
use crate::entity::projectile::ice_ball::IceBallEntity;
use crate::entity::projectile::lingering_potion::LingeringPotionEntity;
use crate::entity::projectile::llama_spit::LlamaSpitEntity;
use crate::entity::projectile::shulker_bullet::ShulkerBulletEntity;
use crate::entity::projectile::small_fireball::SmallFireballEntity;
use crate::entity::projectile::snowball::SnowballEntity;
use crate::entity::projectile::splash_potion::SplashPotionEntity;
use crate::entity::projectile::trident::TridentEntity;
use crate::entity::projectile::wind_charge::{WIND_CHARGE_GRAVITY, WindChargeEntity};
use crate::entity::projectile::wither_skull::WitherSkullEntity;
use crate::entity::tnt::TNTEntity;
use crate::entity::vehicle::boat::BoatEntity;
use crate::entity::vehicle::minecart::{AbstractMinecart, MinecartType};
use crate::entity::{Entity, EntityBase, mob};
use crate::world::{World, mob_displays::display_count};
use puffkin_data::Block;
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::item_stack::ItemStack;
use puffkin_nbt::compound::NbtCompound;
use tracing::{debug, warn};

/// The head, neck, body, tail and wings of an ender dragon have ids of their own.
pub const ENDER_DRAGON_PARTS: usize = 8;

/// Reserve the parent and all client-assigned part IDs in one atomic operation.
pub(super) fn entity_id_count(entity_type: &EntityType) -> i32 {
    if entity_type.id == EntityType::ENDER_DRAGON.id {
        1 + ENDER_DRAGON_PARTS as i32
    } else {
        1 + display_count(entity_type)
    }
}

pub fn from_type(
    entity_type: &'static EntityType,
    position: Vector3<f64>,
    world: &Arc<World>,
    uuid: Uuid,
) -> Arc<dyn EntityBase> {
    if let Some(kind) = MinecartType::of(entity_type) {
        return Arc::new(AbstractMinecart::from_uuid(
            uuid,
            world.clone(),
            position,
            kind,
        ));
    }
    from_entity(Entity::from_uuid(
        uuid,
        world.clone(),
        position,
        entity_type,
    ))
}

/// Gives a plain entity the behaviour of its type.
#[expect(clippy::too_many_lines)]
pub fn from_entity(entity: Entity) -> Arc<dyn EntityBase> {
    let entity_type = entity.entity_type;
    let mob_constructor = entity.world.load().mob_constructor;
    if let Some(new) = mob_constructor(entity_type) {
        let mob = new(entity);
        // Only packs give mobs another scale to start with.
        if entity_type.custom.is_some()
            && let Some(living) = mob.get_living_entity()
        {
            living.update_scale();
        }
        return mob;
    }

    match entity_type.id {
        id if id == EntityType::AREA_EFFECT_CLOUD.id => {
            crate::entity::area_effect_cloud::AreaEffectCloudEntity::new(entity)
        }
        id if id == EntityType::ARMOR_STAND.id => Arc::new(ArmorStandEntity::new(entity)),
        id if id == EntityType::MANNEQUIN.id => MannequinEntity::new(entity),
        id if id == EntityType::CUSHION.id => Arc::new(CushionEntity::new(entity, 0)),
        id if id == EntityType::BLOCK_DISPLAY.id => BlockDisplayEntity::new(entity),
        id if id == EntityType::ITEM_DISPLAY.id => ItemDisplayEntity::new(entity),
        id if id == EntityType::TEXT_DISPLAY.id => TextDisplayEntity::new(entity),
        id if id == EntityType::PAINTING.id => Arc::new(PaintingEntity::new(entity)),
        id if id == EntityType::LEASH_KNOT.id => Arc::new(LeashKnotEntity::new(entity)),
        id if id == EntityType::ITEM_FRAME.id || id == EntityType::GLOW_ITEM_FRAME.id => {
            Arc::new(ItemFrameEntity::new(entity))
        }
        id if id == EntityType::EVOKER_FANGS.id => Arc::new(
            crate::entity::projectile::evoker_fangs::EvokerFangsEntity::new(entity, 0, 0.0, None),
        ),
        id if id == EntityType::END_CRYSTAL.id => Arc::new(EndCrystalEntity::new(entity)),
        id if id == EntityType::ENDER_PEARL.id => Arc::new(EnderPearlEntity::new(entity)),
        id if id == EntityType::SNOWBALL.id => Arc::new(SnowballEntity::new(entity)),
        id if id == EntityType::ICE_BALL.id => Arc::new(IceBallEntity::new(entity)),
        id if id == EntityType::EGG.id => Arc::new(EggEntity::new(entity)),
        id if id == EntityType::SHULKER_BULLET.id => {
            // Shulker bullets are normally spawned by ShulkerEntity directly;
            // when loaded from the world we create a no-target bullet at the given position.
            Arc::new(ShulkerBulletEntity::orphan(entity))
        }
        id if id == EntityType::FALLING_BLOCK.id => {
            Arc::new(FallingEntity::new(entity, Block::SAND.default_state.id))
        }
        id if id == EntityType::EXPERIENCE_ORB.id => Arc::new(ExperienceOrbEntity::new(entity, 1)),
        id if id == EntityType::TNT.id => Arc::new(TNTEntity::new(
            entity,
            TNTEntity::DEFAULT_POWER,
            TNTEntity::DEFAULT_FUSE,
        )),
        id if id == EntityType::ITEM.id => Arc::new(ItemEntity::new_empty(entity)),
        id if id == EntityType::ARROW.id => Arc::new(ArrowEntity::new(entity, None)),
        id if id == EntityType::SPECTRAL_ARROW.id => Arc::new(ArrowEntity::new(entity, None)),
        id if id == EntityType::TRIDENT.id => Arc::new(TridentEntity::new(entity, None)),
        id if id == EntityType::FIREBALL.id => Arc::new(FireballEntity::new(entity)),
        id if id == EntityType::DRAGON_FIREBALL.id => Arc::new(DragonFireballEntity::new(entity)),
        id if id == EntityType::SMALL_FIREBALL.id => Arc::new(SmallFireballEntity::new(entity)),
        id if id == EntityType::WITHER_SKULL.id => Arc::new(WitherSkullEntity::new(entity)),
        id if id == EntityType::WIND_CHARGE.id => {
            let thrown = ThrownItemEntity {
                entity,
                owner: ProjectileOwner::none(),
                gravity: WIND_CHARGE_GRAVITY,
            };
            Arc::new(WindChargeEntity::new_normal(thrown))
        }
        id if id == EntityType::BREEZE_WIND_CHARGE.id => {
            let thrown = ThrownItemEntity {
                entity,
                owner: ProjectileOwner::none(),
                gravity: WIND_CHARGE_GRAVITY,
            };
            Arc::new(WindChargeEntity::new_breeze(thrown))
        }
        id if id == EntityType::LIGHTNING_BOLT.id => Arc::new(LightningBoltEntity::new(entity)),
        id if id == EntityType::MARKER.id => MarkerEntity::new(entity),
        id if id == EntityType::OMINOUS_ITEM_SPAWNER.id => OminousItemSpawnerEntity::new(entity),
        id if id == EntityType::INTERACTION.id => InteractionEntity::new(entity),
        id if id == EntityType::FIREWORK_ROCKET.id => Arc::new(FireworkRocketEntity::new(entity)),
        id if id == EntityType::SPLASH_POTION.id => Arc::new(SplashPotionEntity::new(entity)),
        id if id == EntityType::EXPERIENCE_BOTTLE.id => {
            Arc::new(ExperienceBottleEntity::new(entity))
        }
        id if id == EntityType::LINGERING_POTION.id => Arc::new(LingeringPotionEntity::new(entity)),
        id if id == EntityType::LLAMA_SPIT.id => Arc::new(LlamaSpitEntity::new(entity)),
        id if id == EntityType::EYE_OF_ENDER.id => Arc::new(EyeOfEnder::new(entity)),
        id if id == EntityType::ACACIA_BOAT.id
            || id == EntityType::ACACIA_CHEST_BOAT.id
            || id == EntityType::BIRCH_BOAT.id
            || id == EntityType::BIRCH_CHEST_BOAT.id
            || id == EntityType::DARK_OAK_BOAT.id
            || id == EntityType::DARK_OAK_CHEST_BOAT.id
            || id == EntityType::JUNGLE_BOAT.id
            || id == EntityType::JUNGLE_CHEST_BOAT.id
            || id == EntityType::MANGROVE_BOAT.id
            || id == EntityType::MANGROVE_CHEST_BOAT.id
            || id == EntityType::OAK_BOAT.id
            || id == EntityType::OAK_CHEST_BOAT.id
            || id == EntityType::PALE_OAK_BOAT.id
            || id == EntityType::PALE_OAK_CHEST_BOAT.id
            || id == EntityType::SPRUCE_BOAT.id
            || id == EntityType::SPRUCE_CHEST_BOAT.id
            || id == EntityType::BAMBOO_RAFT.id
            || id == EntityType::BAMBOO_CHEST_RAFT.id
            || id == EntityType::CHERRY_BOAT.id
            || id == EntityType::CHERRY_CHEST_BOAT.id
            || id == EntityType::POPLAR_BOAT.id
            || id == EntityType::POPLAR_CHEST_BOAT.id =>
        {
            Arc::new(BoatEntity::new(entity))
        }
        // Fallback Entity
        _ => {
            if entity_type.attributes.is_empty() {
                Arc::new(entity)
            } else {
                Arc::new(LivingEntity::new(entity))
            }
        }
    }
}

fn create_entity(
    entity_type: &'static EntityType,
    position: Vector3<f64>,
    nbt: &NbtCompound,
    world: &Arc<World>,
) -> Arc<dyn EntityBase> {
    let uuid = nbt.get_uuid("UUID").unwrap_or_else(Uuid::new_v4);
    let entity = from_type(entity_type, position, world, uuid);
    entity.read_nbt_non_mut(nbt);
    entity
}

fn entity_type_from_nbt(nbt: &NbtCompound) -> Option<&'static EntityType> {
    let Some(id) = nbt.get_string("id") else {
        debug!("Entity has no ID");
        return None;
    };
    let entity_type = EntityType::from_name(id.strip_prefix("minecraft:").unwrap_or(id));
    if entity_type.is_none() {
        warn!("Entity has no valid Entity Type {id}");
    }
    entity_type
}

pub fn load_entity(
    entity_type: &'static EntityType,
    position: Vector3<f64>,
    nbt: &NbtCompound,
    world: &Arc<World>,
) -> Arc<dyn EntityBase> {
    load_entity_with_passengers(entity_type, position, nbt, world, &|_| true)
}

pub(crate) fn load_entity_with_passengers(
    entity_type: &'static EntityType,
    position: Vector3<f64>,
    nbt: &NbtCompound,
    world: &Arc<World>,
    allowed: &impl Fn(&EntityType) -> bool,
) -> Arc<dyn EntityBase> {
    let entity = create_entity(entity_type, position, nbt, world);
    for passenger in nbt.get_list("Passengers").unwrap_or_default() {
        if let Some(tag) = passenger.extract_compound()
            && let Some(ty) = entity_type_from_nbt(tag)
            && allowed(ty)
        {
            let passenger = load_entity_with_passengers(
                ty,
                entity.get_entity().pos.load(),
                tag,
                world,
                allowed,
            );
            entity
                .get_entity()
                .add_passenger_silently(entity.clone(), passenger);
        }
    }
    entity
}

pub fn load_entity_from_nbt(
    nbt: &NbtCompound,
    position: Vector3<f64>,
    world: &Arc<World>,
) -> Option<Arc<dyn EntityBase>> {
    let entity_type = entity_type_from_nbt(nbt)?;
    world.random.before_saved_entity(nbt, world.get_world_age());
    Some(load_entity(entity_type, position, nbt, world))
}

pub fn load_static_entity_from_nbt(
    nbt: &NbtCompound,
    position: Vector3<f64>,
    world: &Arc<World>,
) -> Option<Arc<dyn EntityBase>> {
    Some(create_entity(
        entity_type_from_nbt(nbt)?,
        position,
        nbt,
        world,
    ))
}

/// Saves an entity, changes that and loads it again. Returns `false` for a player.
pub fn change_entity_data(entity: &dyn EntityBase, change: impl FnOnce(&mut NbtCompound)) -> bool {
    if entity.get_player().is_some() {
        return false;
    }
    let mut data = NbtCompound::new();
    entity.write_nbt_without_id(&mut data);
    let mut removed: Vec<Box<str>> = data.child_tags.keys().cloned().collect();
    change(&mut data);
    removed.retain(|name| !data.has(name));
    let living = entity.get_living_entity();
    let worn = living.map(LivingEntity::snapshot_equipped_stacks);
    entity.read_nbt_non_mut(&data);
    entity.remove_nbt(&removed);
    // The tick of a living entity finds new equipment, but an entity that is only shown has none.
    if entity.get_entity().is_only_shown()
        && let Some((living, worn)) = living.zip(worn)
    {
        living.send_equipment_changes(&changed_equipment(&worn, living));
    }
    true
}

/// The slots with another item than in `worn`.
fn changed_equipment(
    worn: &[(EquipmentSlot, ItemStack)],
    living: &LivingEntity,
) -> Vec<(EquipmentSlot, ItemStack)> {
    let wears = living.snapshot_equipped_stacks();
    let taken_off = (worn.iter())
        .filter(|(slot, _)| !wears.iter().any(|(other, _)| other == slot))
        .map(|(slot, _)| (slot.clone(), ItemStack::EMPTY.clone()));
    (wears.iter())
        .filter(|(slot, stack)| {
            !(worn.iter()).any(|(other, old)| other == slot && stack.are_equal(old))
        })
        .cloned()
        .chain(taken_off)
        .collect()
}

#[must_use]
pub fn self_and_passengers(entity: &Arc<dyn EntityBase>) -> Vec<Arc<dyn EntityBase>> {
    let mut stack = vec![entity.clone()];
    let passengers = entity
        .get_entity()
        .passengers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    for passenger in &passengers {
        stack.extend(self_and_passengers(passenger));
    }
    stack
}

#[expect(clippy::too_many_lines)]
pub fn check_spawn_rules(
    entity_type: &'static EntityType,
    world: &dyn SpawnRuleLevel,
    pos: &BlockPos,
    is_thundering: bool,
    reason: EntitySpawnReason,
) -> bool {
    if !entity_type.allowed_in_peaceful
        && world.world().level_info.load().difficulty == puffkin_util::Difficulty::Peaceful
    {
        return false;
    }

    if !world.world().may_mob_appear(pos) {
        return false;
    }

    let id = entity_type.id;

    // Monsters (Standard Darkness + Peaceful check)
    if id == EntityType::BOGGED.id
        || id == EntityType::CAVE_SPIDER.id
        || id == EntityType::CREEPER.id
        || id == EntityType::ENDERMAN.id
        || id == EntityType::GIANT.id
        || id == EntityType::RAVAGER.id
        || id == EntityType::SKELETON.id
        || id == EntityType::SPIDER.id
        || id == EntityType::WITCH.id
        || id == EntityType::WITHER.id
        || id == EntityType::WITHER_SKELETON.id
        || id == EntityType::ZOMBIE.id
        || id == EntityType::ZOMBIE_HORSE.id
        || id == EntityType::ZOMBIE_VILLAGER.id
        || id == EntityType::CREAKING.id
        || id == EntityType::EVOKER.id
        || id == EntityType::ILLUSIONER.id
        || id == EntityType::VEX.id
        || id == EntityType::VINDICATOR.id
        || id == EntityType::WARDEN.id
    {
        return mob::MobEntity::check_monster_spawn_rules(
            entity_type,
            world,
            pos,
            is_thundering,
            reason,
        );
    }

    // Any-light monsters (Blaze, Breeze, Zoglin)
    if id == EntityType::BLAZE.id || id == EntityType::BREEZE.id || id == EntityType::ZOGLIN.id {
        return mob::MobEntity::check_any_light_monster_spawn_rules(
            entity_type,
            world,
            pos,
            reason,
        );
    }

    // Surface monsters (Husk, Parched, Camel Husk)
    if id == EntityType::HUSK.id || id == EntityType::PARCHED.id || id == EntityType::CAMEL_HUSK.id
    {
        return mob::MobEntity::check_surface_monsters_spawn_rules(
            entity_type,
            world,
            pos,
            is_thundering,
            reason,
        );
    }

    // Stray, Frostbite
    if id == EntityType::STRAY.id || id == EntityType::FROSTBITE.id {
        if !mob::MobEntity::check_monster_spawn_rules(
            entity_type,
            world,
            pos,
            is_thundering,
            reason,
        ) {
            return false;
        }
        if world
            .get_biome(pos)
            .has_tag(&puffkin_data::tag::WorldgenBiome::MINECRAFT_SPAWNS_COLD_VARIANTS_UNDERGROUND)
        {
            return true;
        }
        let mut check_sky_pos = pos.up();
        while world
            .get_block(&check_sky_pos)
            .works_like(&puffkin_data::Block::POWDER_SNOW)
        {
            check_sky_pos = check_sky_pos.up();
        }
        return reason.is_spawner() || world.can_see_sky(&check_sky_pos.down());
    }

    // Pillager (Patrolling Monster)
    if id == EntityType::PILLAGER.id {
        if world.get_block_light_level(pos) > 8 {
            return false;
        }
        return mob::MobEntity::check_any_light_monster_spawn_rules(
            entity_type,
            world,
            pos,
            reason,
        );
    }

    // Endermite & Silverfish
    if id == EntityType::ENDERMITE.id || id == EntityType::SILVERFISH.id {
        const PLAYER_RANGE: f64 = 5.0;
        if !mob::MobEntity::check_any_light_monster_spawn_rules(entity_type, world, pos, reason) {
            return false;
        }
        let center = pos.to_centered_f64();
        return reason.is_spawner()
            || world
                .world()
                .get_nearest_player(center, PLAYER_RANGE, |player| {
                    !player.is_spectator()
                        && !player.is_creative()
                        && player
                            .get_entity()
                            .pos
                            .load()
                            .squared_distance_to_vec(&center)
                            < PLAYER_RANGE * PLAYER_RANGE
                })
                .is_none();
    }

    // Ghast
    if id == EntityType::GHAST.id {
        if world.world().level_info.load().difficulty == puffkin_util::Difficulty::Peaceful {
            return false;
        }
        if world.random().next_bounded_i32(20) != 0 {
            return false;
        }
        return mob::MobEntity::check_mob_spawn_rules(entity_type, world, pos, reason);
    }

    // Magma Cube
    if id == EntityType::MAGMA_CUBE.id {
        return world.world().level_info.load().difficulty != puffkin_util::Difficulty::Peaceful;
    }

    // Sulfur Cube
    if id == EntityType::SULFUR_CUBE.id {
        return true;
    }

    // Slime
    if id == EntityType::SLIME.id {
        return spawn_rules::check_slime_spawn_rules(entity_type, world, pos, reason);
    }

    // Nether Mobs: Hoglin, Piglin, Zombified Piglin
    if id == EntityType::HOGLIN.id
        || id == EntityType::PIGLIN.id
        || id == EntityType::ZOMBIFIED_PIGLIN.id
    {
        return !world
            .get_block(&pos.down())
            .works_like(&puffkin_data::Block::NETHER_WART_BLOCK);
    }

    // Strider
    if id == EntityType::STRIDER.id {
        return spawn_rules::check_strider_spawn_rules(entity_type, world, pos, reason);
    }

    // Bat
    if id == EntityType::BAT.id {
        return spawn_rules::check_bat_spawn_rules(entity_type, world, pos, reason);
    }

    // Animals (General)
    if id == EntityType::CHICKEN.id
        || id == EntityType::COW.id
        || id == EntityType::DONKEY.id
        || id == EntityType::HAPPY_GHAST.id
        || id == EntityType::HORSE.id
        || id == EntityType::LLAMA.id
        || id == EntityType::MULE.id
        || id == EntityType::PIG.id
        || id == EntityType::SHEEP.id
        || id == EntityType::CAT.id
        || id == EntityType::PANDA.id
        || id == EntityType::TRADER_LLAMA.id
    {
        return mob::MobEntity::check_animal_spawn_rules(world, pos, reason);
    }

    // Tagged Animals: Armadillo, Camel, Frog, Goat, Mooshroom, Parrot, Rabbit, Wolf, Fox
    if id == EntityType::ARMADILLO.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_ARMADILLO_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::CAMEL.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_CAMELS_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::FROG.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_FROGS_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::GOAT.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_GOATS_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::MOOSHROOM.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_MOOSHROOMS_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::PARROT.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_PARROTS_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::RABBIT.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_RABBITS_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::WOLF.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_WOLVES_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::FOX.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_FOXES_SPAWNABLE_ON)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::OCELOT.id {
        if world.random().next_bounded_i32(3) == 0 {
            return false;
        }
        return mob::MobEntity::check_mob_spawn_rules(entity_type, world, pos, reason);
    }
    if id == EntityType::POLAR_BEAR.id {
        let below = pos.down();
        let biome = world.get_biome(pos);
        if biome.has_tag(
            &puffkin_data::tag::WorldgenBiome::MINECRAFT_POLAR_BEARS_SPAWN_ON_ALTERNATE_BLOCKS,
        ) {
            return mob::MobEntity::is_bright_enough_to_spawn(world, pos)
                && world.get_block(&below).has_tag(
                    &puffkin_data::tag::Block::MINECRAFT_POLAR_BEARS_SPAWNABLE_ON_ALTERNATE,
                );
        }
        return mob::MobEntity::check_animal_spawn_rules(world, pos, reason);
    }
    if id == EntityType::TURTLE.id {
        let sea_level = world.world().sea_level;
        let below = pos.down();
        return pos.0.y < sea_level + 4
            && world
                .get_block(&below)
                .has_tag(&puffkin_data::tag::Block::MINECRAFT_SAND)
            && mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }
    if id == EntityType::SKELETON_HORSE.id {
        if !reason.is_spawner() {
            return mob::MobEntity::check_animal_spawn_rules(world, pos, reason);
        }
        return reason.ignores_light_requirements()
            || mob::MobEntity::is_bright_enough_to_spawn(world, pos);
    }

    // Water Animals / Creatures
    if id == EntityType::COD.id || id == EntityType::PUFFERFISH.id || id == EntityType::SALMON.id {
        return mob::MobEntity::check_surface_water_animal_spawn_rules(world, pos);
    }
    if id == EntityType::DOLPHIN.id || id == EntityType::SQUID.id {
        return mob::MobEntity::check_surface_ageable_water_creature_spawn_rules(world, pos);
    }
    if id == EntityType::TROPICAL_FISH.id {
        let biome = world.get_biome(pos);
        let valid_water = world
            .get_fluid(&pos.down())
            .has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER)
            && world.get_block(&pos.up()) == &puffkin_data::Block::WATER;
        if !valid_water {
            return false;
        }
        return biome.has_tag(
            &puffkin_data::tag::WorldgenBiome::MINECRAFT_ALLOWS_TROPICAL_FISH_SPAWNS_AT_ANY_HEIGHT,
        ) || mob::MobEntity::check_surface_water_animal_spawn_rules(world, pos);
    }
    if id == EntityType::AXOLOTL.id {
        let below = pos.down();
        return world
            .get_block(&below)
            .has_tag(&puffkin_data::tag::Block::MINECRAFT_AXOLOTLS_SPAWNABLE_ON);
    }
    if id == EntityType::GLOW_SQUID.id {
        let sea_level = world.world().sea_level;
        return pos.0.y <= sea_level - 33
            && world.get_raw_brightness(pos, 0) == 0
            && world.get_block(pos) == &puffkin_data::Block::WATER;
    }
    if id == EntityType::NAUTILUS.id {
        let sea_level = world.world().sea_level;
        let min_spawn_level = sea_level - 25;
        return pos.0.y >= min_spawn_level
            && pos.0.y <= sea_level - 5
            && world
                .get_fluid(&pos.down())
                .has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER)
            && world.get_block(&pos.up()) == &puffkin_data::Block::WATER;
    }
    let water = |pos: &BlockPos| {
        world
            .get_fluid(pos)
            .has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER)
    };
    if id == EntityType::DROWNED.id {
        if !water(&pos.down()) && !reason.is_spawner() {
            return false;
        }
        let can_monster_spawn = world.world().level_info.load().difficulty
            != puffkin_util::Difficulty::Peaceful
            && (reason.ignores_light_requirements()
                || mob::MobEntity::is_dark_enough_to_spawn(world, pos, is_thundering))
            && (reason.is_spawner() || water(pos));
        if can_monster_spawn && (reason.is_spawner() || reason == EntitySpawnReason::Reinforcement)
        {
            return true;
        }
        let biome = world.get_biome(pos);
        if biome.has_tag(&puffkin_data::tag::WorldgenBiome::MINECRAFT_MORE_FREQUENT_DROWNED_SPAWNS)
        {
            return world.random().next_bounded_i32(15) == 0 && can_monster_spawn;
        }
        return world.random().next_bounded_i32(40) == 0
            && pos.0.y < world.world().sea_level - 5
            && can_monster_spawn;
    }
    if id == EntityType::GUARDIAN.id || id == EntityType::ELDER_GUARDIAN.id {
        return (world.random().next_bounded_i32(20) == 0
            || !world.can_see_sky_from_below_water(pos))
            && (reason.is_spawner() || water(pos))
            && water(&pos.down());
    }

    // Mobs registered with `Mob::checkMobSpawnRules` in vanilla `SpawnPlacements`.
    if id == EntityType::ENDER_DRAGON.id
        || id == EntityType::IRON_GOLEM.id
        || id == EntityType::PHANTOM.id
        || id == EntityType::SHULKER.id
        || id == EntityType::SNOW_GOLEM.id
        || id == EntityType::VILLAGER.id
        || id == EntityType::WANDERING_TRADER.id
    {
        return mob::MobEntity::check_mob_spawn_rules(entity_type, world, pos, reason);
    }

    true
}
