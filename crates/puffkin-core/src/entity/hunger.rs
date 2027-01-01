use super::{NBTStorage, NBTStorageInit, player::Player};
use crate::plugin::api::events::entity::food_level_change::FoodLevelChangeEvent;
use crossbeam::atomic::AtomicCell;
use puffkin_data::damage::DamageType;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::Difficulty;

const MAX_FOOD: u8 = 20;
const EXHAUSTION_COST: f32 = 4.0;
const MAX_EXHAUSTION: f32 = 40.0;

pub struct HungerManager {
    pub level: AtomicCell<u8>,
    pub saturation: AtomicCell<f32>,
    pub exhaustion: AtomicCell<f32>,
    pub tick_timer: AtomicCell<u32>,
}

impl Default for HungerManager {
    fn default() -> Self {
        Self {
            level: AtomicCell::new(MAX_FOOD),
            saturation: AtomicCell::new(5.0),
            exhaustion: AtomicCell::new(0.0),
            tick_timer: AtomicCell::new(0),
        }
    }
}

impl HungerManager {
    pub fn tick(&self, player: &Player) {
        let mut needs_sync = self.pay_exhaustion(player);

        let level = self.level.load();
        let saturation = self.saturation.load();
        let mut exhaustion = self.exhaustion.load();
        let mut timer = self.tick_timer.load();

        let level_info = player.world().level_info.load();
        let difficulty = level_info.difficulty;
        let natural_regen = level_info.game_rules.natural_health_regeneration;
        let health = player.living_entity.health.load();
        let can_heal = player.can_food_heal();

        let mut heal_amount = 0.0;
        let mut damage_amount = 0.0;

        if natural_regen && saturation > 0.0 && can_heal && level >= 20 {
            timer += 1;
            if timer >= 10 {
                let cost = saturation.min(6.0);
                heal_amount = cost / 6.0;
                exhaustion = (exhaustion + cost).min(MAX_EXHAUSTION);
                timer = 0;
                needs_sync = true;
            }
        } else if natural_regen && level >= 18 && can_heal {
            timer += 1;
            if timer >= 80 {
                heal_amount = 1.0;
                exhaustion = (exhaustion + 6.0).min(MAX_EXHAUSTION);
                timer = 0;
                needs_sync = true;
            }
        } else if level == 0 {
            timer += 1;
            if timer >= 80 {
                timer = 0;
                let should_starve = health > 10.0
                    || difficulty == Difficulty::Hard
                    || (health > 1.0 && difficulty == Difficulty::Normal);

                if should_starve {
                    damage_amount = 1.0;
                }
                self.tick_timer.store(0);
            }
        } else {
            timer = 0;
        }

        if needs_sync || timer != self.tick_timer.load() {
            self.exhaustion.store(exhaustion);
            self.tick_timer.store(timer);
        }

        if needs_sync {
            player.send_health();
        }
        if heal_amount > 0.0 {
            player.heal_naturally(heal_amount);
        }
        if damage_amount > 0.0 {
            player
                .living_entity
                .damage(player, damage_amount, DamageType::STARVE);
        }
    }

    /// Takes the saturation or food for enough exhaustion. Returns whether there was enough.
    fn pay_exhaustion(&self, player: &Player) -> bool {
        let exhaustion = self.exhaustion.load();
        if exhaustion <= EXHAUSTION_COST {
            return false;
        }
        self.exhaustion.store(exhaustion - EXHAUSTION_COST);

        let saturation = self.saturation.load();
        if saturation > 0.0 {
            self.saturation.store((saturation - 1.0).max(0.0));
        } else if player.world().level_info.load().difficulty != Difficulty::Peaceful {
            self.change_level(player, self.level.load().saturating_sub(1));
        }
        true
    }

    /// Changes the level as part of the game, so plugins can cancel it or choose another level.
    /// Returns whether they let it happen.
    pub(crate) fn change_level(&self, player: &Player, level: u8) -> bool {
        let level = level.min(MAX_FOOD);
        if level == self.level.load() {
            return true;
        }
        let mut event = FoodLevelChangeEvent::new(player.entity_id(), level);
        if let Some(server) = player.world().server.upgrade() {
            event = server.plugin_manager.fire_blocking(&server, event);
        }
        if event.cancelled {
            return false;
        }
        self.level.store(event.food_level.min(MAX_FOOD));
        true
    }

    /// Vanilla `FoodData.add`. Adds nothing if a plugin cancels the new level.
    pub(crate) fn add(&self, player: &Player, food: u8, saturation: f32) {
        if self.change_level(player, self.level.load().saturating_add(food)) {
            self.add_saturation(saturation);
        }
    }

    pub fn eat(&self, player: &Player, food: u8, saturation: f32) {
        self.add(player, food, saturation);
        // The client has already eaten, so it needs the levels also when nothing changed.
        player.send_health();
    }

    /// Add exhaustion to trigger hunger decrease
    pub fn add_exhaustion(&self, exhaustion: f32) {
        let current = self.exhaustion.load();
        self.exhaustion
            .store((current + exhaustion).min(MAX_EXHAUSTION));
    }

    /// Add hunger manually
    pub fn add_hunger(&self, hunger: u8) {
        let current = self.level.load();
        self.level
            .store(current.saturating_add(hunger).min(MAX_FOOD));
    }

    /// Add saturation manually
    pub fn add_saturation(&self, saturation: f32) {
        let current = self.saturation.load();
        self.saturation
            .store((current + saturation).clamp(0.0, f32::from(self.level.load())));
    }

    pub fn set_level(&self, level: u8) {
        self.level.store(level);
    }

    pub fn set_saturation(&self, saturation: f32) {
        self.saturation.store(saturation);
    }

    pub fn get_exhaustion(&self) -> f32 {
        self.exhaustion.load()
    }

    pub fn set_exhaustion(&self, exhaustion: f32) {
        self.exhaustion.store(exhaustion.min(MAX_EXHAUSTION));
    }

    pub fn restart(&self) {
        self.level.store(MAX_FOOD);
        self.saturation.store(5.0);
        self.exhaustion.store(0.0);
        self.tick_timer.store(0);
    }
}

impl NBTStorage for HungerManager {
    fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put_int("foodLevel", self.level.load().into());
        nbt.put_float("foodSaturationLevel", self.saturation.load());
        nbt.put_float("foodExhaustionLevel", self.exhaustion.load());
        nbt.put_int("foodTickTimer", self.tick_timer.load() as i32);
    }

    fn read_nbt_non_mut(&self, nbt: &NbtCompound) {
        self.level
            .store(nbt.get_int("foodLevel").unwrap_or(20) as u8);
        self.saturation
            .store(nbt.get_float("foodSaturationLevel").unwrap_or(5.0));
        self.exhaustion
            .store(nbt.get_float("foodExhaustionLevel").unwrap_or(0.0));
        self.tick_timer
            .store(nbt.get_int("foodTickTimer").unwrap_or(0) as u32);
    }
}

impl NBTStorageInit for HungerManager {}

#[cfg(test)]
mod tests {
    use super::{EXHAUSTION_COST, HungerManager, MAX_FOOD};
    use crate::{
        plugin::{
            BoxFuture, EventPriority, EventRwHandler,
            api::events::entity::food_level_change::FoodLevelChangeEvent,
        },
        server::Server,
        test_support,
    };
    use puffkin_data::dimension::Dimension;
    use std::sync::{Arc, Mutex};

    struct Listener {
        seen: Mutex<Vec<u8>>,
        answer: Mutex<fn(&mut FoodLevelChangeEvent)>,
    }

    impl EventRwHandler<FoodLevelChangeEvent> for Listener {
        fn handle<'a>(
            &'a self,
            _: &'a Arc<Server>,
            event: &'a mut FoodLevelChangeEvent,
        ) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.seen.lock().unwrap().push(event.food_level);
                (self.answer.lock().unwrap())(event);
            })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plugins_decide_about_every_change_by_the_game()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Hungry")?;
        let listener = Arc::new(Listener {
            seen: Mutex::default(),
            answer: Mutex::new(|_| {}),
        });
        server
            .plugin_manager
            .register_blocking(listener.clone(), EventPriority::Normal, None);
        let hunger = &player.hunger_manager;
        let seen = || std::mem::take(&mut *listener.seen.lock().unwrap());
        let starve = |saturation| {
            hunger.set_saturation(saturation);
            hunger.set_exhaustion(EXHAUSTION_COST + 1.0);
            hunger.tick(&player);
            assert!(hunger.get_exhaustion() < EXHAUSTION_COST);
        };

        // Saturation comes first, and a tick that changes nothing says nothing
        starve(1.0);
        hunger.tick(&player);
        assert_eq!((hunger.level.load(), seen()), (20, vec![]));
        starve(0.0);
        assert_eq!((hunger.level.load(), seen()), (19, vec![19]));

        // Nobody asks about what a plugin sets itself
        player.set_food_level(10);
        assert_eq!((hunger.level.load(), seen()), (10, vec![]));
        hunger.eat(&player, 4, 3.0);
        assert_eq!((hunger.level.load(), seen()), (14, vec![14]));
        assert_eq!(hunger.saturation.load(), 3.0);

        *listener.answer.lock().unwrap() = |event| event.food_level = 16;
        hunger.eat(&player, 1, 0.0);
        assert_eq!((hunger.level.load(), seen()), (16, vec![15]));

        *listener.answer.lock().unwrap() = |event| event.cancelled = true;
        starve(0.0);
        hunger.eat(&player, 2, 3.0);
        assert_eq!((hunger.level.load(), seen()), (16, vec![15, 18]));
        assert_eq!(hunger.saturation.load(), 0.0);

        // Only the saturation is left to fill
        player.set_food_level(MAX_FOOD);
        hunger.eat(&player, u8::MAX, 3.0);
        assert_eq!((hunger.level.load(), seen()), (MAX_FOOD, vec![]));
        assert_eq!(hunger.saturation.load(), 3.0);

        server.shutdown().await;
        Ok(())
    }

    #[test]
    fn saturation_amplifier_255_at_full_food_stays_at_max() {
        // Vanilla `FoodData.add` clamps `food + foodLevel` in int, so it cannot wrap.
        let hunger = HungerManager::default();
        hunger.add_hunger(u8::MAX);
        assert_eq!(hunger.level.load(), MAX_FOOD);
    }
}
