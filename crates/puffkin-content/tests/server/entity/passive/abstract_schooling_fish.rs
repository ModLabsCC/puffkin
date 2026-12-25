use crate::test_support::world;
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::passive::abstract_schooling_fish::AbstractSchoolingFish;
use puffkin_core::entity::r#type::from_type;
use puffkin_data::entity::EntityType;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;
use uuid::Uuid;

#[tokio::test]
async fn school_limit_precedes_self_filter_and_stop_releases_a_slot()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let leader = from_type(
        &EntityType::COD,
        Vector3::new(0.0, 64.0, 0.0),
        &world,
        Uuid::new_v4(),
    );
    let followers: Vec<_> = (0..8)
        .map(|_| {
            from_type(
                &EntityType::COD,
                Vector3::new(2.0, 64.0, 0.0),
                &world,
                Uuid::new_v4(),
            )
        })
        .collect();
    let fish = leader
        .get_mob()
        .and_then(|mob| mob.as_schooling_fish())
        .ok_or("missing leader")?;
    let mut candidates = vec![leader.clone()];
    candidates.extend(followers.iter().cloned());
    fish.add_followers(candidates);
    let following = |entity: &Arc<dyn EntityBase>| {
        entity
            .get_mob()
            .and_then(|mob| mob.as_schooling_fish())
            .is_some_and(AbstractSchoolingFish::is_follower)
    };
    assert_eq!(
        followers.iter().filter(|entity| following(entity)).count(),
        6
    );
    fish.add_followers(vec![followers[6].clone()]);
    assert!(!fish.can_be_followed());
    let first = followers[0]
        .get_mob()
        .and_then(|mob| mob.as_schooling_fish())
        .ok_or("missing follower")?;
    leader.get_entity().set_pos(Vector3::new(1000.0, 64.0, 0.0));
    assert!(!first.in_range_of_leader());
    assert!(
        puffkin_core::world::entity_islands::links_of(followers[0].as_ref())
            .contains(&leader.get_entity().entity_id)
    );
    first.stop_following();
    assert!(fish.can_be_followed());
    assert!(!first.is_follower());
    world.level.shutdown().await;
    Ok(())
}
