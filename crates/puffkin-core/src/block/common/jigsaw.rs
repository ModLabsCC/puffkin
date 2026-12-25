//! Jigsaw rules that the block entity shares with the block.

use puffkin_data::BlockDirection;
use puffkin_data::block_properties::Orientation;

#[must_use]
pub const fn to_front_top(orientation: Orientation) -> (BlockDirection, BlockDirection) {
    match orientation {
        Orientation::DownEast => (BlockDirection::Down, BlockDirection::East),
        Orientation::DownNorth => (BlockDirection::Down, BlockDirection::North),
        Orientation::DownSouth => (BlockDirection::Down, BlockDirection::South),
        Orientation::DownWest => (BlockDirection::Down, BlockDirection::West),
        Orientation::UpEast => (BlockDirection::Up, BlockDirection::East),
        Orientation::UpNorth => (BlockDirection::Up, BlockDirection::North),
        Orientation::UpSouth => (BlockDirection::Up, BlockDirection::South),
        Orientation::UpWest => (BlockDirection::Up, BlockDirection::West),
        Orientation::WestUp => (BlockDirection::West, BlockDirection::Up),
        Orientation::EastUp => (BlockDirection::East, BlockDirection::Up),
        Orientation::NorthUp => (BlockDirection::North, BlockDirection::Up),
        Orientation::SouthUp => (BlockDirection::South, BlockDirection::Up),
    }
}

#[must_use]
pub const fn get_front_facing(orientation: Orientation) -> BlockDirection {
    to_front_top(orientation).0
}
