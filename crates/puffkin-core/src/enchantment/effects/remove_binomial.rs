use puffkin_data::enchantment::LevelBasedValue;
use puffkin_util::random::RandomSource;

#[derive(Clone, Debug, PartialEq)]
pub struct RemoveBinomial {
    pub chance: LevelBasedValue,
}

impl RemoveBinomial {
    #[must_use]
    pub const fn new(chance: LevelBasedValue) -> Self {
        Self { chance }
    }

    #[must_use]
    pub fn process(&self, level: i32, random: &RandomSource, input: f32) -> f32 {
        let chance = self.chance.calculate(level);
        let drop = if input > 128.0 && input * chance >= 20.0 && input * (1.0 - chance) >= 20.0 {
            let mean = f64::from((input * chance).floor());
            let sigma = f64::from(input * chance * (1.0 - chance)).sqrt();
            ((mean + random.next_gaussian() * sigma).round() as i32).clamp(0, input as i32)
        } else {
            let mut drop = 0;
            for _ in 0..input.ceil() as i32 {
                if random.next_f32() < chance {
                    drop += 1;
                }
            }
            drop
        };
        input - drop as f32
    }
}
