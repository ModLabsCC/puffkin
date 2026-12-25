//! Wither rose rules that bees share with the block.

use puffkin_data::effect::StatusEffect;

#[must_use]
pub const fn bee_interaction_effect() -> puffkin_data::potion::Effect {
    puffkin_data::potion::Effect {
        effect_type: &StatusEffect::WITHER,
        duration: 40,
        amplifier: 0,
        ambient: false,
        show_particles: true,
        show_icon: true,
        blend: true,
    }
}
