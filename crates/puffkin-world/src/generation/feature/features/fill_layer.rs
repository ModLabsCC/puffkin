use puffkin_data::BlockState;
use puffkin_util::math::position::BlockPos;

use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct FillLayerFeature {
    pub height: i32,
    pub state: &'static BlockState,
}

impl FillLayerFeature {
    pub fn generate<T: GenerationCache>(&self, chunk: &mut T, pos: BlockPos) -> bool {
        let y = i32::from(chunk.bottom_y()) + self.height;
        for dx in 0..16 {
            for dz in 0..16 {
                let target = BlockPos::new(pos.0.x + dx, y, pos.0.z + dz);
                if chunk.is_air(&target.0) {
                    chunk.set_block_state(&target.0, self.state);
                }
            }
        }
        true
    }
}
