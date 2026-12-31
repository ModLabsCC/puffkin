use crate::data_component_impl::{DataComponentImpl, full_id};
use puffkin_nbt::tag::NbtTag;
use std::borrow::Cow;

// With `full_id` for the ones that are entries of a registry.
macro_rules! string_variant {
    ($name:ident, $struct_name:ident) => {
        string_variant!($name, $struct_name, str::to_string);
    };
    ($name:ident, $struct_name:ident, $read:expr) => {
        #[derive(Clone, Debug, Hash, PartialEq, Eq)]
        pub struct $struct_name {
            pub value: Cow<'static, str>,
        }
        impl $struct_name {
            pub fn read_data(data: &NbtTag) -> Option<Self> {
                data.extract_string().map(|v| Self {
                    value: Cow::Owned($read(v)),
                })
            }
        }
        impl DataComponentImpl for $struct_name {
            fn write_data(&self) -> NbtTag {
                NbtTag::String(self.value.clone().into_owned().into())
            }
            default_impl!($name);
        }
    };
}

string_variant!(VillagerVariant, VillagerVariantImpl, full_id);
string_variant!(WolfVariant, WolfVariantImpl, full_id);
string_variant!(WolfSoundVariant, WolfSoundVariantImpl, full_id);
string_variant!(WolfCollar, WolfCollarImpl);
string_variant!(FoxVariant, FoxVariantImpl);
string_variant!(SalmonSize, SalmonSizeImpl);
string_variant!(ParrotVariant, ParrotVariantImpl);
string_variant!(TropicalFishPattern, TropicalFishPatternImpl);
string_variant!(TropicalFishBaseColor, TropicalFishBaseColorImpl);
string_variant!(TropicalFishPatternColor, TropicalFishPatternColorImpl);
string_variant!(MooshroomVariant, MooshroomVariantImpl);
string_variant!(RabbitVariant, RabbitVariantImpl);
string_variant!(PigVariant, PigVariantImpl, full_id);
string_variant!(PigSoundVariant, PigSoundVariantImpl, full_id);
string_variant!(CowVariant, CowVariantImpl, full_id);
string_variant!(CowSoundVariant, CowSoundVariantImpl, full_id);
string_variant!(ChickenVariant, ChickenVariantImpl, full_id);
string_variant!(ChickenSoundVariant, ChickenSoundVariantImpl, full_id);
string_variant!(ZombieNautilusVariant, ZombieNautilusVariantImpl, full_id);
string_variant!(FrogVariant, FrogVariantImpl, full_id);
string_variant!(HorseVariant, HorseVariantImpl);
string_variant!(PaintingVariant, PaintingVariantImpl, full_id);
string_variant!(LlamaVariant, LlamaVariantImpl);
string_variant!(AxolotlVariant, AxolotlVariantImpl);
string_variant!(CatVariant, CatVariantImpl, full_id);
string_variant!(CatSoundVariant, CatSoundVariantImpl, full_id);
string_variant!(CatCollar, CatCollarImpl);
string_variant!(SheepColor, SheepColorImpl);
string_variant!(ShulkerColor, ShulkerColorImpl);
