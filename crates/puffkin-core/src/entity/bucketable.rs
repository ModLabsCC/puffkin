use std::sync::{Arc, atomic::Ordering::Relaxed};

use puffkin_data::{
    data_component_impl::{BucketEntityDataImpl, CustomNameImpl},
    item::Item,
    item_stack::ItemStack,
    sound::Sound,
};
use puffkin_nbt::compound::NbtCompound;

use super::{mob::Mob, player::Player};

pub trait Bucketable: Mob {
    fn is_from_bucket(&self) -> bool;
    fn set_from_bucket(&self, from_bucket: bool);
    fn bucket_item(&self) -> &'static Item;
    fn pickup_sound(&self) -> Sound;

    fn save_to_bucket_tag(&self, bucket: &mut ItemStack) {
        self.save_default_data_to_bucket_tag(bucket);
    }

    fn save_default_data_to_bucket_tag(&self, bucket: &mut ItemStack) {
        let entity = self.get_entity();
        let mob = self.get_mob_entity();
        if let Some(name) = entity.custom_name.load().as_ref() {
            bucket.set_data_component(CustomNameImpl { name: name.clone() });
        }
        let mut nbt = NbtCompound::new();
        for (key, value) in [
            ("NoAI", mob.is_no_ai()),
            ("Silent", entity.is_silent()),
            ("NoGravity", entity.has_no_gravity()),
            ("Glowing", entity.has_glowing_tag.load(Relaxed)),
            ("Invulnerable", entity.invulnerable.load(Relaxed)),
            (
                "PersistenceRequired",
                mob.persistence_required.load(Relaxed),
            ),
        ] {
            if value {
                nbt.put_bool(key, true);
            }
        }
        nbt.put_float("Health", mob.living_entity.health.load());
        bucket.set_data_component(BucketEntityDataImpl { nbt: Some(nbt) });
    }

    fn load_from_bucket_tag(&self, nbt: &NbtCompound) {
        self.load_default_data_from_bucket_tag(nbt);
    }

    fn load_default_data_from_bucket_tag(&self, nbt: &NbtCompound) {
        let entity = self.get_entity();
        let mob = self.get_mob_entity();
        if let Some(value) = nbt.get_bool("NoAI") {
            mob.set_no_ai(value);
        }
        if let Some(value) = nbt.get_bool("Silent") {
            entity.set_silent(value);
        }
        if let Some(value) = nbt.get_bool("NoGravity") {
            entity.set_has_no_gravity(value);
        }
        if let Some(value) = nbt.get_bool("Glowing") {
            entity.set_glowing(value);
        }
        if let Some(value) = nbt.get_bool("Invulnerable") {
            entity.set_invulnerable(value);
        }
        if nbt.get_bool("PersistenceRequired") == Some(true) {
            mob.persistence_required.store(true, Relaxed);
        }
        if let Some(health) = nbt.get_float("Health") {
            mob.living_entity.set_health(health);
        }
    }
}

pub fn bucket_mob_pickup(
    player: &Arc<Player>,
    stack: &mut ItemStack,
    mob: &dyn Bucketable,
) -> Option<bool> {
    let entity = mob.get_entity();
    if !stack.item.works_like(&Item::WATER_BUCKET)
        || !entity.is_alive()
        || mob.get_mob_entity().living_entity.is_dead_or_dying()
    {
        return None;
    }
    let world = entity.world.load();
    if let Some(server) = world.server.upgrade() {
        let mut event =
            crate::plugin::api::events::player::player_bucket_entity::PlayerBucketEntityEvent {
                player: player.clone(),
                entity_id: entity.entity_id,
                bucket_item: mob.bucket_item().registry_key.to_string(),
                cancelled: false,
            };
        event = server.plugin_manager.fire_blocking(&server, event);
        if event.cancelled {
            return Some(true);
        }
    }
    if entity.has_leash_data() && !entity.drop_leash() {
        return Some(true);
    }
    if !entity.is_silent() {
        world.play_sound(
            mob.pickup_sound(),
            puffkin_data::sound::SoundCategory::Neutral,
            &entity.pos.load(),
        );
    }
    let mut bucket = ItemStack::new(1, mob.bucket_item());
    mob.save_to_bucket_tag(&mut bucket);
    crate::item::common::bucket::give_filled_mob_bucket(stack, player, bucket);
    entity.remove();
    Some(true)
}
