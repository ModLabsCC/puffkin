use super::{block_on_callback, run_blocking};
use crate::LockIgnorePoison;
use crate::puffkin::plugin::world::HostMobWithStore;

use std::sync::Arc;
use wasmtime::component::{Accessor, HasSelf, Resource};

use puffkin_util::math::vector3::Vector3;

use crate::{
    plugin::{Callback, WasmPlugin},
    state::PluginHostState,
};
use crate::{
    puffkin::plugin::{
        common::Position,
        uuid::Uuid,
        world::{
            AgeableData as WitAgeableData, BlockDirection as WitBlockDirection,
            CatData as WitCatData, CreeperData as WitCreeperData, DyeColor as WitDyeColor,
            EndermanData as WitEndermanData, Entity, FoxData as WitFoxData, HostMob,
            IronGolemData as WitIronGolemData, LivingEntity as WitLivingEntity, Mob as WitMob,
            MobData as WitMobData, PathNodeType as WitPathNodeType, SheepData as WitSheepData,
            ShulkerData as WitShulkerData, SlimeData as WitSlimeData,
            VillagerData as WitVillagerData, VillagerProfession as WitVillagerProfession,
            WolfData as WitWolfData, ZombieData as WitZombieData,
        },
    },
    uuid::UuidExt,
};
use puffkin_core::entity::ai::goal::Goal;
use puffkin_core::entity::mob::Mob as InternalMob;
use puffkin_core::entity::mob::species_data::{PetData, SpeciesData};
use puffkin_core::server::Server;

#[must_use]
pub const fn from_wit_path_node_type(
    t: WitPathNodeType,
) -> puffkin_core::entity::ai::pathfinder::node::PathType {
    use puffkin_core::entity::ai::pathfinder::node::PathType;
    match t {
        WitPathNodeType::Blocked => PathType::Blocked,
        WitPathNodeType::Open => PathType::Open,
        WitPathNodeType::Walkable => PathType::Walkable,
        WitPathNodeType::WalkableDoor => PathType::WalkableDoor,
        WitPathNodeType::Trapdoor => PathType::Trapdoor,
        WitPathNodeType::PowderSnow => PathType::PowderSnow,
        WitPathNodeType::DangerPowderSnow => PathType::DangerPowderSnow,
        WitPathNodeType::Fence => PathType::Fence,
        WitPathNodeType::Lava => PathType::Lava,
        WitPathNodeType::Water => PathType::Water,
        WitPathNodeType::WaterBorder => PathType::WaterBorder,
        WitPathNodeType::Rail => PathType::Rail,
        WitPathNodeType::UnpassableRail => PathType::UnpassableRail,
        WitPathNodeType::DangerFire => PathType::DangerFire,
        WitPathNodeType::DamageFire => PathType::DamageFire,
        WitPathNodeType::DangerOther => PathType::DangerOther,
        WitPathNodeType::DamageOther => PathType::DamageOther,
        WitPathNodeType::DoorOpen => PathType::DoorOpen,
        WitPathNodeType::DoorWoodClosed => PathType::DoorWoodClosed,
        WitPathNodeType::DoorIronClosed => PathType::DoorIronClosed,
        WitPathNodeType::Breach => PathType::Breach,
        WitPathNodeType::Leaves => PathType::Leaves,
        WitPathNodeType::StickyHoney => PathType::StickyHoney,
        WitPathNodeType::Cocoa => PathType::Cocoa,
        WitPathNodeType::DamageCautious => PathType::DamageCautious,
        WitPathNodeType::DangerTrapdoor => PathType::DangerTrapdoor,
    }
}

#[must_use]
pub const fn to_wit_dye_color(color: u8) -> WitDyeColor {
    match color {
        0 => WitDyeColor::White,
        1 => WitDyeColor::Orange,
        2 => WitDyeColor::Magenta,
        3 => WitDyeColor::LightBlue,
        4 => WitDyeColor::Yellow,
        5 => WitDyeColor::Lime,
        6 => WitDyeColor::Pink,
        7 => WitDyeColor::Gray,
        8 => WitDyeColor::LightGray,
        9 => WitDyeColor::Cyan,
        10 => WitDyeColor::Purple,
        11 => WitDyeColor::Blue,
        12 => WitDyeColor::Brown,
        13 => WitDyeColor::Green,
        14 => WitDyeColor::Red,
        _ => WitDyeColor::Black,
    }
}

#[must_use]
pub const fn from_wit_dye_color(color: WitDyeColor) -> u8 {
    match color {
        WitDyeColor::White => 0,
        WitDyeColor::Orange => 1,
        WitDyeColor::Magenta => 2,
        WitDyeColor::LightBlue => 3,
        WitDyeColor::Yellow => 4,
        WitDyeColor::Lime => 5,
        WitDyeColor::Pink => 6,
        WitDyeColor::Gray => 7,
        WitDyeColor::LightGray => 8,
        WitDyeColor::Cyan => 9,
        WitDyeColor::Purple => 10,
        WitDyeColor::Blue => 11,
        WitDyeColor::Brown => 12,
        WitDyeColor::Green => 13,
        WitDyeColor::Red => 14,
        WitDyeColor::Black => 15,
    }
}

#[must_use]
pub const fn to_wit_villager_profession(prof_id: i32) -> WitVillagerProfession {
    let prof = match puffkin_data::villager::VillagerProfession::from_i32(prof_id) {
        Some(p) => p,
        None => puffkin_data::villager::VillagerProfession::None,
    };
    match prof {
        puffkin_data::villager::VillagerProfession::None => WitVillagerProfession::None,
        puffkin_data::villager::VillagerProfession::Armorer => WitVillagerProfession::Armorer,
        puffkin_data::villager::VillagerProfession::Butcher => WitVillagerProfession::Butcher,
        puffkin_data::villager::VillagerProfession::Cartographer => {
            WitVillagerProfession::Cartographer
        }
        puffkin_data::villager::VillagerProfession::Cleric => WitVillagerProfession::Cleric,
        puffkin_data::villager::VillagerProfession::Farmer => WitVillagerProfession::Farmer,
        puffkin_data::villager::VillagerProfession::Fisherman => WitVillagerProfession::Fisherman,
        puffkin_data::villager::VillagerProfession::Fletcher => WitVillagerProfession::Fletcher,
        puffkin_data::villager::VillagerProfession::Leatherworker => {
            WitVillagerProfession::Leatherworker
        }
        puffkin_data::villager::VillagerProfession::Librarian => WitVillagerProfession::Librarian,
        puffkin_data::villager::VillagerProfession::Mason => WitVillagerProfession::Mason,
        puffkin_data::villager::VillagerProfession::Nitwit => WitVillagerProfession::Nitwit,
        puffkin_data::villager::VillagerProfession::Shepherd => WitVillagerProfession::Shepherd,
        puffkin_data::villager::VillagerProfession::Toolsmith => WitVillagerProfession::Toolsmith,
        puffkin_data::villager::VillagerProfession::Weaponsmith => {
            WitVillagerProfession::Weaponsmith
        }
    }
}

#[must_use]
pub const fn from_wit_villager_profession(
    prof: WitVillagerProfession,
) -> puffkin_data::villager::VillagerProfession {
    match prof {
        WitVillagerProfession::None => puffkin_data::villager::VillagerProfession::None,
        WitVillagerProfession::Armorer => puffkin_data::villager::VillagerProfession::Armorer,
        WitVillagerProfession::Butcher => puffkin_data::villager::VillagerProfession::Butcher,
        WitVillagerProfession::Cartographer => {
            puffkin_data::villager::VillagerProfession::Cartographer
        }
        WitVillagerProfession::Cleric => puffkin_data::villager::VillagerProfession::Cleric,
        WitVillagerProfession::Farmer => puffkin_data::villager::VillagerProfession::Farmer,
        WitVillagerProfession::Fisherman => puffkin_data::villager::VillagerProfession::Fisherman,
        WitVillagerProfession::Fletcher => puffkin_data::villager::VillagerProfession::Fletcher,
        WitVillagerProfession::Leatherworker => {
            puffkin_data::villager::VillagerProfession::Leatherworker
        }
        WitVillagerProfession::Librarian => puffkin_data::villager::VillagerProfession::Librarian,
        WitVillagerProfession::Mason => puffkin_data::villager::VillagerProfession::Mason,
        WitVillagerProfession::Nitwit => puffkin_data::villager::VillagerProfession::Nitwit,
        WitVillagerProfession::Shepherd => puffkin_data::villager::VillagerProfession::Shepherd,
        WitVillagerProfession::Toolsmith => puffkin_data::villager::VillagerProfession::Toolsmith,
        WitVillagerProfession::Weaponsmith => {
            puffkin_data::villager::VillagerProfession::Weaponsmith
        }
    }
}

#[must_use]
pub const fn to_wit_block_direction(dir: puffkin_data::BlockDirection) -> WitBlockDirection {
    match dir {
        puffkin_data::BlockDirection::Down => WitBlockDirection::Down,
        puffkin_data::BlockDirection::Up => WitBlockDirection::Up,
        puffkin_data::BlockDirection::North => WitBlockDirection::North,
        puffkin_data::BlockDirection::South => WitBlockDirection::South,
        puffkin_data::BlockDirection::West => WitBlockDirection::West,
        puffkin_data::BlockDirection::East => WitBlockDirection::East,
    }
}

#[must_use]
pub const fn from_wit_block_direction(dir: WitBlockDirection) -> puffkin_data::BlockDirection {
    match dir {
        WitBlockDirection::Down => puffkin_data::BlockDirection::Down,
        WitBlockDirection::Up => puffkin_data::BlockDirection::Up,
        WitBlockDirection::North => puffkin_data::BlockDirection::North,
        WitBlockDirection::South => puffkin_data::BlockDirection::South,
        WitBlockDirection::West => puffkin_data::BlockDirection::West,
        WitBlockDirection::East => puffkin_data::BlockDirection::East,
    }
}

fn to_wit_mob_data(data: SpeciesData) -> WitMobData {
    match data {
        SpeciesData::Sheep { color, sheared } => WitMobData::Sheep(WitSheepData {
            color: to_wit_dye_color(color),
            is_sheared: sheared,
        }),
        SpeciesData::Wolf(pet) => WitMobData::Wolf(WitWolfData {
            is_tamed: pet.tame,
            owner: pet.owner.map(|u| Uuid::to_wit(&u)),
            is_sitting: pet.sitting,
            collar_color: to_wit_dye_color(pet.collar_color),
            is_angry: false,
            is_begging: false,
        }),
        SpeciesData::Cat(pet) => WitMobData::Cat(WitCatData {
            is_tamed: pet.tame,
            owner: pet.owner.map(|u| Uuid::to_wit(&u)),
            is_sitting: pet.sitting,
            collar_color: to_wit_dye_color(pet.collar_color),
        }),
        SpeciesData::Villager {
            profession,
            level,
            xp,
        } => WitMobData::Villager(WitVillagerData {
            profession: to_wit_villager_profession(profession),
            level: level.clamp(0, 255) as u8,
            experience: xp.max(0) as u32,
        }),
        SpeciesData::Creeper {
            charged,
            fuse,
            ignited,
            explosion_radius,
        } => WitMobData::Creeper(WitCreeperData {
            is_powered: charged,
            fuse,
            is_ignited: ignited,
            explosion_radius: explosion_radius.clamp(0, 255) as u8,
        }),
        SpeciesData::Slime { size } => WitMobData::Slime(WitSlimeData { size }),
        SpeciesData::Enderman {
            carried_block,
            creepy,
        } => WitMobData::Enderman(WitEndermanData {
            carried_block_state: carried_block.map(puffkin_data::BlockStateId::as_u16),
            is_screaming: creepy,
            is_staring: creepy,
        }),
        SpeciesData::IronGolem { player_created } => WitMobData::IronGolem(WitIronGolemData {
            is_player_created: player_created,
        }),
        SpeciesData::Fox {
            sitting,
            sleeping,
            crouching,
        } => WitMobData::Fox(WitFoxData {
            is_sitting: sitting,
            is_sleeping: sleeping,
            is_crouching: crouching,
        }),
        SpeciesData::Shulker {
            attach_face,
            raw_peek,
            color,
        } => WitMobData::Shulker(WitShulkerData {
            attached_face: to_wit_block_direction(attach_face),
            peek_amount: raw_peek,
            color: color.map(to_wit_dye_color),
        }),
        SpeciesData::Zombie {
            baby,
            can_break_doors,
        } => WitMobData::Zombie(WitZombieData {
            is_baby: baby,
            can_break_doors,
        }),
    }
}

pub struct CustomWasmGoal {
    pub plugin: Arc<WasmPlugin>,
    pub goal_id: u32,
}

fn current_mob_entity(mob: &dyn InternalMob) -> Option<Arc<dyn puffkin_core::entity::EntityBase>> {
    let entity = mob.get_entity();
    entity.world.load().get_entity_by_id(entity.entity_id)
}

#[derive(Clone, Copy)]
enum GoalCall {
    Start,
    Tick,
    Stop,
}

impl CustomWasmGoal {
    fn invoke(&self, mob: &dyn InternalMob, call: GoalCall) {
        let Some(entity) = current_mob_entity(mob) else {
            return;
        };
        let world = entity.get_entity().world.load();
        let Some(server) = world.server.upgrade() else {
            return;
        };
        let goal_id = self.goal_id;
        let callback = Callback::MobGoal(goal_id);
        let plugin = Arc::clone(&self.plugin);
        let report = move |result| {
            if let Err(error) = result {
                plugin.log_failure(callback, &error);
            }
        };
        let run = async {
            let plugin_for_call = Arc::clone(&self.plugin);
            let started = self
                .plugin
                .store
                .start_guest_call(None, move |mut guest| {
                    Box::pin(async move {
                        let (server_resource, entity_resource) = guest.with(|mut store| {
                            let server = store.data_mut().server.clone().ok_or_else(|| {
                                wasmtime::Error::msg("Wasm plugin server is not available")
                            })?;
                            let server_resource = store.data_mut().add(server)?;
                            let server_rep = server_resource.rep();
                            let entity_resource = match store.data_mut().add(entity) {
                                Ok(resource) => resource,
                                Err(error) => {
                                    let _ = store.data_mut().resource_table.delete::<Arc<Server>>(
                                        wasmtime::component::Resource::new_own(server_rep),
                                    );
                                    return Err(error);
                                }
                            };
                            Ok::<_, wasmtime::Error>((server_resource, entity_resource))
                        })?;
                        let instance = plugin_for_call.instance::<crate::Plugin>();
                        match call {
                            GoalCall::Start => {
                                instance
                                    .call_handle_ai_goal_start(
                                        &mut guest,
                                        goal_id,
                                        server_resource,
                                        entity_resource,
                                    )
                                    .await
                            }
                            GoalCall::Tick => {
                                instance
                                    .call_handle_ai_goal_tick(
                                        &mut guest,
                                        goal_id,
                                        server_resource,
                                        entity_resource,
                                    )
                                    .await
                            }
                            GoalCall::Stop => {
                                instance
                                    .call_handle_ai_goal_stop(
                                        &mut guest,
                                        goal_id,
                                        server_resource,
                                        entity_resource,
                                    )
                                    .await
                            }
                        }
                    })
                })
                .await;
            let result = match started {
                Ok(call) => {
                    let late = report.clone();
                    self.plugin.finish_in_time(callback, call, late).await
                }
                Err(error) => Some(Err(error)),
            };
            if let Some(result) = result {
                report(result);
            }
        };

        block_on_callback(&server.runtime, run);
    }
}

impl Goal for CustomWasmGoal {
    fn can_start(&mut self, _mob: &dyn InternalMob) -> bool {
        false
    }

    fn should_continue(&mut self, _mob: &dyn InternalMob) -> bool {
        false
    }

    fn start(&mut self, mob: &dyn InternalMob) {
        self.invoke(mob, GoalCall::Start);
    }

    fn tick(&mut self, mob: &dyn InternalMob) {
        self.invoke(mob, GoalCall::Tick);
    }

    fn stop(&mut self, mob: &dyn InternalMob) {
        self.invoke(mob, GoalCall::Stop);
    }
}

impl HostMob for PluginHostState {
    fn as_entity(&mut self, this: Resource<WitMob>) -> wasmtime::Result<Resource<Entity>> {
        self.add(self.get(&this)?.clone())
    }

    fn as_living(&mut self, this: Resource<WitMob>) -> wasmtime::Result<Resource<WitLivingEntity>> {
        self.add(self.get(&this)?.clone())
    }

    fn add_ai_goal(
        &mut self,
        this: Resource<WitMob>,
        priority: u8,
        goal: crate::puffkin::plugin::world::BuiltinAiGoal,
    ) -> wasmtime::Result<()> {
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            let mob_entity = mob.get_mob_entity();
            match goal {
                crate::puffkin::plugin::world::BuiltinAiGoal::Swim => {
                    mob_entity.add_goal(
                        priority,
                        puffkin_core::entity::ai::goal::swim::SwimGoal::default(),
                    );
                }
                crate::puffkin::plugin::world::BuiltinAiGoal::WanderAround(speed) => {
                    mob_entity.add_goal(
                        priority,
                        puffkin_core::entity::ai::goal::wander_around::WanderAroundGoal::new(
                            f64::from(speed),
                        ),
                    );
                }
                crate::puffkin::plugin::world::BuiltinAiGoal::MeleeAttack(speed) => {
                    mob_entity.add_goal(
                        priority,
                        puffkin_core::entity::ai::goal::melee_attack::MeleeAttackGoal::new(
                            f64::from(speed),
                            false,
                        ),
                    );
                }
                crate::puffkin::plugin::world::BuiltinAiGoal::LookAtPlayer(range) => {
                    let Some(mob) = entity.clone().into_mob() else {
                        return Ok(());
                    };
                    mob_entity.add_goal(
                        priority,
                        puffkin_core::entity::ai::goal::look_at_entity::LookAtEntityGoal::new(
                            Arc::downgrade(&mob),
                            &puffkin_data::entity::EntityType::PLAYER,
                            range,
                            0.02,
                            false,
                        ),
                    );
                }
                crate::puffkin::plugin::world::BuiltinAiGoal::LookAround => {
                    mob_entity.add_goal(
                        priority,
                        puffkin_core::entity::ai::goal::look_around::RandomLookAroundGoal::default(
                        ),
                    );
                }
                crate::puffkin::plugin::world::BuiltinAiGoal::EscapeDanger(speed) => {
                    mob_entity.add_goal(
                        priority,
                        *puffkin_core::entity::ai::goal::escape_danger::EscapeDangerGoal::new(
                            f64::from(speed),
                        ),
                    );
                }
                crate::puffkin::plugin::world::BuiltinAiGoal::ZombieAttack(speed) => {
                    mob_entity.add_goal(
                        priority,
                        *puffkin_core::entity::ai::goal::zombie_attack::ZombieAttackGoal::new(
                            f64::from(speed),
                            false,
                        ),
                    );
                }
                // TODO: the goals that are still only in the crate of the mobs.
                other => tracing::warn!("Plugins can't give mobs the goal {other:?} yet"),
            }
        }
        Ok(())
    }

    fn add_custom_ai_goal(
        &mut self,
        this: Resource<WitMob>,
        priority: u8,
        goal_id: u32,
    ) -> wasmtime::Result<()> {
        let Some(plugin) = self.plugin.as_ref().and_then(std::sync::Weak::upgrade) else {
            return Err(wasmtime::Error::msg("Plugin not active"));
        };
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            let mob_entity = mob.get_mob_entity();
            mob_entity.add_goal(priority, CustomWasmGoal { plugin, goal_id });
        }
        Ok(())
    }

    fn set_ai_disabled(&mut self, this: Resource<WitMob>, disabled: bool) -> wasmtime::Result<()> {
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            mob.get_mob_entity().set_no_ai(disabled);
        }
        Ok(())
    }

    fn is_ai_disabled(&mut self, this: Resource<WitMob>) -> wasmtime::Result<bool> {
        let entity = self.get(&this)?;
        Ok(entity
            .get_mob()
            .is_none_or(|mob| mob.get_mob_entity().is_no_ai()))
    }

    fn set_target(
        &mut self,
        this: Resource<WitMob>,
        target: Option<Resource<Entity>>,
    ) -> wasmtime::Result<()> {
        let entity = self.get(&this)?.clone();
        let target_entity = target.map(|t| self.take(t)).transpose()?;
        if let Some(mob) = entity.get_mob() {
            mob.get_mob_entity().set_target(target_entity);
        }
        Ok(())
    }

    fn get_target(&mut self, this: Resource<WitMob>) -> wasmtime::Result<Option<Resource<Entity>>> {
        let entity = self.get(&this)?;
        if let Some(target) = entity
            .get_mob()
            .and_then(|mob| mob.get_mob_entity().get_target())
        {
            return Ok(Some(self.add(target)?));
        }
        Ok(None)
    }

    fn navigate_to_pos(
        &mut self,
        this: Resource<WitMob>,
        pos: Position,
        speed: f64,
    ) -> wasmtime::Result<bool> {
        let entity = self.get(&this)?;
        Ok(entity.get_mob().is_some_and(|mob| {
            let mob_pos = entity.get_entity().pos.load();
            let dest = Vector3::new(pos.0, pos.1, pos.2);
            mob.get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .set_progress(puffkin_core::entity::ai::pathfinder::NavigatorGoal::new(
                    mob_pos, dest, speed,
                ));
            true
        }))
    }

    fn navigate_to_entity(
        &mut self,
        this: Resource<WitMob>,
        target: Resource<Entity>,
        speed: f64,
    ) -> wasmtime::Result<bool> {
        let entity = self.get(&this)?.clone();
        let target_entity = self.take(target)?;
        Ok(entity.get_mob().is_some_and(|mob| {
            let mob_pos = entity.get_entity().pos.load();
            let target_pos = target_entity.get_entity().pos.load();
            mob.get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .set_progress(puffkin_core::entity::ai::pathfinder::NavigatorGoal::new(
                    mob_pos, target_pos, speed,
                ));
            mob.get_mob_entity()
                .look_control
                .lock_ignore_poison()
                .look_at_entity(mob, &target_entity);
            true
        }))
    }

    fn stop_navigation(&mut self, this: Resource<WitMob>) -> wasmtime::Result<()> {
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            mob.get_mob_entity().navigator.lock_ignore_poison().stop();
        }
        Ok(())
    }

    fn is_navigating(&mut self, this: Resource<WitMob>) -> wasmtime::Result<bool> {
        let entity = self.get(&this)?;
        Ok(entity.get_mob().is_some_and(|mob| {
            let is_idle = mob
                .get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .is_idle();
            !is_idle
        }))
    }

    fn has_reached_destination(&mut self, this: Resource<WitMob>) -> wasmtime::Result<bool> {
        let entity = self.get(&this)?;
        Ok(entity.get_mob().is_none_or(|mob| {
            mob.get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .is_idle()
        }))
    }

    fn set_navigation_speed(&mut self, this: Resource<WitMob>, speed: f64) -> wasmtime::Result<()> {
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            mob.get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .set_speed(speed);
        }
        Ok(())
    }

    fn can_reach(
        &mut self,
        this: Resource<WitMob>,
        pos: Position,
        max_distance: f32,
    ) -> wasmtime::Result<bool> {
        let entity = self.get(&this)?;
        Ok(entity.get_mob().is_some_and(|mob| {
            let living = &mob.get_mob_entity().living_entity;
            let dest = Vector3::new(pos.0, pos.1, pos.2);
            mob.get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .can_reach_within(living, dest, max_distance)
        }))
    }

    fn set_pathfinding_malus(
        &mut self,
        this: Resource<WitMob>,
        node_type: WitPathNodeType,
        malus: f32,
    ) -> wasmtime::Result<()> {
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            let internal_type = from_wit_path_node_type(node_type);
            mob.get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .set_pathfinding_malus(internal_type, malus);
        }
        Ok(())
    }

    fn get_pathfinding_malus(
        &mut self,
        this: Resource<WitMob>,
        node_type: WitPathNodeType,
    ) -> wasmtime::Result<f32> {
        let entity = self.get(&this)?;
        Ok(entity.get_mob().map_or(0.0, |mob| {
            let internal_type = from_wit_path_node_type(node_type);
            mob.get_mob_entity()
                .navigator
                .lock_ignore_poison()
                .get_pathfinding_malus(internal_type)
        }))
    }

    fn look_at(&mut self, this: Resource<WitMob>, pos: Position) -> wasmtime::Result<()> {
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            mob.get_mob_entity()
                .look_control
                .lock_ignore_poison()
                .look_at(mob, pos.0, pos.1, pos.2);
        }
        Ok(())
    }

    fn look_at_entity(
        &mut self,
        this: Resource<WitMob>,
        target: Resource<Entity>,
    ) -> wasmtime::Result<()> {
        let target_entity = self.take(target)?;
        let entity = self.get(&this)?;
        if let Some(mob) = entity.get_mob() {
            mob.get_mob_entity()
                .look_control
                .lock_ignore_poison()
                .look_at_entity(mob, &target_entity);
        }
        Ok(())
    }

    fn get_mob_data(&mut self, this: Resource<WitMob>) -> wasmtime::Result<WitMobData> {
        let entity = self.get(&this)?;
        if let Some(data) = entity.get_mob().and_then(InternalMob::species_data) {
            return Ok(to_wit_mob_data(data));
        }

        if let Some(living) = entity.get_living_entity() {
            let age = living.entity.age.load(std::sync::atomic::Ordering::Relaxed);
            return Ok(WitMobData::Ageable(WitAgeableData {
                is_baby: age < 0,
                age,
                in_love_ticks: 0,
            }));
        }

        Ok(WitMobData::Generic)
    }

    fn set_mob_data(&mut self, this: Resource<WitMob>, data: WitMobData) -> wasmtime::Result<bool> {
        let entity = self.get(&this)?;
        let data = match data {
            WitMobData::Sheep(sheep) => SpeciesData::Sheep {
                color: from_wit_dye_color(sheep.color),
                sheared: sheep.is_sheared,
            },
            WitMobData::Wolf(wolf) => SpeciesData::Wolf(PetData {
                tame: wolf.is_tamed,
                owner: wolf.owner.map(|u| Uuid::from_wit(&u)),
                sitting: wolf.is_sitting,
                collar_color: from_wit_dye_color(wolf.collar_color),
            }),
            WitMobData::Cat(cat) => SpeciesData::Cat(PetData {
                tame: cat.is_tamed,
                owner: cat.owner.map(|u| Uuid::from_wit(&u)),
                sitting: cat.is_sitting,
                collar_color: from_wit_dye_color(cat.collar_color),
            }),
            WitMobData::Villager(villager) => SpeciesData::Villager {
                profession: from_wit_villager_profession(villager.profession) as i32,
                level: i32::from(villager.level),
                xp: villager.experience as i32,
            },
            WitMobData::Creeper(creeper) => SpeciesData::Creeper {
                charged: creeper.is_powered,
                fuse: creeper.fuse,
                ignited: creeper.is_ignited,
                explosion_radius: i32::from(creeper.explosion_radius),
            },
            WitMobData::Slime(slime) => SpeciesData::Slime { size: slime.size },
            WitMobData::Enderman(enderman) => SpeciesData::Enderman {
                carried_block: enderman
                    .carried_block_state
                    .and_then(puffkin_data::BlockStateId::from_raw),
                creepy: enderman.is_screaming || enderman.is_staring,
            },
            WitMobData::IronGolem(golem) => SpeciesData::IronGolem {
                player_created: golem.is_player_created,
            },
            WitMobData::Fox(fox) => SpeciesData::Fox {
                sitting: fox.is_sitting,
                sleeping: fox.is_sleeping,
                crouching: fox.is_crouching,
            },
            WitMobData::Shulker(shulker) => SpeciesData::Shulker {
                attach_face: from_wit_block_direction(shulker.attached_face),
                raw_peek: shulker.peek_amount,
                color: shulker.color.map(from_wit_dye_color),
            },
            WitMobData::Zombie(zombie) => SpeciesData::Zombie {
                baby: zombie.is_baby,
                can_break_doors: zombie.can_break_doors,
            },
            WitMobData::Ageable(ageable) => {
                let Some(living) = entity.get_living_entity() else {
                    return Ok(false);
                };
                let age = if ageable.is_baby && ageable.age >= 0 {
                    -24000
                } else {
                    ageable.age
                };
                living
                    .entity
                    .age
                    .store(age, std::sync::atomic::Ordering::Relaxed);
                return Ok(true);
            }
            WitMobData::Generic => return Ok(true),
        };

        Ok(entity
            .get_mob()
            .is_some_and(|mob| mob.set_species_data(&data)))
    }

    fn set_freeze_ticks(&mut self, this: Resource<WitMob>, ticks: i32) -> wasmtime::Result<()> {
        let entity = self.get(&this)?;
        entity.get_entity().set_frozen_ticks(ticks);
        Ok(())
    }

    fn get_freeze_ticks(&mut self, this: Resource<WitMob>) -> wasmtime::Result<i32> {
        let entity = self.get(&this)?;
        Ok(entity.get_entity().get_frozen_ticks())
    }

    fn drop(&mut self, rep: Resource<WitMob>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl HostMobWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn clear_ai_goals(
        accessor: &Accessor<PluginHostState, Self>,
        this: Resource<WitMob>,
    ) -> wasmtime::Result<()> {
        let entity = accessor.with(|mut host| -> wasmtime::Result<_> {
            let state = host.get();
            let entity = state.get(&this)?.clone();
            Ok(entity)
        })?;
        run_blocking(accessor, move || {
            if let Some(mob) = entity.get_mob() {
                mob.get_mob_entity().clear_ai_goals(mob);
            }
        })
        .await
    }
}
