//! Dust in optimized mode: finds the new power of a whole network first, then changes it at once.
//!
//! How a network is searched and the order of the updates follow
//! [Alternate Current](https://github.com/SpaceWalkerRS/alternate-current) by Space Walker
//! (MIT, see `LICENSE-ALTERNATE-CURRENT`). Unlike there, every wire has its final power before the first block is updated, so
//! each block needs only one update.

use std::sync::Arc;

use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use puffkin_core::block::common::redstone::SIGNAL_MAX;
use puffkin_core::world::World;
use puffkin_core::world::surroundings::Surroundings;
use puffkin_data::block_properties::RedstoneWireLikeProperties;
use puffkin_data::{Block, BlockDirection, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

use super::redstone_wire::get_block_signal;

/// The horizontal directions clockwise, so that adding to an index turns right.
const CLOCKWISE: [BlockDirection; 4] = [
    BlockDirection::West,
    BlockDirection::North,
    BlockDirection::East,
    BlockDirection::South,
];

/// An index into [`CLOCKWISE`].
type Flow = usize;

const fn opposite(flow: Flow) -> Flow {
    (flow + 2) % 4
}

/// Ahead, behind, right and left of a flow.
const fn sides(flow: Flow) -> [Flow; 4] {
    [flow, opposite(flow), (flow + 1) % 4, (flow + 3) % 4]
}

/// Where power goes that comes in with the flows in `flows`, a set of bits. `None` if they
/// cancel each other out.
const fn flow_out(flows: u8) -> Option<Flow> {
    match flows {
        0b0001 | 0b1001 | 0b1011 => Some(0),
        0b0010 | 0b0011 | 0b0111 => Some(1),
        0b0100 | 0b0110 | 0b1110 => Some(2),
        0b1000 | 0b1100 | 0b1101 => Some(3),
        _ => None,
    }
}

/// A connection to another wire.
#[derive(Clone, Copy, Default)]
struct Link {
    wire: u32,
    /// The way to the other wire.
    flow: u8,
    gives_power: bool,
    takes_power: bool,
}

/// The connections of a wire: one to the side, one down and one up in every direction.
#[derive(Default)]
struct Links {
    list: [Link; 3 * CLOCKWISE.len()],
    count: usize,
}

impl Links {
    const fn push(&mut self, link: Link) {
        self.list[self.count] = link;
        self.count += 1;
    }

    fn as_slice(&self) -> &[Link] {
        &self.list[..self.count]
    }
}

/// What a wire knows about its surroundings once the search has reached it.
struct Reached {
    blocks: Surroundings,
    links: Links,
    /// The power from everything but wires.
    external: i8,
}

struct Wire {
    pos: BlockPos,
    state: BlockStateId,
    /// The power it has in the world.
    current: i8,
    /// The power it gets, as far as it is known. -1 if there is none, so that it takes a 0.
    power: i8,
    /// The flows that bring this power, as bits.
    flows_in: u8,
    flow: Flow,
    reached: Option<Reached>,
    /// Whether its power depends on a wire that changes.
    affected: bool,
    root: bool,
}

/// How many wires a network has room for from the start. Most are no larger.
const USUAL_WIRES: usize = 16;

struct Network<'a> {
    world: &'a Arc<World>,
    wires: Vec<Wire>,
    index: FxHashMap<BlockPos, usize>,
    /// The wires that are affected, in the order in which they were found.
    affected: Vec<usize>,
    /// The wires with a new power by that power.
    queues: [Vec<usize>; SIGNAL_MAX as usize + 1],
}

/// Gives the network around the wire at `pos` its new power and updates the blocks around it.
/// `placed` says that the wire is new, so that the wires around it have to connect to it.
pub(super) fn update(
    world: &Arc<World>,
    pos: &BlockPos,
    state: BlockStateId,
    blocks: &Surroundings,
    placed: bool,
) {
    let mut network = Network {
        world,
        wires: Vec::with_capacity(USUAL_WIRES),
        index: FxHashMap::with_capacity_and_hasher(USUAL_WIRES, FxBuildHasher),
        affected: Vec::with_capacity(USUAL_WIRES),
        queues: Default::default(),
    };
    network.find_roots(*pos, state, blocks);
    network.search();
    network.remove_power();
    let changed = network.spread_power();
    let placed = placed.then(|| network.index[pos]);
    network.apply(&changed, placed);
}

impl Network<'_> {
    fn wire_at(&mut self, pos: BlockPos, state: BlockStateId) -> usize {
        *self.index.entry(pos).or_insert_with(|| {
            let power = RedstoneWireLikeProperties::from_state_id(state).power as i8;
            self.wires.push(Wire {
                pos,
                state,
                current: power,
                power,
                flows_in: 0,
                flow: 0,
                reached: None,
                affected: false,
                root: false,
            });
            self.wires.len() - 1
        })
    }

    /// The wire at `pos`, and others around the blocks next to it, because a source often powers
    /// more than one wire of a network.
    fn find_roots(&mut self, pos: BlockPos, state: BlockStateId, blocks: &Surroundings) {
        let start = self.wire_at(pos, state);
        self.reach(start, blocks.clone());
        self.check_root(start, None);
        if !self.wires[start].affected {
            return;
        }
        let flow = self.wires[start].flow;
        let around = sides(flow)
            .map(|side| CLOCKWISE[side])
            .into_iter()
            .chain([BlockDirection::Down, BlockDirection::Up]);
        for direction in around {
            let block = direction.to_offset();
            for side in sides(flow) {
                let offset = block.add(&CLOCKWISE[side].to_offset());
                let Some(reached) = &self.wires[start].reached else {
                    return;
                };
                let state = reached.blocks.get(block);
                if state.is_air() || is_wire(state.id) {
                    break;
                }
                let state = reached.blocks.get(offset).id;
                if offset != Vector3::default() && is_wire(state) {
                    let wire = self.wire_at(pos.offset(offset), state);
                    if self.wires[wire].reached.is_none() {
                        self.reach(wire, self.read(wire));
                        self.check_root(wire, Some(side));
                    }
                }
            }
        }
    }

    fn check_root(&mut self, wire: usize, found_by: Option<Flow>) {
        self.find_power(wire, false);
        if self.wires[wire].power != self.wires[wire].current {
            let links = self
                .links(wire)
                .iter()
                .fold(0, |bits, link| bits | 1 << link.flow);
            let flow = flow_out(links).or(found_by).unwrap_or(0);
            self.wires[wire].root = true;
            self.add_affected(wire, flow);
        }
    }

    fn add_affected(&mut self, wire: usize, flow: Flow) {
        self.wires[wire].affected = true;
        // Counts if the power has no clear direction.
        self.wires[wire].flow = flow;
        self.affected.push(wire);
    }

    fn read(&self, wire: usize) -> Surroundings {
        self.world.read_surroundings(&self.wires[wire].pos)
    }

    /// Finds the connections of a wire and what powers it from outside, by the blocks around it.
    fn reach(&mut self, wire: usize, blocks: Surroundings) {
        let pos = self.wires[wire].pos;
        let (up, down) = (
            BlockDirection::Up.to_offset(),
            BlockDirection::Down.to_offset(),
        );
        let conducts = |offset| blocks.get(offset).is_solid_block();
        let mut links = Links::default();
        for (flow, direction) in CLOCKWISE.into_iter().enumerate() {
            let side = direction.to_offset();
            let mut link = |offset: Vector3<i32>, gives_power, takes_power| {
                let state = blocks.get(offset).id;
                if is_wire(state) {
                    links.push(Link {
                        wire: self.wire_at(pos.offset(offset), state) as u32,
                        flow: flow as u8,
                        gives_power,
                        takes_power,
                    });
                }
            };
            link(side, true, true);
            if !conducts(side) {
                link(side.add(&down), conducts(down), true);
            }
            if !conducts(up) {
                link(side.add(&up), true, conducts(side));
            }
        }
        let external = get_block_signal(self.world, &pos, &blocks) as i8;
        self.wires[wire].reached = Some(Reached {
            blocks,
            links,
            external,
        });
    }

    fn links(&self, wire: usize) -> &[Link] {
        self.wires[wire]
            .reached
            .as_ref()
            .map_or(&[], |reached| reached.links.as_slice())
    }

    /// Returns whether the power is more than the wire has so far.
    fn offer_power(&mut self, wire: usize, power: i8, flow: Flow) -> bool {
        let wire = &mut self.wires[wire];
        if power == wire.power {
            wire.flows_in |= 1 << flow;
        } else if power > wire.power {
            wire.power = power;
            wire.flows_in = 1 << flow;
            return true;
        }
        false
    }

    /// Works out the power of a wire from what is around it now.
    fn find_power(&mut self, wire: usize, only_unaffected: bool) {
        let external = self.wires[wire]
            .reached
            .as_ref()
            .map_or(-1, |reached| reached.external);
        self.wires[wire].power = external;
        self.wires[wire].flows_in = 0;
        for at in 0..self.links(wire).len() {
            let link = self.links(wire)[at];
            let other = &self.wires[link.wire as usize];
            if link.takes_power && !(only_unaffected && other.affected) {
                let power = (other.power - 1).max(0);
                self.offer_power(wire, power, opposite(usize::from(link.flow)));
            }
        }
    }

    /// Finds all wires whose power depends on the roots.
    fn search(&mut self) {
        let mut next = 0;
        while let Some(&wire) = self.affected.get(next) {
            next += 1;
            self.for_each_powered(wire, |network, other, flow| {
                if network.wires[other].affected {
                    return;
                }
                if network.wires[other].reached.is_none() {
                    network.reach(other, network.read(other));
                }
                network.find_power(other, false);
                if network.wires[other].power != network.wires[other].current {
                    network.add_affected(other, flow);
                }
            });
        }
    }

    /// Runs `action` for the wires that get power from `wire`, first those ahead of it.
    fn for_each_powered(&mut self, wire: usize, mut action: impl FnMut(&mut Self, usize, Flow)) {
        for side in sides(self.wires[wire].flow) {
            for at in 0..self.links(wire).len() {
                let link = self.links(wire)[at];
                if usize::from(link.flow) == side && link.gives_power {
                    action(self, link.wire as usize, side);
                }
            }
        }
    }

    /// Leaves the affected wires only the power that they get from outside.
    fn remove_power(&mut self) {
        for at in 0..self.affected.len() {
            let wire = self.affected[at];
            self.find_power(wire, true);
        }
        for at in 0..self.affected.len() {
            let wire = self.affected[at];
            if self.wires[wire].root || self.wires[wire].power > 0 {
                self.queue(wire);
            } else {
                self.wires[wire].power = -1;
            }
        }
    }

    fn queue(&mut self, wire: usize) {
        let power = self.wires[wire].power.max(0) as usize;
        self.queues[power].push(wire);
    }

    /// Spreads the power from the strongest to the weakest wire, so that each gets its final one
    /// the first time. Returns the wires whose power changes, in this order.
    fn spread_power(&mut self) -> Vec<usize> {
        let mut changed = Vec::with_capacity(self.affected.len());
        for power in (0..self.queues.len()).rev() {
            let mut next = 0;
            while let Some(&wire) = self.queues[power].get(next) {
                next += 1;
                // It got more power since then.
                if self.wires[wire].power as usize != power {
                    continue;
                }
                if let Some(flow) = flow_out(self.wires[wire].flows_in) {
                    self.wires[wire].flow = flow;
                }
                if self.wires[wire].power != self.wires[wire].current {
                    changed.push(wire);
                }
                let given = (power as i8 - 1).max(0);
                self.for_each_powered(wire, |network, other, flow| {
                    if network.offer_power(other, given, flow) {
                        if network.wires[other].reached.is_none() {
                            network.reach(other, network.read(other));
                        }
                        network.queue(other);
                    }
                });
            }
        }
        changed
    }

    fn write(&self, wire: usize, flags: BlockFlags) {
        let wire = &self.wires[wire];
        let mut properties = RedstoneWireLikeProperties::from_state_id(wire.state);
        properties.power = wire.power as u8;
        self.world.set_block_state_if(
            &wire.pos,
            properties.to_state_id(&Block::REDSTONE_WIRE),
            BlockFlags::NOTIFY_LISTENERS | flags,
            |state| state == wire.state,
        );
    }

    fn apply(&self, changed: &[usize], placed: Option<usize>) {
        let placed = placed.filter(|wire| changed.contains(wire));
        for &wire in changed {
            if Some(wire) != placed {
                self.write(wire, BlockFlags::UPDATE_KNOWN_SHAPE);
            }
        }
        // Last, because this changes the states of the wires that connect to it.
        if let Some(wire) = placed {
            self.write(wire, BlockFlags::empty());
        }

        // On flat ground each wire updates four more blocks than the one before it.
        let count = 4 * (changed.len() + 1);
        let mut updated = FxHashSet::with_capacity_and_hasher(count, FxBuildHasher);
        for &wire in changed {
            let is_placed = Some(wire) == placed;
            let wire = &self.wires[wire];
            let Some(Reached { blocks, .. }) = &wire.reached else {
                continue;
            };
            // Updates do nothing to air, and the wires already have their power.
            let is_affected = |offset| {
                let state = blocks.get(offset);
                !state.is_air() && !is_wire(state.id)
            };
            for direction in BlockDirection::abstract_block_update_order() {
                if !is_placed && is_affected(direction.to_offset()) {
                    self.world.replace_with_state_for_neighbor_update(
                        &wire.pos.offset(direction.to_offset()),
                        direction.opposite(),
                        BlockFlags::NOTIFY_LISTENERS,
                    );
                }
            }
            for offset in update_order(wire.flow) {
                if is_affected(offset) && updated.insert(wire.pos.offset(offset)) {
                    self.world
                        .update_neighbor(&wire.pos.offset(offset), &Block::REDSTONE_WIRE);
                }
            }
        }
    }
}

fn is_wire(state: BlockStateId) -> bool {
    Block::from_state_id(state).works_like(&Block::REDSTONE_WIRE)
}

/// The blocks that a wire updates: those next to it, then the diagonal ones, then those two
/// steps away. The order turns with the flow, so a circuit works the same way in every direction
/// and at every position.
fn update_order(flow: Flow) -> [Vector3<i32>; 24] {
    let [front, back, right, left] = sides(flow).map(|side| CLOCKWISE[side].to_offset());
    let down = BlockDirection::Down.to_offset();
    let up = BlockDirection::Up.to_offset();
    let [a, b, c, d, e, f] = [front, back, right, left, down, up];
    [
        a,
        b,
        c,
        d,
        e,
        f,
        front.add(&right),
        back.add(&left),
        front.add(&left),
        back.add(&right),
        front.add(&down),
        back.add(&up),
        front.add(&up),
        back.add(&down),
        right.add(&down),
        left.add(&up),
        right.add(&up),
        left.add(&down),
        a.add(&a),
        b.add(&b),
        c.add(&c),
        d.add(&d),
        e.add(&e),
        f.add(&f),
    ]
}
