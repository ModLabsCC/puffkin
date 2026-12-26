//! Vanilla `AreaEffectCloudDurationScaleFix` (data version 4296).

use puffkin_nbt::compound::NbtCompound;

use super::v3818_area_effect_cloud_potion::AREA_EFFECT_CLOUD;
use crate::{DataFixType, FixContext, fixes::util::visit_entity};

const DURATION_SCALE: f32 = 0.25;

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    visit_entity(fix_type, nbt, AREA_EFFECT_CLOUD, &mut |cloud| {
        cloud.put_float("potion_duration_scale", DURATION_SCALE);
    });
}
