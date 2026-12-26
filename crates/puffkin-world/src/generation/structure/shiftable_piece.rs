use puffkin_util::{
    HeightMap,
    math::{block_box::BlockBox, vector3::Axis},
};

use crate::generation::structure::{
    piece::StructurePieceType, structures::StructurePiece, template::BlockPlacer,
};

pub const DEFAULT_H_POS: i32 = -1;

pub struct ShiftableStructurePiece {
    pub piece: StructurePiece,
    h_pos: i32,
    width: i32,
    height: i32,
}

impl ShiftableStructurePiece {
    #[expect(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        r#type: StructurePieceType,
        x: i32,
        y: i32,
        z: i32,
        width: i32,
        height: i32,
        depth: i32,
        axis: Axis,
    ) -> Self {
        Self {
            piece: StructurePiece::new(
                r#type,
                BlockBox::create_box(x, y, z, axis, width, height, depth),
                0,
            ),
            h_pos: DEFAULT_H_POS,
            width,
            height,
        }
    }

    /// Vanilla `updateAverageGroundHeight`.
    pub fn adjust_to_average_height(
        &mut self,
        level: &dyn BlockPlacer,
        chunk_box: &BlockBox,
    ) -> bool {
        if self.h_pos >= 0 {
            return true;
        }

        let bounds = self.piece.bounding_box;
        let mut total = 0;
        let mut count = 0;
        for z in bounds.min.z.max(chunk_box.min.z)..=bounds.max.z.min(chunk_box.max.z) {
            for x in bounds.min.x.max(chunk_box.min.x)..=bounds.max.x.min(chunk_box.max.x) {
                total += level.get_height(HeightMap::MotionBlockingNoLeaves, x, z);
                count += 1;
            }
        }
        if count == 0 {
            return false;
        }

        self.move_to_height(total / count, 0);
        true
    }

    /// Vanilla `updateHeightPositionToLowestGroundHeight`.
    pub fn adjust_to_min_height(&mut self, level: &dyn BlockPlacer, offset: i32) {
        if self.h_pos >= 0 {
            return;
        }

        let bounds = self.piece.bounding_box;
        let mut lowest = level.max_y() + 1;
        for z in bounds.min.z..=bounds.max.z {
            for x in bounds.min.x..=bounds.max.x {
                lowest = lowest.min(level.get_height(HeightMap::MotionBlockingNoLeaves, x, z));
            }
        }
        self.move_to_height(lowest, offset);
    }

    const fn move_to_height(&mut self, height: i32, offset: i32) {
        self.h_pos = height;
        let dy = height - self.piece.bounding_box.min.y + offset;
        self.piece.bounding_box.move_pos(0, dy, 0);
    }
}
