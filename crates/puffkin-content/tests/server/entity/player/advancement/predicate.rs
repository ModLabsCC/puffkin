use puffkin_core::entity::player::advancement::predicate::CriterionConditions;
use puffkin_util::math::vector3::Vector3;

#[tokio::test]
async fn whole_pack_only_counts_wolves_of_the_variant() -> Result<(), std::io::Error> {
    use crate::test_support::world;
    use puffkin_core::entity::Entity;
    use puffkin_data::advancement::Advancement;
    use puffkin_data::entity::EntityType;
    use puffkin_data::wolf_variant::WolfVariant;
    use puffkin_mobs::passive::horse::HorseEntity;
    use puffkin_mobs::passive::wolf::WolfEntity;

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let pos = Vector3::new(0.5, 64.0, 0.5);
    let wolf = WolfEntity::new(Entity::new(world.clone(), pos, &EntityType::WOLF));
    wolf.set_variant(WolfVariant::Ashen);
    let horse = HorseEntity::new(Entity::new(world, pos, &EntityType::HORSE));

    for criterion in Advancement::HUSBANDRY_WHOLE_PACK.criteria_definitions {
        let CriterionConditions::TameAnimal(variant) =
            CriterionConditions::from(criterion.conditions)
        else {
            panic!("Expected TameAnimal variant");
        };
        assert_eq!(
            variant.matches_entity(wolf.as_ref(), pos),
            criterion.name == "minecraft:ashen"
        );
        assert!(!variant.matches_entity(horse.as_ref(), pos));
    }
    Ok(())
}
