use puffkin_data::BlockState;
use puffkin_util::{
    math::position::BlockPos,
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::block_predicate::BlockPredicate;
use crate::generation::proto_chunk::GenerationCache;
use crate::world::WorldPortalExt;

#[derive(Debug)]
pub struct SpikeFeature {
    pub state: &'static BlockState,
    pub can_place_on: BlockPredicate,
    pub can_replace: BlockPredicate,
}

impl SpikeFeature {
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
        mut origin: BlockPos,
    ) -> bool {
        while chunk.is_air(&origin.0) && origin.0.y > i32::from(chunk.bottom_y()) + 2 {
            origin = origin.down();
        }
        if !self.can_place_on.test(block_registry, chunk, &origin) {
            return false;
        }

        origin = origin.up_height(random.next_bounded_i32(4));
        let height = random.next_bounded_i32(4) + 7;
        let width = height / 4 + random.next_bounded_i32(2);
        if width > 1 && random.next_bounded_i32(60) == 0 {
            origin = origin.up_height(10 + random.next_bounded_i32(30));
        }

        for y_off in 0..height {
            let scale = (1.0f32 - y_off as f32 / height as f32) * width as f32;
            let new_width = scale.ceil() as i32;

            for xo in -new_width..=new_width {
                let dx = xo.abs() as f32 - 0.25f32;
                for zo in -new_width..=new_width {
                    let dz = zo.abs() as f32 - 0.25f32;
                    let inside = (xo == 0 && zo == 0) || dx * dx + dz * dz <= scale * scale;
                    let on_edge = xo.abs() == new_width || zo.abs() == new_width;
                    if !inside || (on_edge && random.next_f32() > 0.75f32) {
                        continue;
                    }

                    let above = origin.add(xo, y_off, zo);
                    if self.replaces(chunk, block_registry, above) {
                        chunk.set_block_state(&above.0, self.state);
                    }
                    if y_off != 0 && new_width > 1 {
                        let below = origin.add(xo, -y_off, zo);
                        if self.replaces(chunk, block_registry, below) {
                            chunk.set_block_state(&below.0, self.state);
                        }
                    }
                }
            }
        }

        let pillar_width = (width - 1).clamp(0, 1);
        for xo in -pillar_width..=pillar_width {
            for zo in -pillar_width..=pillar_width {
                let mut cursor = origin.add(xo, -1, zo);
                let mut run_length = if xo.abs() == 1 && zo.abs() == 1 {
                    random.next_bounded_i32(5)
                } else {
                    50
                };

                while cursor.0.y > 50 {
                    if !self.replaces(chunk, block_registry, cursor)
                        && GenerationCache::get_block_state(chunk, &cursor.0) != self.state.id
                    {
                        break;
                    }

                    chunk.set_block_state(&cursor.0, self.state);
                    cursor = cursor.down();
                    run_length -= 1;
                    if run_length <= 0 {
                        cursor = cursor.down_height(random.next_bounded_i32(5) + 1);
                        run_length = random.next_bounded_i32(5);
                    }
                }
            }
        }

        true
    }

    fn replaces<T: GenerationCache>(
        &self,
        chunk: &T,
        block_registry: &dyn WorldPortalExt,
        pos: BlockPos,
    ) -> bool {
        chunk.is_air(&pos.0) || self.can_replace.test(block_registry, chunk, &pos)
    }
}
