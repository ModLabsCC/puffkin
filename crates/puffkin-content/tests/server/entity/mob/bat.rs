use crate::test_support::world;
use puffkin_core::entity::mob::bat::BatEntity;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_data::entity::EntityType;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

#[tokio::test]
async fn bat_does_not_power_pressure_plates_or_accumulate_fall_distance()
-> Result<(), Box<dyn std::error::Error>> {
    use puffkin_blocks::redstone::pressure_plate::{
        PressurePlate, plate::PressurePlateBlock, weighted::WeightedPressurePlateBlock,
    };
    use puffkin_data::Block;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let pos = BlockPos::new(0, 64, 0);
    let bat = BatEntity::new(Entity::new(
        world.clone(),
        Vector3::new(0.5, 64.0, 0.5),
        &EntityType::BAT,
    ));
    world.add_entity_silent(bat.clone());
    assert_eq!(
        world
            .get_entities_at_box(&puffkin_util::math::boundingbox::BoundingBox::from_block(
                &pos
            ))
            .len(),
        1
    );
    let normal =
        PressurePlateBlock.calculate_redstone_output(&world, &Block::OAK_PRESSURE_PLATE, &pos);
    let weighted = WeightedPressurePlateBlock.calculate_redstone_output(
        &world,
        &Block::LIGHT_WEIGHTED_PRESSURE_PLATE,
        &pos,
    );
    let entity = bat.get_entity();
    entity.update_fall_distance_and_check_fall_damage(
        bat.as_ref(),
        -10.0,
        true,
        Block::STONE.default_state,
        &pos.down(),
    );
    let fall_distance = entity.fall_distance.load();
    let health = bat.mob_entity.living_entity.health.load();
    world.level.shutdown().await;
    assert_eq!(normal, 0);
    assert_eq!(weighted, 0);
    // A bat never lands, so it keeps its fall distance without being hurt.
    assert_eq!(fall_distance, 10.0);
    assert_eq!(health, bat.mob_entity.living_entity.get_max_health());
    Ok(())
}
