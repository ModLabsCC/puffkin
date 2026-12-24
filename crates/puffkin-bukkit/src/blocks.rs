//! Block states, block entities and what plugins do with them.

use puffkin_core::entity::EntityBase;
use puffkin_data::{Block, BlockState, BlockStateId, block_properties::blocks_movement};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::{boundingbox::BoundingBox, position::BlockPos, vector2::Vector2};
use puffkin_world::{
    chunk::{CHUNK_WIDTH, ChunkData, ChunkHeightmapType},
    world::BlockFlags,
};
use soulshale_abi::{
    Aabb, BlockBox, BlockPos as Pos, BlockState as StateId, DataValue, ItemStack as Handle, Key,
    Str, Uuid, WorldHandle, block_state,
    blocks::{BlockUpdate, Light, block_limits, destroy_flag, heightmap, set_mode},
    status,
};
use soulshale_plugin_host::api::{self, Caller, Error, Result};

use crate::{
    chunks::BIOMES,
    convert,
    data_values::{self, STACK_ROOT},
    registry,
    server::GameServer,
    world::WorldView,
};

const fn raw(id: BlockStateId) -> StateId {
    id.as_u16() as StateId
}

/// `minecraft:oak_log[axis=y]`.
pub fn state_text(state: &BlockState) -> String {
    let block = state.id.to_block();
    let values: Vec<_> = block
        .property_values(state.id)
        .map(|value| format!("{}={}", value.key().to_str(), value.value_str()))
        .collect();
    if values.is_empty() {
        format!("minecraft:{}", block.name)
    } else {
        format!("minecraft:{}[{}]", block.name, values.join(","))
    }
}

fn parse_state(text: &str) -> Result<BlockStateId> {
    let (name, values) = match text.split_once('[') {
        Some((name, rest)) => (
            name,
            rest.strip_suffix(']')
                .ok_or_else(|| Error::invalid("a block state without its closing bracket"))?,
        ),
        None => (text, ""),
    };
    let name = name.trim();
    let block = Block::from_name(name.strip_prefix("minecraft:").unwrap_or(name))
        .ok_or_else(|| Error::not_found("no such block"))?;
    let mut state = block.default_state.id;
    for value in values.split(',').filter(|value| !value.trim().is_empty()) {
        state = value
            .split_once('=')
            .and_then(|(key, value)| block.parse_property(key.trim(), value.trim()).ok())
            .and_then(|value| block.with_property(state, value))
            .ok_or_else(|| Error::invalid(format!("{} has no such state", block.name)))?;
    }
    Ok(state)
}

/// Vanilla's `Block.UPDATE_*` flags, by their value there.
const VANILLA_FLAGS: [(u32, BlockFlags); 10] = [
    (1, BlockFlags::NOTIFY_NEIGHBORS),
    (2, BlockFlags::NOTIFY_LISTENERS),
    (4, BlockFlags::empty()),
    (8, BlockFlags::empty()),
    (16, BlockFlags::UPDATE_KNOWN_SHAPE),
    (32, BlockFlags::SKIP_DROPS),
    (64, BlockFlags::MOVED),
    (128, BlockFlags::SKIP_REDSTONE_WIRE_STATE_REPLACEMENT),
    (256, BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK),
    (512, BlockFlags::SKIP_BLOCK_ADDED_CALLBACK),
];

pub fn block_flags(mode: u32) -> BlockFlags {
    if mode & set_mode::VANILLA_FLAGS != 0 {
        let wanted = mode >> 16;
        return VANILLA_FLAGS
            .iter()
            .filter(|(value, _)| wanted & value != 0)
            .fold(BlockFlags::empty(), |all, (_, flag)| all | *flag);
    }
    let mut flags = if mode & set_mode::NO_PHYSICS == 0 {
        BlockFlags::NOTIFY_ALL
    } else {
        BlockFlags::NOTIFY_LISTENERS
            | BlockFlags::UPDATE_KNOWN_SHAPE
            | BlockFlags::SKIP_BLOCK_ADDED_CALLBACK
    };
    flags.set(
        BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK,
        mode & set_mode::SKIP_BLOCK_ENTITY_DROPS != 0,
    );
    flags
}

const fn abi_box(shape: &BoundingBox) -> Aabb {
    Aabb {
        min: convert::abi_vec(shape.min),
        max: convert::abi_vec(shape.max),
    }
}

/// The positions of a box in the interface's order: y, then z, then x.
fn positions(area: &BlockBox) -> Result<impl Iterator<Item = BlockPos> + use<>> {
    let side = |min: i32, max: i32| (i64::from(max) - i64::from(min) + 1).max(0);
    let volume = side(area.min.x, area.max.x)
        .saturating_mul(side(area.min.y, area.max.y))
        .saturating_mul(side(area.min.z, area.max.z));
    if volume > i64::from(block_limits::MAX_BOX_VOLUME) {
        return Err(Error::new(status::LIMIT, "too many blocks at once"));
    }
    let (min, max) = (area.min, area.max);
    Ok((min.y..=max.y).flat_map(move |y| {
        (min.z..=max.z).flat_map(move |z| (min.x..=max.x).map(move |x| BlockPos::new(x, y, z)))
    }))
}

/// The first Y above each column's highest block that blocks motion. The server keeps no such map.
fn ocean_floor(chunk: &ChunkData, out: &mut [i32]) {
    let bottom = chunk.section.min_y;
    chunk.section.with_blocks(|sections| {
        for (column, out) in out.iter_mut().enumerate() {
            let (x, z) = (column & 15, column >> 4);
            let highest = (0..sections.len() * CHUNK_WIDTH).rev().find(|y| {
                let state = sections[y / CHUNK_WIDTH].get(x, y % CHUNK_WIDTH, z);
                blocks_movement(state.to_state(), state.to_block_id())
            });
            *out = bottom + highest.map_or(0, |y| y as i32 + 1);
        }
    });
}

impl WorldView {
    /// The state at `pos`: air above and below the world, an error where nothing is loaded.
    pub fn state_at(&self, pos: &BlockPos) -> Result<BlockStateId> {
        if let Some(state) = self.world.get_block_state_id_if_loaded(pos) {
            return Ok(state);
        }
        if self.world.level.is_chunk_loaded(&pos.chunk_position()) {
            Ok(BlockStateId::AIR)
        } else {
            Err(Error::code(status::NOT_LOADED))
        }
    }

    pub fn block_entity(&self, pos: &BlockPos) -> Result<NbtCompound> {
        let mut nbt = self
            .world
            .get_block_entity_nbt(pos)
            .ok_or_else(|| Error::not_found("no block entity"))?;
        if let Some(values) = self
            .world
            .custom_block_entity_data
            .get(pos)
            .and_then(|custom| custom.get_compound(STACK_ROOT).cloned())
        {
            nbt.put_compound(STACK_ROOT, values);
        }
        Ok(nbt)
    }

    pub fn load_block_entity(&self, pos: BlockPos, mut nbt: NbtCompound) -> Result<()> {
        let values = nbt.child_tags.remove(STACK_ROOT);
        self.world
            .load_block_entity_nbt(pos, &nbt)
            .ok_or_else(|| Error::not_found("no block entity"))?;
        self.change_block_data(pos, |custom| match values {
            Some(NbtTag::Compound(values)) if !values.is_empty() => {
                custom.put_compound(STACK_ROOT, values);
            }
            _ => {
                custom.child_tags.remove(STACK_ROOT);
            }
        });
        Ok(())
    }

    pub fn merge_block_entity(&self, pos: BlockPos, change: &NbtCompound) -> Result<()> {
        let mut nbt = self.block_entity(&pos)?;
        // Plugin data replaces the old value instead of merging with it.
        if change.has(STACK_ROOT) {
            nbt.child_tags.remove(STACK_ROOT);
        }
        nbt.merge(change);
        self.load_block_entity(pos, nbt)
    }

    fn change_block_data(&self, pos: BlockPos, change: impl FnOnce(&mut NbtCompound)) {
        change(&mut self.world.custom_block_entity_data.entry(pos).or_default());
        self.world
            .custom_block_entity_data
            .remove_if(&pos, |_, custom| custom.is_empty());
    }

    pub fn set_block(
        &self,
        pos: &BlockPos,
        state: BlockStateId,
        flags: BlockFlags,
    ) -> Result<bool> {
        let old = self.state_at(pos)?;
        if old == state {
            return Ok(false);
        }
        self.world.set_block_state(pos, state, flags);
        Ok(true)
    }
}

impl api::BlocksGlobal for GameServer {
    fn parse_state(&self, _: &Caller<'_>, text: &str) -> Result<StateId> {
        parse_state(text).map(raw)
    }

    fn state_text(&self, _: &Caller<'_>, state: StateId) -> Result<String> {
        registry::state(state).map(state_text)
    }

    fn state_type(&self, _: &Caller<'_>, state: StateId) -> Result<Key> {
        convert::key(registry::state(state)?.id.to_block().name)
    }

    fn state_shape(
        &self,
        _: &Caller<'_>,
        state: StateId,
        pos: Pos,
        out: &mut dyn FnMut(&Aabb),
    ) -> Result<()> {
        registry::state(state)?
            .get_block_collision_shapes_at(&convert::block_pos(pos))
            .for_each(|shape| out(&abi_box(&shape)));
        Ok(())
    }

    fn state_outline(
        &self,
        _: &Caller<'_>,
        state: StateId,
        pos: Pos,
        out: &mut dyn FnMut(&Aabb),
    ) -> Result<()> {
        registry::state(state)?
            .get_block_outline_shapes_at(&convert::block_pos(pos))
            .for_each(|shape| out(&abi_box(&shape)));
        Ok(())
    }
}

impl api::BlocksRead for WorldView {
    fn get(&self, _: WorldHandle, pos: Pos) -> Result<StateId> {
        self.state_at(&convert::block_pos(pos)).map(raw)
    }

    fn get_box(&self, _: WorldHandle, area: BlockBox, out: &mut [StateId]) -> Result<()> {
        for (pos, out) in positions(&area)?.zip(out) {
            *out = self.state_at(&pos).map_or(block_state::NONE, raw);
        }
        Ok(())
    }

    fn entity_nbt(&self, _: WorldHandle, pos: Pos) -> Result<String> {
        Ok(self.block_entity(&convert::block_pos(pos))?.to_string())
    }

    fn entity_nbt_bytes(&self, _: WorldHandle, pos: Pos) -> Result<Vec<u8>> {
        self.block_entity(&convert::block_pos(pos))
            .map(convert::nbt_bytes)
    }

    fn biome(&self, _: WorldHandle, pos: Pos) -> Result<Key> {
        convert::key(self.world.get_biome(&convert::block_pos(pos)).registry_id)
    }

    fn light(&self, _: WorldHandle, pos: Pos) -> Result<Light> {
        let pos = convert::block_pos(pos);
        self.state_at(&pos)?;
        Ok(Light {
            sky: self.world.get_sky_light_level(&pos).into(),
            block: self.world.get_block_light_level(&pos).unwrap_or(0).into(),
        })
    }

    fn drops(
        &self,
        _: WorldHandle,
        pos: Pos,
        tool: Handle,
        breaker: Uuid,
        out: &mut dyn FnMut(&Handle),
    ) -> Result<()> {
        let pos = convert::block_pos(pos);
        self.state_at(&pos)?;
        let tool = self.game.stacks.get(tool)?;
        let breaker = self.entity(breaker).ok();
        let breaker = breaker.as_deref().map(|breaker| breaker as &dyn EntityBase);
        for stack in self.world.get_block_drops(&pos, Some(tool), breaker) {
            out(&self.game.stacks.add(stack));
        }
        Ok(())
    }

    fn can_survive(&self, _: WorldHandle, pos: Pos, state: StateId) -> Result<bool> {
        let state = registry::state(state)?;
        Ok(self.game.server.block_registry.can_place_at(
            Some(&self.game.server),
            Some(&self.world),
            &*self.world,
            None,
            state.id.to_block(),
            state,
            &convert::block_pos(pos),
            None,
            None,
        ))
    }

    fn heights(
        &self,
        _: WorldHandle,
        chunk_x: i32,
        chunk_z: i32,
        kind: u32,
        out: &mut [i32],
    ) -> Result<()> {
        let kind = match kind {
            heightmap::OCEAN_FLOOR => {
                let chunk = self.chunk(Vector2::new(chunk_x, chunk_z))?;
                ocean_floor(&chunk, out);
                return Ok(());
            }
            heightmap::WORLD_SURFACE => ChunkHeightmapType::WorldSurface,
            heightmap::MOTION_BLOCKING => ChunkHeightmapType::MotionBlocking,
            heightmap::MOTION_BLOCKING_NO_LEAVES => ChunkHeightmapType::MotionBlockingNoLeaves,
            _ => return Err(Error::unsupported()),
        };
        if !self
            .world
            .level
            .is_chunk_loaded(&Vector2::new(chunk_x, chunk_z))
        {
            return Err(Error::code(status::NOT_LOADED));
        }
        let columns = (0..16).flat_map(|z| (0..16).map(move |x| (x, z)));
        for ((x, z), out) in columns.zip(out) {
            // The server keeps the highest block, the interface wants the first above it
            *out = self
                .world
                .get_heightmap_height(kind, (chunk_x << 4) + x, (chunk_z << 4) + z)
                + 1;
        }
        Ok(())
    }

    fn data(
        &self,
        _: WorldHandle,
        pos: Pos,
        key: &str,
        out: &mut dyn FnMut(&DataValue),
    ) -> Result<()> {
        let custom = self
            .world
            .custom_block_entity_data
            .get(&convert::block_pos(pos));
        data_values::get(custom.as_deref(), STACK_ROOT, key, out)
    }

    fn data_keys(&self, _: WorldHandle, pos: Pos, out: &mut dyn FnMut(&Str)) -> Result<()> {
        let custom = self
            .world
            .custom_block_entity_data
            .get(&convert::block_pos(pos));
        data_values::keys(custom.as_deref(), STACK_ROOT, out);
        Ok(())
    }
}

impl api::BlocksWrite for WorldView {
    fn set(&mut self, _: WorldHandle, pos: Pos, state: StateId, mode: u32) -> Result<bool> {
        self.set_block(
            &convert::block_pos(pos),
            registry::state(state)?.id,
            block_flags(mode),
        )
    }

    fn set_box(
        &mut self,
        _: WorldHandle,
        area: BlockBox,
        states: &[StateId],
        mode: u32,
    ) -> Result<u64> {
        let flags = block_flags(mode);
        let mut changed = 0;
        for (pos, state) in positions(&area)?.zip(states) {
            if *state == block_state::NONE {
                continue;
            }
            // A position outside loaded chunks is skipped.
            if self
                .set_block(&pos, registry::state(*state)?.id, flags)
                .unwrap_or(false)
            {
                changed += 1;
            }
        }
        Ok(changed)
    }

    fn merge_entity_nbt(&mut self, _: WorldHandle, pos: Pos, snbt: &str) -> Result<()> {
        self.merge_block_entity(convert::block_pos(pos), &convert::snbt_compound(snbt)?)
    }

    fn merge_entity_nbt_bytes(&mut self, _: WorldHandle, pos: Pos, nbt: &[u8]) -> Result<()> {
        self.merge_block_entity(convert::block_pos(pos), &convert::nbt(nbt)?)
    }

    fn set_biome(&mut self, _: WorldHandle, area: BlockBox, biome: Key) -> Result<()> {
        let biome = self
            .game
            .server
            .datapack_manager
            .get_dynamic_registry_raw_id(BIOMES, api::keys::require(biome)?)
            .and_then(|id| u8::try_from(id).ok())
            .ok_or_else(|| Error::not_found("no such biome"))?;
        let (min, max) = (area.min, area.max);
        let chunks = (min.z >> 4..=max.z >> 4)
            .flat_map(|z| (min.x >> 4..=max.x >> 4).map(move |x| Vector2::new(x, z)))
            .map(|pos| self.chunk(pos))
            .collect::<Result<Vec<_>>>()?;
        let bottom = self.world.min_y;
        let low = min.y.max(bottom) - bottom;
        let high = max.y.min(bottom + self.world.dimension.height - 1) - bottom;
        for chunk in chunks {
            let (start_x, start_z) = (chunk.x << 4, chunk.z << 4);
            for y in low >> 2..=high >> 2 {
                for z in min.z.max(start_z) >> 2..=max.z.min(start_z + 15) >> 2 {
                    for x in min.x.max(start_x) >> 2..=max.x.min(start_x + 15) >> 2 {
                        chunk.section.set_relative_biome(
                            (x & 3) as usize,
                            y as usize,
                            (z & 3) as usize,
                            biome,
                        );
                    }
                }
            }
            self.biomes_changed(&chunk);
        }
        Ok(())
    }

    fn destroy(
        &mut self,
        _: WorldHandle,
        pos: Pos,
        tool: Handle,
        _breaker: Uuid,
        flags: u32,
    ) -> Result<bool> {
        let pos = convert::block_pos(pos);
        if self.state_at(&pos)?.to_state().is_air() {
            return Ok(false);
        }
        let tool = self.game.stacks.get(tool)?;
        let effects = flags & destroy_flag::EFFECTS != 0;
        let mut update = BlockFlags::NOTIFY_ALL;
        if flags & destroy_flag::DROP_ITEMS == 0 {
            update |= BlockFlags::SKIP_DROPS;
        }
        // Without the check a block drops as if its tool were right, which no tool stands for.
        let tool = (flags & destroy_flag::CHECK_TOOL != 0 || !tool.is_empty()).then_some(tool);
        Ok(self
            .world
            .break_block_naturally(&pos, tool, effects, update))
    }

    fn set_data(&mut self, _: WorldHandle, pos: Pos, key: &str, value: &DataValue) -> Result<()> {
        let pos = convert::block_pos(pos);
        let value = data_values::read(value)?;
        if self.world.get_block_entity(&pos).is_none() {
            return Err(Error::not_found("no block entity"));
        }
        self.change_block_data(pos, |custom| {
            data_values::set(custom, STACK_ROOT, key, Some(value));
        });
        Ok(())
    }

    fn remove_data(&mut self, _: WorldHandle, pos: Pos, key: &str) -> Result<()> {
        self.change_block_data(convert::block_pos(pos), |custom| {
            data_values::set(custom, STACK_ROOT, key, None);
        });
        Ok(())
    }

    fn update_state(&mut self, _: WorldHandle, pos: Pos, spec: &BlockUpdate) -> Result<bool> {
        // No identity is ever handed out, so a snapshot bound to one is from another server.
        if spec.identity != 0 {
            return Ok(false);
        }
        let pos = convert::block_pos(pos);
        let state = registry::state(spec.state)?;
        let old = self.state_at(&pos)?;
        if old.to_block_id() != state.id.to_block_id() && spec.force == 0 {
            return Ok(false);
        }
        self.set_block(
            &pos,
            state.id,
            block_flags(spec.mode) | BlockFlags::SKIP_BLOCK_ENTITY_REPLACED_CALLBACK,
        )?;
        let change = convert::nbt(convert::bytes_of(&spec.nbt)?)?;
        let remove = convert::items_of(&spec.remove)?;
        if change.is_empty() && remove.is_empty() {
            return Ok(true);
        }
        let mut nbt = self.block_entity(&pos)?;
        for name in remove {
            nbt.child_tags.remove(convert::str_of(name)?);
        }
        for (name, tag) in change.child_tags {
            nbt.child_tags.insert(name, tag);
        }
        self.load_block_entity(pos, nbt)?;
        Ok(true)
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn state_texts_read_back() {
        for text in [
            "minecraft:stone",
            "minecraft:oak_log[axis=x]",
            "minecraft:oak_stairs[facing=north,half=bottom,shape=straight,waterlogged=true]",
        ] {
            let state = parse_state(text).unwrap().to_state();
            assert_eq!(parse_state(&state_text(state)).unwrap(), state.id, "{text}");
        }
        assert!(parse_state("minecraft:stone[axis=x]").is_err());
        assert!(parse_state("minecraft:oak_log[axis=x").is_err());
    }

    #[test]
    fn a_box_goes_through_x_first() {
        let area = BlockBox {
            min: Pos { x: 0, y: 5, z: 0 },
            max: Pos { x: 1, y: 5, z: 1 },
        };
        let seen: Vec<_> = positions(&area)
            .unwrap()
            .map(|pos| (pos.0.x, pos.0.y, pos.0.z))
            .collect();
        assert_eq!(seen, [(0, 5, 0), (1, 5, 0), (0, 5, 1), (1, 5, 1)]);
    }
}
