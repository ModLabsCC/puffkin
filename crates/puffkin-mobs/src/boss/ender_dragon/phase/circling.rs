use super::{EnderDragonEntity, EnderDragonPhase, Phase};
use puffkin_core::entity::{EntityBase, ai::pathfinder::path::Path, mob::Mob};

impl Phase {
    pub(super) fn circle(&self, dragon: &EnderDragonEntity) {
        if !self.needs_new_target(dragon) {
            return;
        }
        let crystals = dragon.crystals_alive();
        if self.flight().path.as_ref().is_some_and(Path::is_done) {
            let egg = dragon.egg();
            let count = crystals.unwrap_or_default();
            let random = dragon.get_random();
            if random.next_bounded_i32(count + 3) == 0 {
                dragon.set_phase(EnderDragonPhase::LandingApproach);
                return;
            }
            if let Some(player) = dragon.nearest_player_to_egg(egg) {
                let distance = egg
                    .to_centered_f64()
                    .squared_distance_to_vec(&player.get_entity().pos.load())
                    / 512.0;
                if random.next_bounded_i32((distance + 2.0) as i32) == 0
                    || random.next_bounded_i32(count + 2) == 0
                {
                    dragon.strafe_player(&player);
                    return;
                }
            }
        }
        // Holding considers the outer ring even with zero crystals, unlike strafing.
        self.flight()
            .circle(dragon, crystals.is_some_and(|n| n >= 0));
    }
}
