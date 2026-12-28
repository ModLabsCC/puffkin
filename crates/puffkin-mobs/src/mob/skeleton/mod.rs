use puffkin_core::entity::ai::goal::melee_attack::MeleeAttackGoal;
use puffkin_core::entity::mob::spawn::SpawnRuleLevel;
use puffkin_data::tag::Taggable;
use std::sync::{Arc, Weak};

use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::effect::StatusEffect;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::random::RandomSource;

use crate::ai::goal::{
    bow_attack::BowAttackGoal, flee_sun::FleeSunGoal, restrict_sun::RestrictSunGoal,
};
use puffkin_core::entity::{
    Entity,
    ai::{
        behavior::{
            fleeing::{self, Flee},
            hunting::{self, Hunt},
        },
        goal::{
            look_around::RandomLookAroundGoal, look_at_entity::LookAtEntityGoal,
            revenge::RevengeGoal, wander_around::WanderAroundGoal,
        },
        target_match::TargetMatch,
    },
    mob::{
        Mob, MobEntity,
        equipment::{
            EQUIPMENT_REGISTRY, RegionalDifficulty, populate_default_armor, roll_halloween_head,
        },
        spawn::SpawnGroupData,
    },
    projectile::arrow::ArrowEntity,
};

pub mod bogged;
pub mod parched;
#[allow(clippy::module_inception)]
pub mod skeleton;
pub mod stray;
pub mod wither;

const SKELETON_FLEES: &[Flee] = &[Flee::new(
    3,
    TargetMatch::Type(&EntityType::WOLF),
    6.0,
    1.0,
    1.2,
)];

const SKELETON_HUNTS: &[Hunt] = &[
    Hunt::new(2, TargetMatch::Type(&EntityType::PLAYER), true),
    Hunt::new(3, TargetMatch::Type(&EntityType::IRON_GOLEM), true),
    hunting::baby_turtles(3, true),
];

const SKELETON_PREY: TargetMatch =
    TargetMatch::AnyOf(&[&EntityType::IRON_GOLEM, &EntityType::TURTLE]);

const HARD_ATTACK_INTERVAL: i32 = 20;
const NORMAL_ATTACK_INTERVAL: i32 = 40;
const INCREASED_HARD_ATTACK_INTERVAL: i32 = 50;
const INCREASED_NORMAL_ATTACK_INTERVAL: i32 = 70;

pub struct SkeletonEntityBase {
    pub mob_entity: MobEntity,
}

impl SkeletonEntityBase {
    pub fn new(entity: Entity) -> Arc<Self> {
        Self::build(entity, &[], HARD_ATTACK_INTERVAL, NORMAL_ATTACK_INTERVAL)
    }

    /// `extra` goes first, like vanilla subclasses adding targets before `super`.
    pub fn with_hunts(entity: Entity, extra: &[Hunt]) -> Arc<Self> {
        Self::build(entity, extra, HARD_ATTACK_INTERVAL, NORMAL_ATTACK_INTERVAL)
    }

    /// Bogged and parched shoot slower (vanilla `INCREASED_*_ATTACK_INTERVAL`).
    pub fn with_increased_attack_interval(entity: Entity) -> Arc<Self> {
        Self::build(
            entity,
            &[],
            INCREASED_HARD_ATTACK_INTERVAL,
            INCREASED_NORMAL_ATTACK_INTERVAL,
        )
    }

    fn build(
        entity: Entity,
        extra: &[Hunt],
        hard_attack_interval: i32,
        attack_interval: i32,
    ) -> Arc<Self> {
        let mob_entity = MobEntity::new(entity);
        let mob = Self { mob_entity };
        let mob_arc = Arc::new(mob);
        let mob_weak: Weak<dyn Mob> = {
            let mob_arc: Arc<dyn Mob> = mob_arc.clone();
            Arc::downgrade(&mob_arc)
        };
        {
            let goal_selector = &mob_arc.mob_entity.goals_selector;
            let target_selector = &mob_arc.mob_entity.target_selector;

            goal_selector.add_goal(2, Box::new(RestrictSunGoal::new()));
            goal_selector.add_goal(3, Box::new(FleeSunGoal::new(1.0)));
            fleeing::apply(goal_selector, SKELETON_FLEES);
            goal_selector.add_goal(5, Box::new(WanderAroundGoal::water_avoiding(1.0)));
            goal_selector.add_goal(
                6,
                LookAtEntityGoal::with_default(mob_weak, &EntityType::PLAYER, 8.0),
            );
            goal_selector.add_goal(6, Box::new(RandomLookAroundGoal::default()));

            target_selector.add_goal(1, Box::new(RevengeGoal::new(true)));
            hunting::apply(target_selector, &mob_arc.mob_entity, extra);
            hunting::apply(target_selector, &mob_arc.mob_entity, SKELETON_HUNTS);

            // Vanilla `reassessWeaponGoal`: the bow or the melee goal at 4, by the held
            // weapon. It comes after `registerGoals`, so the goals above are asked first.
            goal_selector.add_goal(
                4,
                Box::new(BowAttackGoal::new(
                    1.0,
                    hard_attack_interval,
                    attack_interval,
                    15.0,
                )),
            );
            goal_selector.add_goal(
                4,
                Box::new(
                    MeleeAttackGoal::new(1.2, false)
                        .gated_by(|mob| !BowAttackGoal::is_holding_bow(mob)),
                ),
            );
        };

        mob_arc
    }
}

/// Vanilla `AbstractSkeleton.finalizeSpawn`.
pub fn finalize_skeleton_spawn<M: Mob + ?Sized>(
    mob: &M,
    level: &dyn SpawnRuleLevel,
    group_data: Option<SpawnGroupData>,
) -> Option<SpawnGroupData> {
    let group_data = mob.finalize_spawn_super(level, group_data);
    let random = level.random();
    let mob_entity = mob.get_mob_entity();
    let difficulty =
        RegionalDifficulty::at(level.world(), mob_entity.living_entity.entity.pos.load());
    mob.populate_default_equipment_slots(random, &difficulty);
    mob.populate_default_equipment_enchantments(random, &difficulty);
    mob_entity.set_can_pick_up_loot(
        random.next_f32() < MobEntity::MAX_PICKUP_LOOT_CHANCE * difficulty.special_multiplier,
    );
    roll_halloween_head(mob_entity, random);
    group_data
}

fn equip_spawn_weapon(mob: &MobEntity) {
    let entity_type = mob.living_entity.entity.entity_type;
    if let Some(&weapon) = EQUIPMENT_REGISTRY.get(entity_type.resource_name) {
        mob.set_item_slot(&EquipmentSlot::MAIN_HAND, ItemStack::new(1, weapon));
    }
}

/// The `getArrow` override of stray, bogged and parched: a vanilla `Arrow` (plain or tipped)
/// gets an extra effect, a spectral arrow doesn't.
pub fn arrow_with_effect(
    arrow: ArrowEntity,
    effect: &'static StatusEffect,
    duration: i32,
) -> ArrowEntity {
    if arrow.entity.entity_type.id == EntityType::ARROW.id {
        arrow.add_effect(effect, duration);
    }
    arrow
}

/// Vanilla `AbstractSkeleton.canUseNonMeleeWeapon`.
#[must_use]
pub const fn can_use_non_melee_weapon(stack: &ItemStack) -> bool {
    stack.item.works_like(&Item::BOW)
}

pub fn wants_to_pick_up<M: Mob + ?Sized>(mob: &M, stack: &ItemStack) -> bool {
    !stack
        .item
        .has_tag(&puffkin_data::tag::Item::MINECRAFT_SPEARS)
        && mob.can_hold_item(stack)
}

impl Mob for SkeletonEntityBase {
    fn get_mob_entity(&self) -> &MobEntity {
        &self.mob_entity
    }

    fn populate_default_equipment_slots(
        &self,
        random: &RandomSource,
        difficulty: &RegionalDifficulty,
    ) {
        populate_default_armor(&self.mob_entity, random, difficulty);
        equip_spawn_weapon(&self.mob_entity);
    }
}
