use crate::test_support::world;
use puffkin_core::entity::projectile::splash_potion::SplashPotionEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::PotionContentsImpl;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::potion::Potion;
use puffkin_mobs::passive::axolotl::AxolotlEntity;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use std::sync::atomic::Ordering;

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

fn axolotl_at(world: &Arc<puffkin_core::world::World>, x: f64, y: f64) -> Arc<AxolotlEntity> {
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
        potion.on_hit(puffkin_core::entity::projectile::ProjectileHit::Block {
            pos: BlockPos(Vector3::new(0, 63, 0)),
            face: puffkin_data::BlockDirection::Up,
            hit_pos: Vector3::new(0.0, 64.0, 0.0),
            normal: Vector3::new(0.0, 1.0, 0.0),
            surface: puffkin_core::entity::projectile::HitSurface::Block,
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
    let lingering = puffkin_core::entity::projectile::lingering_potion::LingeringPotionEntity::new(
        Entity::new(
            world.clone(),
            Vector3::new(0.0, 64.0, 0.0),
            &EntityType::LINGERING_POTION,
        ),
    );
    lingering.set_item_stack(potion_stack(&Potion::WATER));
    lingering.on_hit(puffkin_core::entity::projectile::ProjectileHit::Block {
        pos: BlockPos(Vector3::new(0, 63, 0)),
        face: puffkin_data::BlockDirection::Up,
        hit_pos: Vector3::new(0.0, 64.0, 0.0),
        normal: Vector3::new(0.0, 1.0, 0.0),
        surface: puffkin_core::entity::projectile::HitSurface::Block,
    });
    let lingering_water = (air(&near), air(&far));
    world.level.shutdown().await;

    assert_eq!(awkward, (100, 100));
    assert_eq!(water, (1900, 100));
    assert_eq!(lingering_water, (1900, 100));
    Ok(())
}
