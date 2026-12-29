use crate::test_support::world;
use puffkin_core::entity::mob::species_data::{PetData, SpeciesData};
use puffkin_core::entity::r#type::from_type;
use puffkin_data::entity::EntityType;
use puffkin_data::villager::VillagerProfession;
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::vector3::Vector3;
use uuid::Uuid;

/// Plugins read and write these values without knowing the type of the mob.
#[tokio::test]
async fn each_species_keeps_its_own_data_and_refuses_others()
-> Result<(), Box<dyn std::error::Error>> {
    let pet = |collar_color| PetData {
        tame: true,
        owner: Some(Uuid::from_u128(7)),
        sitting: true,
        collar_color,
    };
    let species = [
        (
            &EntityType::SHEEP,
            SpeciesData::Sheep {
                color: 3,
                sheared: true,
            },
        ),
        (&EntityType::WOLF, SpeciesData::Wolf(pet(4))),
        (&EntityType::CAT, SpeciesData::Cat(pet(5))),
        (
            &EntityType::VILLAGER,
            SpeciesData::Villager {
                profession: VillagerProfession::Farmer as i32,
                level: 3,
                xp: 80,
            },
        ),
        (
            &EntityType::CREEPER,
            SpeciesData::Creeper {
                charged: true,
                fuse: 12,
                ignited: true,
                explosion_radius: 5,
            },
        ),
        (&EntityType::SLIME, SpeciesData::Slime { size: 7 }),
        (
            &EntityType::ENDERMAN,
            SpeciesData::Enderman {
                carried_block: Some(Block::DIRT.default_state.id),
                creepy: true,
            },
        ),
        (
            &EntityType::IRON_GOLEM,
            SpeciesData::IronGolem {
                player_created: true,
            },
        ),
        (
            &EntityType::FOX,
            SpeciesData::Fox {
                sitting: true,
                sleeping: false,
                crouching: true,
            },
        ),
        (
            &EntityType::SHULKER,
            SpeciesData::Shulker {
                attach_face: BlockDirection::West,
                raw_peek: 30,
                color: Some(6),
            },
        ),
        (
            &EntityType::ZOMBIE,
            SpeciesData::Zombie {
                baby: true,
                can_break_doors: true,
            },
        ),
    ];

    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    for (entity_type, own) in &species {
        let name = entity_type.resource_name;
        let entity = from_type(
            entity_type,
            Vector3::new(0.5, 64.0, 0.5),
            &world,
            Uuid::new_v4(),
        );
        let mob = entity.get_mob().ok_or(name)?;
        assert_ne!(mob.species_data(), Some(*own), "{name} before the change");
        assert!(mob.set_species_data(own), "{name}");
        for (_, other) in species.iter().filter(|(_, data)| data != own) {
            assert!(!mob.set_species_data(other), "{name} took {other:?}");
        }
        assert_eq!(mob.species_data(), Some(*own), "{name}");
    }
    world.level.shutdown().await;
    Ok(())
}
