use puffkin_core::block::common::daylight_detector;

use puffkin_data::game_event::GameEvent;
use puffkin_macros::puffkin_block;
use puffkin_world::world::BlockFlags;

use puffkin_core::block::{
    BlockActionResult, BlockBehaviour, BrokenArgs, EmitsRedstonePowerArgs, GetRedstonePowerArgs,
    NormalUseArgs,
};

#[puffkin_block("minecraft:daylight_detector")]
pub struct DaylightDetectorBlock;

impl BlockBehaviour for DaylightDetectorBlock {
    fn broken(&self, args: BrokenArgs<'_>) {
        args.world.remove_block_entity(args.position);
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        let player_abilities = args
            .player
            .abilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !player_abilities.allow_modify_world {
            return BlockActionResult::Pass;
        }

        let state = args.world.get_block_state(args.position);
        let mut props = daylight_detector::DaylightDetectorProperties::from_state_id(state.id);
        props.inverted = !props.inverted;

        let new_state = props.to_state_id(args.block);
        args.world
            .set_block_state(args.position, new_state, BlockFlags::NOTIFY_LISTENERS);
        args.world.emit_game_event(
            GameEvent::BlockChange.name(),
            args.position.to_centered_f64(),
        );

        daylight_detector::update_signal_strength(args.world, args.position);

        BlockActionResult::Success
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let props = daylight_detector::DaylightDetectorProperties::from_state_id(args.state.id);
        props.power
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use puffkin_core::block::common::daylight_detector;
    use puffkin_core::world::calculate_celestial_angle;

    #[test]
    fn daylight_detector_matches_vanilla_day_cycle_and_shade() {
        // Outputs from vanilla 26.3 DaylightDetectorBlock.updateSignalStrength.
        for (time, sky_brightness, normal, inverted) in [
            (0, 15, 7, 0),
            (6000, 15, 15, 0),
            (12000, 15, 7, 0),
            (18000, 4, 0, 11),
            (6000, 0, 0, 15),
            (6000, 5, 5, 10),
            (6000, 10, 10, 5),
        ] {
            let angle = calculate_celestial_angle(time) * 360.0 * (std::f32::consts::PI / 180.0);
            for (is_inverted, expected) in [(false, normal), (true, inverted)] {
                assert_eq!(
                    daylight_detector::calculate_signal_strength(
                        sky_brightness,
                        angle,
                        is_inverted,
                    ),
                    expected,
                    "time={time}, sky={sky_brightness}, inverted={is_inverted}",
                );
            }
        }
    }

    #[test]
    fn daylight_detector_matches_vanilla_cosine_rounding_boundaries() {
        // Vanilla's Mth.cos lookup changes the rounding boundary on both sides of noon.
        for (time, sky_brightness, expected) in [
            (2446, 15, 12),
            (2447, 15, 12),
            (2448, 15, 13),
            (7821, 13, 13),
            (7822, 13, 13),
            (7823, 13, 12),
        ] {
            let angle = calculate_celestial_angle(time) * 360.0 * (std::f32::consts::PI / 180.0);
            assert_eq!(
                daylight_detector::calculate_signal_strength(sky_brightness, angle, false),
                expected,
                "time={time}, sky={sky_brightness}",
            );
        }
    }
}
