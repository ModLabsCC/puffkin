use std::sync::Arc;

use puffkin_config::redstone::RedstoneMode;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::{
    EastRedstone, HorizontalFacing, NorthRedstone, ObserverLikeProperties,
    RedstoneWireLikeProperties, RepeaterLikeProperties, SouthRedstone, WestRedstone,
};
use puffkin_data::block_rotation::{Mirror, Rotation};
use puffkin_data::tag::Taggable;
use puffkin_data::{Block, BlockDirection, BlockState, HorizontalFacingExt};
use puffkin_macros::puffkin_block;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::{BlockAccessor, BlockFlags};

use puffkin_core::block::common::redstone::{SIGNAL_MAX, get_strong_power, get_weak_power};
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{
    BlockBehaviour, CanPlaceAtArgs, EmitsRedstonePowerArgs, GetRedstonePowerArgs,
    GetStateForNeighborUpdateArgs, NormalUseArgs, OnNeighborUpdateArgs, OnPlaceArgs,
    OnStateReplacedArgs, PlacedArgs, PrepareArgs, is_face_sturdy,
};
use puffkin_core::world::World;
use puffkin_core::world::surroundings::Surroundings;

use super::wire_network;

type RedstoneWireProperties = RedstoneWireLikeProperties;

#[puffkin_block("minecraft:redstone_wire")]
pub struct RedstoneWireBlock;

impl BlockBehaviour for RedstoneWireBlock {
    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        can_survive(args.block_accessor, args.position)
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let initial_state = make_cross(0);
        let wire = get_connection_state(args.world, initial_state, args.position);
        wire.to_state_id(args.block)
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        let blocks = args.world.read_surroundings(args.position);
        update_power_strength(args.world, args.position, args.state_id, &blocks, true);

        for direction in [BlockDirection::Up, BlockDirection::Down] {
            let neighbor_pos = args.position.offset(direction.to_offset());
            update_neighbors_at(args.world, &neighbor_pos, &Block::REDSTONE_WIRE);
        }

        update_neighbors_of_neighboring_wires(args.world, args.position);
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        if !args.moved {
            for direction in BlockDirection::all() {
                let neighbor_pos = args.position.offset(direction.to_offset());
                update_neighbors_at(args.world, &neighbor_pos, &Block::REDSTONE_WIRE);
            }

            let blocks = args.world.read_surroundings(args.position);
            update_power_strength(args.world, args.position, args.old_state_id, &blocks, false);
            update_neighbors_of_neighboring_wires(args.world, args.position);
        }
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        if args.direction == BlockDirection::Down {
            let (below_block, below_state) = args.level.get_block_and_state(args.neighbor_position);
            if !can_survive_on(args.level, args.neighbor_position, below_block, below_state) {
                return Block::AIR.default_state.id;
            }
            return args.state_id;
        }
        // Generated wires already have their connections.
        let Some(world) = args.world else {
            return args.state_id;
        };

        let wire = RedstoneWireProperties::from_state_id(args.state_id);

        if args.direction == BlockDirection::Up {
            let new_wire = get_connection_state(world, wire, args.position);
            return new_wire.to_state_id(args.block);
        }

        let can_connect_up = !world.get_block_state(&args.position.up()).is_solid_block();
        let side_connection =
            get_connecting_side(world, args.position, args.direction, can_connect_up);

        let Some(horizontal) = args.direction.to_horizontal_facing() else {
            return args.state_id;
        };

        let current_side = get_side_connection(wire, horizontal);
        let is_connected_same = side_connection.is_connected() == current_side.is_connected();

        if is_connected_same && !is_cross(wire) {
            let mut new_wire = wire;
            set_side_connection(&mut new_wire, horizontal, side_connection);
            new_wire.to_state_id(args.block)
        } else {
            let mut cross = make_cross(wire.power);
            set_side_connection(&mut cross, horizontal, side_connection);
            let new_wire = get_connection_state(world, cross, args.position);
            new_wire.to_state_id(args.block)
        }
    }

    fn prepare(&self, args: PrepareArgs<'_>) {
        let wire = RedstoneWireProperties::from_state_id(args.state_id);

        for direction in BlockDirection::horizontal() {
            if is_side_connected_prop(wire, direction) {
                let dir_block_pos = args.position.offset(direction.to_offset());
                if !args
                    .world
                    .get_block(&dir_block_pos)
                    .works_like(&Block::REDSTONE_WIRE)
                {
                    let down_pos = dir_block_pos.down();
                    if args
                        .world
                        .get_block(&down_pos)
                        .works_like(&Block::REDSTONE_WIRE)
                    {
                        args.world.replace_with_state_for_neighbor_update(
                            &down_pos,
                            direction.opposite().to_block_direction(),
                            args.flags,
                        );
                    }

                    let up_pos = dir_block_pos.up();
                    if args
                        .world
                        .get_block(&up_pos)
                        .works_like(&Block::REDSTONE_WIRE)
                    {
                        args.world.replace_with_state_for_neighbor_update(
                            &up_pos,
                            direction.opposite().to_block_direction(),
                            args.flags,
                        );
                    }
                }
            }
        }
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if !args.player.may_build() {
            return BlockActionResult::Pass;
        }
        let state = args.world.get_block_state(args.position);
        let wire = RedstoneWireProperties::from_state_id(state.id);

        if is_cross(wire) || is_dot(wire) {
            let mut new_wire = if is_cross(wire) {
                RedstoneWireProperties::default(&Block::REDSTONE_WIRE)
            } else {
                make_cross(wire.power)
            };
            new_wire.power = wire.power;
            new_wire = get_connection_state(args.world, new_wire, args.position);

            if wire != new_wire {
                args.world.set_block_state(
                    args.position,
                    new_wire.to_state_id(&Block::REDSTONE_WIRE),
                    BlockFlags::NOTIFY_ALL,
                );

                for direction in BlockDirection::horizontal() {
                    let relative_pos = args.position.offset(direction.to_offset());
                    let old_connected = is_side_connected_prop(wire, direction);
                    let new_connected = is_side_connected_prop(new_wire, direction);

                    if old_connected != new_connected
                        && args.world.get_block_state(&relative_pos).is_solid_block()
                    {
                        args.world.update_neighbors(
                            &relative_pos,
                            Some(direction.opposite().to_block_direction()),
                        );
                    }
                }

                return BlockActionResult::Success;
            }
        }

        BlockActionResult::Pass
    }

    fn on_neighbor_update(&self, args: OnNeighborUpdateArgs<'_>) {
        let blocks = args.world.read_surroundings(args.position);
        let below = blocks.get(BlockDirection::Down.to_offset());
        if can_survive_on(
            args.world.as_ref(),
            &args.position.down(),
            Block::from_state_id(below.id),
            below,
        ) {
            let state_id = blocks.get(Vector3::default()).id;
            if !update_power_strength(args.world, args.position, state_id, &blocks, false) {
                args.world.skip_neighbor_updates(args.position, &blocks);
            }
        } else {
            args.world
                .break_block(args.position, None, BlockFlags::NOTIFY_ALL);
        }
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let wire = RedstoneWireProperties::from_state_id(args.state.id);
        if wire.power == 0 || args.direction == BlockDirection::Down {
            return 0;
        }
        if args.direction == BlockDirection::Up {
            return wire.power;
        }
        let wire = get_connection_state(args.world, wire, args.position);
        if let Some(horizontal) = args.direction.opposite().to_horizontal_facing()
            && is_side_connected_prop(wire, horizontal)
        {
            return wire.power;
        }
        0
    }

    fn get_strong_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        self.get_weak_redstone_power(args)
    }

    fn rotate(
        &self,
        block: &Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static BlockState {
        let wire = RedstoneWireProperties::from_state_id(state_id);
        let new_wire = match rotation {
            Rotation::Rotate180 => RedstoneWireProperties {
                north: wire.south.to_wire_connection().to_north(),
                east: wire.west.to_wire_connection().to_east(),
                south: wire.north.to_wire_connection().to_south(),
                west: wire.east.to_wire_connection().to_west(),
                power: wire.power,
            },
            Rotation::CounterClockwise90 => RedstoneWireProperties {
                north: wire.east.to_wire_connection().to_north(),
                east: wire.south.to_wire_connection().to_east(),
                south: wire.west.to_wire_connection().to_south(),
                west: wire.north.to_wire_connection().to_west(),
                power: wire.power,
            },
            Rotation::Clockwise90 => RedstoneWireProperties {
                north: wire.west.to_wire_connection().to_north(),
                east: wire.north.to_wire_connection().to_east(),
                south: wire.east.to_wire_connection().to_south(),
                west: wire.south.to_wire_connection().to_west(),
                power: wire.power,
            },
            Rotation::None => wire,
        };
        BlockState::from_id(new_wire.to_state_id(block))
    }

    fn mirror(&self, block: &Block, state_id: BlockStateId, mirror: Mirror) -> &'static BlockState {
        let wire = RedstoneWireProperties::from_state_id(state_id);
        let new_wire = match mirror {
            Mirror::LeftRight => RedstoneWireProperties {
                north: wire.south.to_wire_connection().to_north(),
                south: wire.north.to_wire_connection().to_south(),
                east: wire.east,
                west: wire.west,
                power: wire.power,
            },
            Mirror::FrontBack => RedstoneWireProperties {
                north: wire.north,
                south: wire.south,
                east: wire.west.to_wire_connection().to_east(),
                west: wire.east.to_wire_connection().to_west(),
                power: wire.power,
            },
            Mirror::None => wire,
        };
        BlockState::from_id(new_wire.to_state_id(block))
    }
}

/// Recalculates the power of the wire that has or, when it was just removed, had `state_id`.
/// Returns whether it was wrong.
fn update_power_strength(
    world: &Arc<World>,
    pos: &BlockPos,
    state_id: BlockStateId,
    blocks: &Surroundings,
    placed: bool,
) -> bool {
    let mut wire = RedstoneWireProperties::from_state_id(state_id);
    let target_strength = calculate_target_strength(world, pos, blocks);

    let is_wrong = wire.power != target_strength;
    if is_wrong {
        if world.get_block_state_id(pos) == state_id {
            if world.level.redstone_config.mode == RedstoneMode::Optimized {
                wire_network::update(world, pos, state_id, blocks, placed);
                return true;
            }
            wire.power = target_strength;
            let new_state_id = wire.to_state_id(&Block::REDSTONE_WIRE);
            world.set_block_state(pos, new_state_id, BlockFlags::NOTIFY_LISTENERS);
        }

        let mut to_update = vec![*pos];
        to_update.extend(BlockDirection::all().map(|direction| pos.offset(direction.to_offset())));
        BlockPos::sort_like_java_hash_set(&mut to_update);

        for block_pos in to_update {
            update_neighbors_at(world, &block_pos, &Block::REDSTONE_WIRE);
        }
    }
    is_wrong
}

fn calculate_target_strength(world: &World, pos: &BlockPos, blocks: &Surroundings) -> u8 {
    let block_signal = get_block_signal(world, pos, blocks);
    if block_signal == SIGNAL_MAX {
        return SIGNAL_MAX;
    }
    block_signal.max(get_incoming_wire_signal(blocks))
}

/// The strongest signal around the wire, without what other wires give.
pub(super) fn get_block_signal(world: &World, pos: &BlockPos, blocks: &Surroundings) -> u8 {
    let mut max_signal = 0;
    for side in BlockDirection::all() {
        let neighbor = side.to_offset();
        let state = blocks.get(neighbor);
        let block = Block::from_state_id(state.id);
        let neighbor_pos = pos.offset(neighbor);
        let mut signal = get_weak_power(block, state, world, &neighbor_pos, side, false);
        if state.is_solid_block() {
            // A conductor passes on the strong power it gets from any side.
            for source_side in BlockDirection::all() {
                let source = neighbor.add(&source_side.to_offset());
                let state = blocks.get(source);
                let block = Block::from_state_id(state.id);
                let source_pos = pos.offset(source);
                signal = signal.max(get_strong_power(
                    block,
                    state,
                    world,
                    &source_pos,
                    source_side,
                    false,
                ));
            }
        }
        if signal == SIGNAL_MAX {
            return SIGNAL_MAX;
        }
        max_signal = max_signal.max(signal);
    }
    max_signal
}

fn get_incoming_wire_signal(blocks: &Surroundings) -> u8 {
    let up = BlockDirection::Up.to_offset();
    let down = BlockDirection::Down.to_offset();
    let wire_power = |offset| {
        let state = blocks.get(offset);
        if Block::from_state_id(state.id).works_like(&Block::REDSTONE_WIRE) {
            RedstoneWireProperties::from_state_id(state.id).power
        } else {
            0
        }
    };
    let is_up_conductor = blocks.get(up).is_solid_block();

    let mut max_wire_signal = 0;
    for direction in BlockDirection::horizontal() {
        let neighbor = direction.to_offset();
        max_wire_signal = max_wire_signal.max(wire_power(neighbor));

        // A wire on top of a conductor reaches down when nothing solid is above this one, and a
        // wire one step down reaches up past a block that is no conductor.
        if !blocks.get(neighbor).is_solid_block() {
            max_wire_signal = max_wire_signal.max(wire_power(neighbor.add(&down)));
        } else if !is_up_conductor {
            max_wire_signal = max_wire_signal.max(wire_power(neighbor.add(&up)));
        }
    }

    max_wire_signal.saturating_sub(1)
}

pub fn update_neighbors_at(world: &Arc<World>, pos: &BlockPos, source_block: &Block) {
    for direction in BlockDirection::update_order() {
        let neighbor_pos = pos.offset(direction.to_offset());
        world.update_neighbor(&neighbor_pos, source_block);
    }
}

fn check_corner_change_at(world: &Arc<World>, pos: &BlockPos) {
    if world.get_block(pos).works_like(&Block::REDSTONE_WIRE) {
        update_neighbors_at(world, pos, &Block::REDSTONE_WIRE);
        for direction in BlockDirection::all() {
            let neighbor_pos = pos.offset(direction.to_offset());
            update_neighbors_at(world, &neighbor_pos, &Block::REDSTONE_WIRE);
        }
    }
}

fn update_neighbors_of_neighboring_wires(world: &Arc<World>, pos: &BlockPos) {
    for direction in BlockDirection::horizontal() {
        let neighbor_pos = pos.offset(direction.to_offset());
        check_corner_change_at(world, &neighbor_pos);
    }

    for direction in BlockDirection::horizontal() {
        let target = pos.offset(direction.to_offset());
        if world.get_block_state(&target).is_solid_block() {
            check_corner_change_at(world, &target.up());
        } else {
            check_corner_change_at(world, &target.down());
        }
    }
}

pub fn get_connection_state(
    world: &World,
    state: RedstoneWireProperties,
    pos: &BlockPos,
) -> RedstoneWireProperties {
    let was_dot = is_dot(state);
    let mut default_state = RedstoneWireProperties::default(&Block::REDSTONE_WIRE);
    default_state.power = state.power;

    let mut new_state = get_missing_connections(world, default_state, pos);
    if was_dot && is_dot(new_state) {
        return new_state;
    }

    let north = new_state.north.to_wire_connection().is_connected();
    let south = new_state.south.to_wire_connection().is_connected();
    let east = new_state.east.to_wire_connection().is_connected();
    let west = new_state.west.to_wire_connection().is_connected();

    let north_south_empty = !north && !south;
    let east_west_empty = !east && !west;

    if !west && north_south_empty {
        new_state.west = WestRedstone::Side;
    }
    if !east && north_south_empty {
        new_state.east = EastRedstone::Side;
    }
    if !north && east_west_empty {
        new_state.north = NorthRedstone::Side;
    }
    if !south && east_west_empty {
        new_state.south = SouthRedstone::Side;
    }

    new_state
}

fn get_missing_connections(
    world: &World,
    mut state: RedstoneWireProperties,
    pos: &BlockPos,
) -> RedstoneWireProperties {
    let can_connect_up = !world.get_block_state(&pos.up()).is_solid_block();

    for direction in BlockDirection::horizontal() {
        if !is_side_connected_prop(state, direction) {
            let side_connection =
                get_connecting_side(world, pos, direction.to_block_direction(), can_connect_up);
            set_side_connection(&mut state, direction, side_connection);
        }
    }

    state
}

fn get_connecting_side(
    world: &World,
    pos: &BlockPos,
    direction: BlockDirection,
    can_connect_up: bool,
) -> WireConnection {
    let relative_pos = pos.offset(direction.to_offset());
    let (relative_block, relative_state) = world.get_block_and_state(&relative_pos);

    if can_connect_up {
        let is_placeable_above = is_trapdoor(relative_block)
            || can_survive_on(world, &relative_pos, relative_block, relative_state);
        let (above_block, above_state) = world.get_block_and_state(&relative_pos.up());
        if is_placeable_above && should_connect_to(world, above_block, above_state, None) {
            if is_face_sturdy(world, &relative_pos, relative_state, direction.opposite()) {
                return WireConnection::Up;
            }
            return WireConnection::Side;
        }
    }

    let connects_to_relative =
        should_connect_to(world, relative_block, relative_state, Some(direction));
    let (below_block, below_state) = world.get_block_and_state(&relative_pos.down());
    let connects_to_below = should_connect_to(world, below_block, below_state, None);

    if !connects_to_relative && (relative_state.is_solid_block() || !connects_to_below) {
        WireConnection::None
    } else {
        WireConnection::Side
    }
}

fn should_connect_to(
    world: &World,
    block: &Block,
    state: &BlockState,
    direction: Option<BlockDirection>,
) -> bool {
    if block.works_like(&Block::REDSTONE_WIRE) {
        return true;
    }
    if block.works_like(&Block::REPEATER) {
        let repeater_props = RepeaterLikeProperties::from_state_id(state.id);
        let repeater_facing = repeater_props.facing.to_block_direction();
        return direction
            .is_some_and(|dir| repeater_facing == dir || repeater_facing == dir.opposite());
    }
    if block.works_like(&Block::OBSERVER) {
        let observer_props = ObserverLikeProperties::from_state_id(state.id);
        let observer_facing = observer_props.facing;
        return direction.is_some_and(|dir| dir.to_facing() == observer_facing);
    }
    direction.is_some_and(|dir| world.block_registry.emits_redstone_power(block, state, dir))
}

fn is_trapdoor(block: &Block) -> bool {
    block.has_tag(&puffkin_data::tag::Block::MINECRAFT_TRAPDOORS)
}

fn can_survive(world: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    let below = pos.down();
    let (below_block, below_state) = world.get_block_and_state(&below);
    can_survive_on(world, &below, below_block, below_state)
}

fn can_survive_on(
    world: &dyn BlockAccessor,
    below: &BlockPos,
    block: &Block,
    state: &BlockState,
) -> bool {
    is_face_sturdy(world, below, state, BlockDirection::Up) || block.works_like(&Block::HOPPER)
}

#[must_use]
pub fn is_dot(wire: RedstoneWireProperties) -> bool {
    !wire.north.to_wire_connection().is_connected()
        && !wire.south.to_wire_connection().is_connected()
        && !wire.east.to_wire_connection().is_connected()
        && !wire.west.to_wire_connection().is_connected()
}

#[must_use]
pub fn is_cross(wire: RedstoneWireProperties) -> bool {
    wire.north.to_wire_connection().is_connected()
        && wire.south.to_wire_connection().is_connected()
        && wire.east.to_wire_connection().is_connected()
        && wire.west.to_wire_connection().is_connected()
}

#[must_use]
pub const fn make_cross(power: u8) -> RedstoneWireProperties {
    RedstoneWireProperties {
        north: NorthRedstone::Side,
        south: SouthRedstone::Side,
        east: EastRedstone::Side,
        west: WestRedstone::Side,
        power,
    }
}

fn get_side_connection(
    wire: RedstoneWireProperties,
    direction: HorizontalFacing,
) -> WireConnection {
    match direction {
        HorizontalFacing::North => wire.north.to_wire_connection(),
        HorizontalFacing::South => wire.south.to_wire_connection(),
        HorizontalFacing::East => wire.east.to_wire_connection(),
        HorizontalFacing::West => wire.west.to_wire_connection(),
    }
}

const fn set_side_connection(
    wire: &mut RedstoneWireProperties,
    direction: HorizontalFacing,
    connection: WireConnection,
) {
    match direction {
        HorizontalFacing::North => wire.north = connection.to_north(),
        HorizontalFacing::South => wire.south = connection.to_south(),
        HorizontalFacing::East => wire.east = connection.to_east(),
        HorizontalFacing::West => wire.west = connection.to_west(),
    }
}

fn is_side_connected_prop(wire: RedstoneWireProperties, direction: HorizontalFacing) -> bool {
    get_side_connection(wire, direction).is_connected()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireConnection {
    Up,
    Side,
    None,
}

impl WireConnection {
    #[must_use]
    pub const fn is_connected(self) -> bool {
        !matches!(self, Self::None)
    }

    #[must_use]
    pub const fn to_north(self) -> NorthRedstone {
        match self {
            Self::Up => NorthRedstone::Up,
            Self::Side => NorthRedstone::Side,
            Self::None => NorthRedstone::None,
        }
    }

    #[must_use]
    pub const fn to_south(self) -> SouthRedstone {
        match self {
            Self::Up => SouthRedstone::Up,
            Self::Side => SouthRedstone::Side,
            Self::None => SouthRedstone::None,
        }
    }

    #[must_use]
    pub const fn to_east(self) -> EastRedstone {
        match self {
            Self::Up => EastRedstone::Up,
            Self::Side => EastRedstone::Side,
            Self::None => EastRedstone::None,
        }
    }

    #[must_use]
    pub const fn to_west(self) -> WestRedstone {
        match self {
            Self::Up => WestRedstone::Up,
            Self::Side => WestRedstone::Side,
            Self::None => WestRedstone::None,
        }
    }
}

pub trait CardinalWireConnectionExt {
    fn to_wire_connection(&self) -> WireConnection;
}

impl CardinalWireConnectionExt for NorthRedstone {
    fn to_wire_connection(&self) -> WireConnection {
        match self {
            Self::Side => WireConnection::Side,
            Self::Up => WireConnection::Up,
            Self::None => WireConnection::None,
        }
    }
}

impl CardinalWireConnectionExt for SouthRedstone {
    fn to_wire_connection(&self) -> WireConnection {
        match self {
            Self::Side => WireConnection::Side,
            Self::Up => WireConnection::Up,
            Self::None => WireConnection::None,
        }
    }
}

impl CardinalWireConnectionExt for EastRedstone {
    fn to_wire_connection(&self) -> WireConnection {
        match self {
            Self::Side => WireConnection::Side,
            Self::Up => WireConnection::Up,
            Self::None => WireConnection::None,
        }
    }
}

impl CardinalWireConnectionExt for WestRedstone {
    fn to_wire_connection(&self) -> WireConnection {
        match self {
            Self::Side => WireConnection::Side,
            Self::Up => WireConnection::Up,
            Self::None => WireConnection::None,
        }
    }
}
