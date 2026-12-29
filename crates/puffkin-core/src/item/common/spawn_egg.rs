//! What a stack says about the entity it creates.

use crate::entity::EntityBase;
use crate::entity::player::Player;
use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::{
    AxolotlVariantImpl, CatCollarImpl, CatSoundVariantImpl, CatVariantImpl,
    ChickenSoundVariantImpl, ChickenVariantImpl, CowSoundVariantImpl, CowVariantImpl,
    CustomNameImpl, EntityDataImpl, FoxVariantImpl, FrogVariantImpl, HorseVariantImpl,
    LlamaVariantImpl, MooshroomVariantImpl, PaintingVariantImpl, ParrotVariantImpl,
    PigSoundVariantImpl, PigVariantImpl, RabbitVariantImpl, SalmonSizeImpl, SheepColorImpl,
    ShulkerColorImpl, TropicalFishBaseColorImpl, TropicalFishPatternColorImpl,
    TropicalFishPatternImpl, VillagerVariantImpl, WolfCollarImpl, WolfSoundVariantImpl,
    WolfVariantImpl, ZombieNautilusVariantImpl,
};
use puffkin_data::entity::EntityType;
use puffkin_data::entity::entity_from_egg;
use puffkin_data::item_stack::ItemStack;
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::permission::PermissionLvl;

/// Vanilla's `EntityTypes.OP_ONLY_CUSTOM_DATA`.
///
/// Types whose `entity_data` only a server operator may set. None of them has a spawn egg today, but a datapack-authored loot table
/// can still hand out an item with this component, so the gate is checked here too.
#[must_use]
pub fn only_op_can_set_nbt(entity_type: &EntityType) -> bool {
    std::ptr::eq(entity_type, &EntityType::FALLING_BLOCK)
        || std::ptr::eq(entity_type, &EntityType::COMMAND_BLOCK_MINECART)
        || std::ptr::eq(entity_type, &EntityType::SPAWNER_MINECART)
}

/// Permission node for op-only `entity_data`, so permission plugins can grant or deny it.
pub const NBT_PLACE_PERMISSION: &str = "minecraft:nbt.place";

/// Vanilla `PlayerList.isOp`: any ops list entry, whatever its level, passes the node's
/// `Op(One)` default, so without plugins or attachments the result matches vanilla.
pub fn can_place_op_nbt(player: &Player) -> bool {
    let world = player.world();
    let Some(server) = world.server.upgrade() else {
        return false;
    };
    let Some(player) = world.get_player_by_uuid(player.gameprofile.id) else {
        return false;
    };
    let is_op = server
        .data
        .operator_config
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_entry(&player.gameprofile.id)
        .is_some();
    let level = if is_op {
        PermissionLvl::Four
    } else {
        PermissionLvl::Zero
    };
    player.has_permission_at_level(&server, NBT_PLACE_PERMISSION, level)
}

/// Resolves the `EntityType` of a spawn egg stack from its `minecraft:entity_data` component
/// (`SpawnEggItem.getType(ItemStack)` in `26.3`), falling back to the base egg mapping if stripped.
#[must_use]
pub fn entity_type_from_spawn_egg_stack(stack: &ItemStack) -> Option<&'static EntityType> {
    stack
        .get_data_component::<EntityDataImpl>()
        .and_then(EntityDataImpl::get_entity_type)
        .or_else(|| entity_from_egg(stack.item.base().id))
}

/// Loads the stack's `entity_data` NBT into the mob. Identity and placement stay as spawned.
///
/// `user` is the player who caused the spawn, matching vanilla's `updateCustomEntityTag` user
/// argument; it is `None` for non-player sources such as a dispenser.
pub fn apply_entity_data(item: &ItemStack, mob: &dyn EntityBase, user: Option<&Player>) {
    let Some(comp) = item.get_data_component::<EntityDataImpl>() else {
        return;
    };
    let Some(nbt) = comp.nbt.as_ref() else {
        return;
    };
    let entity_type = mob.get_entity().entity_type;
    // Vanilla EntityType.updateCustomEntityTag loads the data only into the type it names.
    if comp
        .get_entity_type()
        .is_some_and(|expected| expected.id != entity_type.id)
    {
        return;
    }
    if only_op_can_set_nbt(entity_type) && !user.is_some_and(can_place_op_nbt) {
        return;
    }
    let mut nbt = nbt.clone();
    for key in ["id", "UUID", "Pos"] {
        nbt.child_tags.remove(key);
    }
    if !nbt.is_empty() {
        // Vanilla TypedEntityData.loadInto merges into the mob's own save so unset keys keep their state.
        let mut merged = NbtCompound::new();
        mob.write_nbt(&mut merged);
        merged.merge(&nbt);
        mob.read_nbt_non_mut(&merged);
    }
}

/// Vanilla `EntityType.appendDefaultStackConfig`: item components first, `entity_data` last.
pub fn apply_entity_variant(item: &ItemStack, mob: &dyn EntityBase, user: Option<&Player>) {
    apply_variant(item, mob);
    apply_entity_data(item, mob, user);
}

pub fn apply_variant(item: &ItemStack, mob: &dyn EntityBase) {
    if let Some(custom_name) = item.get_data_component::<CustomNameImpl>() {
        mob.set_custom_name(custom_name.name.clone());
    }
    macro_rules! apply_variant {
        ($($ty:ty),+ $(,)?) => {
            $(
                if let Some(comp) = item.get_data_component::<$ty>() {
                    mob.set_variant_name(&comp.value);
                }
            )+
        };
    }
    apply_variant!(
        ChickenVariantImpl,
        FrogVariantImpl,
        CatVariantImpl,
        VillagerVariantImpl,
        FoxVariantImpl,
        MooshroomVariantImpl,
        RabbitVariantImpl,
        PigVariantImpl,
        CowVariantImpl,
        HorseVariantImpl,
        LlamaVariantImpl,
        AxolotlVariantImpl,
        SheepColorImpl,
        ShulkerColorImpl,
        ZombieNautilusVariantImpl,
        SalmonSizeImpl,
        ParrotVariantImpl,
    );

    macro_rules! apply_component {
        ($($ty:ty => $component:ident),+ $(,)?) => {
            $(
                if let Some(comp) = item.get_data_component::<$ty>() {
                    mob.apply_implicit_component(DataComponent::$component, &comp.value);
                }
            )+
        };
    }
    apply_component!(
        WolfVariantImpl => WolfVariant,
        WolfSoundVariantImpl => WolfSoundVariant,
        WolfCollarImpl => WolfCollar,
        CatCollarImpl => CatCollar,
        TropicalFishPatternImpl => TropicalFishPattern,
        TropicalFishBaseColorImpl => TropicalFishBaseColor,
        TropicalFishPatternColorImpl => TropicalFishPatternColor,
    );

    macro_rules! apply_sound_variant {
        ($($ty:ty),+ $(,)?) => {
            $(
                if let Some(comp) = item.get_data_component::<$ty>() {
                    mob.set_sound_variant_name(&comp.value);
                }
            )+
        };
    }
    apply_sound_variant!(
        CatSoundVariantImpl,
        PigSoundVariantImpl,
        CowSoundVariantImpl,
        ChickenSoundVariantImpl,
    );

    if let Some(comp) = item.get_data_component::<PaintingVariantImpl>()
        && mob
            .cast_any()
            .is::<crate::entity::decoration::painting::PaintingEntity>()
    {
        mob.set_variant_name(&comp.value);
    }
}
