use puffkin_data::screen::WindowType;
use puffkin_protocol::bedrock::client::container_set_data::CContainerSetData;

/// What the arrow of a furnace counts up to on Bedrock, whatever the recipe takes.
const FURNACE_TICKS: i32 = 200;
/// The same for the bubbles of a brewing stand.
const BREWING_TICKS: i32 = 400;
/// How often blaze powder is used, until the server knows what is in the stand.
const BREWING_FUEL: i32 = 20;

/// What Bedrock shows after `property` of an open window changed to what `properties` has now.
///
/// Java clients get the total as well, but Bedrock has a fixed one, so the progress is scaled.
pub fn container_data(
    window_type: Option<WindowType>,
    property: i16,
    properties: &[i32],
) -> Option<(i32, i32)> {
    let value = |index: usize| properties.get(index).copied().unwrap_or(0);
    let scaled = |ticks: i32, total: i32, shown: i32| {
        if total > 0 {
            (i64::from(ticks) * i64::from(shown) / i64::from(total)) as i32
        } else {
            ticks
        }
    };
    match (window_type?, property) {
        (WindowType::Furnace | WindowType::BlastFurnace | WindowType::Smoker, property) => {
            match property {
                0 => Some((CContainerSetData::FURNACE_LIT_TIME, value(0))),
                1 => Some((CContainerSetData::FURNACE_LIT_DURATION, value(1))),
                2 | 3 => Some((
                    CContainerSetData::FURNACE_TICK_COUNT,
                    scaled(value(2), value(3), FURNACE_TICKS),
                )),
                _ => None,
            }
        }
        (WindowType::BrewingStand, 0 | 2) => Some((
            CContainerSetData::BREWING_STAND_BREW_TIME,
            scaled(value(0), value(2), BREWING_TICKS),
        )),
        (WindowType::BrewingStand, 1) => {
            Some((CContainerSetData::BREWING_STAND_FUEL_AMOUNT, value(1)))
        }
        (WindowType::BrewingStand, 3) => {
            let total = if value(3) > 0 { value(3) } else { BREWING_FUEL };
            Some((CContainerSetData::BREWING_STAND_FUEL_TOTAL, total))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_scaled_to_the_ticks_that_bedrock_expects() {
        let furnace = |window, properties: [i32; 4]| container_data(Some(window), 2, &properties);
        let count = CContainerSetData::FURNACE_TICK_COUNT;
        let half = [0, 0, 50, 100];
        assert_eq!(furnace(WindowType::Furnace, half), Some((count, 100)));
        assert_eq!(furnace(WindowType::Smoker, half), Some((count, 100)));
        assert_eq!(furnace(WindowType::Furnace, [0, 0, 7, 0]), Some((count, 7)));
        // Changing only the total moves the arrow too.
        let stand = [100, 5, 200, 0];
        assert_eq!(
            container_data(Some(WindowType::BrewingStand), 2, &stand),
            Some((CContainerSetData::BREWING_STAND_BREW_TIME, 200))
        );
        assert_eq!(
            container_data(Some(WindowType::BrewingStand), 3, &stand),
            Some((CContainerSetData::BREWING_STAND_FUEL_TOTAL, 20))
        );
    }
}
