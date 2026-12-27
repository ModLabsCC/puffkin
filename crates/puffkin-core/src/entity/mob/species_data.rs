//! Data that only one kind of mob has, for plugins. The mobs themselves are in `puffkin-mobs`.

use puffkin_data::{BlockDirection, BlockStateId};
use uuid::Uuid;

use crate::entity::passive::tamable::TamableAnimal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeciesData {
    Sheep {
        color: u8,
        sheared: bool,
    },
    Wolf(PetData),
    Cat(PetData),
    Villager {
        profession: i32,
        level: i32,
        xp: i32,
    },
    Creeper {
        charged: bool,
        fuse: i32,
        ignited: bool,
        explosion_radius: i32,
    },
    Slime {
        size: i32,
    },
    Enderman {
        carried_block: Option<BlockStateId>,
        creepy: bool,
    },
    IronGolem {
        player_created: bool,
    },
    Fox {
        sitting: bool,
        sleeping: bool,
        crouching: bool,
    },
    Shulker {
        attach_face: BlockDirection,
        raw_peek: u8,
        color: Option<u8>,
    },
    Zombie {
        baby: bool,
        can_break_doors: bool,
    },
}

/// The data of a tamable animal that wears a collar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PetData {
    pub tame: bool,
    pub owner: Option<Uuid>,
    pub sitting: bool,
    pub collar_color: u8,
}

impl PetData {
    pub fn new(pet: &impl TamableAnimal, collar_color: u8) -> Self {
        Self {
            tame: pet.is_tame(),
            owner: pet.get_owner(),
            sitting: pet.is_in_sitting_pose(),
            collar_color,
        }
    }

    /// Applies everything except the collar, which each animal stores itself.
    pub fn apply_to(&self, pet: &impl TamableAnimal) {
        pet.set_tame(self.tame);
        pet.set_owner(self.owner);
        pet.set_ordered_to_sit(self.sitting);
        pet.set_in_sitting_pose(self.sitting);
    }
}
