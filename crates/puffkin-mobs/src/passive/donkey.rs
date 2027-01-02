use std::sync::Arc;

use puffkin_data::BlockState;
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::entity::EntityType;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::Sound;
use puffkin_data::tag::{self, Taggable};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomSource;

use puffkin_core::entity::ai::target_match::TargetMatch;
use puffkin_core::entity::{
    Entity, EntityBase,
    ageable::AgeableData,
    mob::{Mob, MobEntity},
    passive::{
        abstract_horse::{
            AbstractHorse, AbstractHorseData, BEDROCK_CHESTED_INVENTORY_SIZE,
            BEDROCK_SADDLE_INVENTORY_SIZE, CHESTED_INVENTORY_COLUMNS, JUMP_SOUND_VOLUME,
            add_horse_behaviour_goals, generate_max_health, play_horse_step_sound,
            register_horse_goals,
        },
        animal::Animal,
    },
    player::Player,
};

const DONKEY_PARTNERS: &[&EntityType] = &[&EntityType::HORSE, &EntityType::DONKEY];

pub struct DonkeyEntity {
    pub mob_entity: MobEntity,
    pub ageable_data: AgeableData,
    horse_data: AbstractHorseData,
}

impl DonkeyEntity {
    pub fn new(entity: Entity) -> Arc<Self> {
        let mob_entity = MobEntity::new(entity);
        let donkey = Self {
            mob_entity,
            ageable_data: AgeableData::default(),
            horse_data: AbstractHorseData::default(),
        };
        let mob_arc = Arc::new(donkey);
        let mob: Arc<dyn Mob> = mob_arc.clone();
        register_horse_goals(&mob);
        add_horse_behaviour_goals(mob.as_ref());

        mob_arc
    }
}

puffkin_core::impl_abstract_horse!(DonkeyEntity, {
    fn play_jump_sound(&self) {
        self.play_entity_sound(Sound::EntityDonkeyJump, JUMP_SOUND_VOLUME, 1.0);
    }

    fn randomize_attributes(&self, random: &RandomSource) {
        self.mob_entity
            .living_entity
            .set_max_health(generate_max_health(|bound| random.next_bounded_i32(bound)));
    }

    fn can_carry_chest(&self) -> bool {
        true
    }

    fn bedrock_inventory_size(&self) -> i32 {
        if self.has_chest() {
            BEDROCK_CHESTED_INVENTORY_SIZE
        } else {
            BEDROCK_SADDLE_INVENTORY_SIZE
        }
    }

    fn get_inventory_columns(&self) -> i32 {
        if self.has_chest() {
            CHESTED_INVENTORY_COLUMNS
        } else {
            0
        }
    }
});

impl Animal for DonkeyEntity {
    fn is_food(&self, item_stack: &ItemStack) -> bool {
        item_stack.item.has_tag(&tag::Item::MINECRAFT_HORSE_FOOD)
    }

    fn can_mate(&self, partner: &dyn EntityBase) -> bool {
        self.can_mate_with(partner, DONKEY_PARTNERS)
    }

    fn get_breed_offspring(&self, partner: &dyn EntityBase) -> Arc<dyn EntityBase> {
        let baby_type = if partner.get_entity().entity_type == &EntityType::HORSE {
            &EntityType::MULE
        } else {
            self.get_entity().entity_type
        };
        self.breed_offspring(partner, baby_type)
    }
}

impl Mob for DonkeyEntity {
    fn prey(&self) -> Option<TargetMatch> {
        Some(TargetMatch::NOBODY)
    }

    puffkin_core::abstract_horse_mob_hooks!();

    fn can_use_slot(&self, slot: &EquipmentSlot) -> bool {
        puffkin_core::entity::passive::abstract_horse::can_use_slot(self, slot)
    }

    fn mob_play_step_sound(&self, pos: &BlockPos, state: &BlockState) {
        play_horse_step_sound(self, pos, state);
    }

    fn mob_write_nbt(&self, nbt: &mut NbtCompound) {
        self.write_horse_nbt(nbt);
        self.write_chested_horse_nbt(nbt);
    }

    fn mob_read_nbt(&self, nbt: &NbtCompound) {
        self.read_horse_nbt(nbt);
        self.read_chested_horse_nbt(nbt);
    }

    fn mob_init_data_tracker(&self) {
        self.init_horse_data_tracker();
        self.init_chested_horse_data_tracker();
    }

    fn mob_interact(&self, player: &Arc<Player>, item_stack: &mut ItemStack) -> bool {
        if let Some(result) = self.handle_important_interactions(player, item_stack) {
            return result;
        }
        if let Some(result) = self.interact_with_held_item(player, item_stack, true) {
            return result;
        }
        self.horse_mob_interact(player, item_stack)
    }
}
