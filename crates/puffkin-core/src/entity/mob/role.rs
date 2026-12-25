//! What the server needs from single kinds of mobs. The mobs themselves are in `puffkin-mobs`.

use puffkin_data::damage::DamageType;
use puffkin_util::math::position::BlockPos;
use uuid::Uuid;

use super::Mob;
use crate::entity::{EntityBase, decoration::end_crystal::EndCrystalEntity};
use crate::world::World;

/// A mob that a part of the server treats specially.
pub enum MobRole<'a> {
    Bee(&'a dyn Bee),
    Creaking(&'a dyn Creaking),
    EnderDragon(&'a dyn EnderDragon),
    Sheep(&'a dyn Sheep),
    WanderingTrader(&'a dyn WanderingTrader),
}

pub trait Bee: Mob {
    fn saved_flower_pos(&self) -> Option<BlockPos>;
    fn set_saved_flower_pos(&self, pos: BlockPos);
    fn set_hive_pos(&self, pos: BlockPos);
    fn drop_off_nectar(&self);
    fn set_cannot_enter_hive_ticks(&self, ticks: i32);
}

pub trait Creaking: Mob {
    fn get_home_pos(&self) -> Option<BlockPos>;
    fn set_transient(&self, pos: BlockPos);
    fn is_live_in_world(&self, world: &World) -> bool;
    fn player_is_stuck_in_you(&self) -> bool;
    fn tear_down(&self);
    fn start_teardown(
        &self,
        damage_type: DamageType,
        source: Option<&dyn EntityBase>,
        cause: Option<&dyn EntityBase>,
    );
}

pub trait EnderDragon: Mob {
    /// The crystal of the ritual that summoned this dragon.
    fn summoning_crystal(&self) -> Option<Uuid>;
    fn set_summoning_crystal(&self, crystal: Option<Uuid>);
    fn start_fight(&self, origin: BlockPos);
    fn on_crystal_destroyed(&self, crystal: &EndCrystalEntity, cause: Option<&dyn EntityBase>);
}

pub trait Sheep: Mob {
    fn is_sheared(&self) -> bool;
    fn set_sheared(&self, sheared: bool);
    fn set_color(&self, color: u8);
}

pub trait WanderingTrader: Mob {
    fn set_despawn_delay(&self, delay: i32);
    fn set_wander_target(&self, target: Option<BlockPos>);
}
