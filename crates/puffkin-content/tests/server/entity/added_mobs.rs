use std::sync::Arc;

use puffkin_core::entity::EntityBase;
use puffkin_core::entity::mob::Mob;
use puffkin_core::entity::mob::conversion::{ConversionParams, convert_to};
use puffkin_core::entity::r#type::{from_type, load_entity_from_nbt};
use puffkin_data::attributes::Attributes;
use puffkin_data::custom_mob::{self, Definition};
use puffkin_data::entity::EntityType;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::vector3::Vector3;
use uuid::Uuid;

use crate::test_support::world;

fn saved(entity: &dyn EntityBase) -> NbtCompound {
    let mut nbt = NbtCompound::new();
    entity.write_nbt(&mut nbt);
    nbt
}

/// Whatever creates a mob has to keep the type that it got.
#[tokio::test]
async fn added_mobs_of_all_kinds_keep_their_name() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let bases = EntityType::ALL.iter().filter(|entity| entity.can_be_base());
    let mut with_young = 0;
    for base in bases {
        let name = format!("keeps:{}", base.resource_name);
        let added = custom_mob::add(&name, Definition::of(base))?;
        let mob = from_type(added, Vector3::default(), &world, Uuid::new_v4());
        assert!(mob.get_entity().entity_type.is_exactly(added), "{name}");
        let nbt = saved(mob.as_ref());
        assert_eq!(nbt.get_string("id"), Some(name.as_str()));
        let loaded = load_entity_from_nbt(&nbt, Vector3::default(), &world).unwrap();
        assert!(loaded.get_entity().entity_type.is_exactly(added), "{name}");

        let animal = mob.get_mob().and_then(Mob::as_animal);
        if let Some(animal) = animal.filter(|animal| animal.spawns_offspring()) {
            let young = animal.get_breed_offspring(mob.as_ref());
            assert!(young.get_entity().entity_type.is_exactly(added), "{name}");
            with_young += 1;
        }
    }
    assert!(with_young > 15, "{with_young}");
    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn an_added_mob_is_as_its_pack_says() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let definition = Definition {
        attributes: vec![(Attributes::MAX_HEALTH, 60.0), (Attributes::SCALE, 2.0)],
        ..Definition::of(&EntityType::ZOMBIE)
    };
    let golem = custom_mob::add("as_said:cave/stone_golem", definition)?;
    let spawn = |entity_type| from_type(entity_type, Vector3::default(), &world, Uuid::new_v4());
    let [golem, zombie] = [golem, &EntityType::ZOMBIE].map(spawn);
    assert_eq!(golem.get_living_entity().unwrap().health.load(), 60.0);
    let height = |mob: &Arc<dyn EntityBase>| mob.get_entity().height();
    assert_eq!(height(&golem), 2.0 * height(&zombie));
    assert_eq!(golem.get_name().get_text(), "Stone Golem");

    // It stays what it is, where its base turns into another one.
    let params = ConversionParams::single(true, true);
    let drown = |mob: &Arc<dyn EntityBase>| {
        convert_to(mob.get_mob().unwrap(), &EntityType::DROWNED, params, |_| ())
    };
    assert!(drown(&golem).is_none());
    assert!(!golem.get_entity().is_removed());
    assert!(drown(&zombie).is_some());
    world.level.shutdown().await;
    Ok(())
}
