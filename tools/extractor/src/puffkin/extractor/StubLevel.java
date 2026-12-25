package puffkin.extractor;

import java.util.Collection;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.particles.ExplosionParticleInfo;
import net.minecraft.core.particles.ParticleOptions;
import net.minecraft.resources.ResourceKey;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;
import net.minecraft.util.random.WeightedList;
import net.minecraft.world.Difficulty;
import net.minecraft.world.TickRateManager;
import net.minecraft.world.attribute.EnvironmentAttributeSystem;
import net.minecraft.world.clock.ClockManager;
import net.minecraft.world.damagesource.DamageSource;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.boss.enderdragon.EnderDragonPart;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlagSet;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.crafting.RecipeAccess;
import net.minecraft.world.level.ExplosionDamageCalculator;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.level.chunk.ChunkSource;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.entity.LevelEntityGetter;
import net.minecraft.world.level.gameevent.GameEvent;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.level.material.Fluids;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.level.saveddata.maps.MapItemSavedData;
import net.minecraft.world.level.storage.LevelData;
import net.minecraft.world.level.storage.WritableLevelData;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.scores.Scoreboard;
import net.minecraft.world.ticks.LevelTickAccess;

/** An empty world to create entities in, without a server. What an entity's constructor doesn't need throws. */
final class StubLevel extends Level {
    private final Scoreboard scoreboard = new Scoreboard();
    private final TickRateManager tickRates = new TickRateManager();
    private final WorldBorder border = new WorldBorder();
    private final EnvironmentAttributeSystem attributes;

    StubLevel(RegistryAccess registries, ResourceKey<DimensionType> type) {
        super(new StubData(), OVERWORLD, registries, registries.getOrThrow(type), false, 0);
        attributes = EnvironmentAttributeSystem.builder().addConstantLayer(dimensionType().attributes()).build();
    }

    private record StubData() implements WritableLevelData {
        @Override
        public void setSpawn(LevelData.RespawnData spawn) {
            throw new UnsupportedOperationException();
        }

        @Override
        public LevelData.RespawnData getRespawnData() {
            return LevelData.RespawnData.DEFAULT;
        }

        @Override
        public long getGameTime() {
            return 0;
        }

        @Override
        public boolean isHardcore() {
            return false;
        }

        @Override
        public Difficulty getDifficulty() {
            return Difficulty.NORMAL;
        }

        @Override
        public boolean isDifficultyLocked() {
            return false;
        }
    }

    @Override
    public BlockState getBlockState(BlockPos pos) {
        return Blocks.AIR.defaultBlockState();
    }

    @Override
    public FluidState getFluidState(BlockPos pos) {
        return Fluids.EMPTY.defaultFluidState();
    }

    @Override
    public EnvironmentAttributeSystem environmentAttributes() {
        return attributes;
    }

    @Override
    public Scoreboard getScoreboard() {
        return scoreboard;
    }

    @Override
    public TickRateManager tickRateManager() {
        return tickRates;
    }

    @Override
    public WorldBorder getWorldBorder() {
        return border;
    }

    @Override
    public FeatureFlagSet enabledFeatures() {
        return FeatureFlags.DEFAULT_FLAGS;
    }

    @Override
    public List<? extends Player> players() {
        return List.of();
    }

    @Override
    public LevelData.RespawnData getRespawnData() {
        return LevelData.RespawnData.DEFAULT;
    }

    @Override
    public void playSeededSound(
            Entity except, double x, double y, double z, Holder<SoundEvent> sound, SoundSource source, float volume,
            float pitch, long seed) {}

    @Override
    public void playSeededSound(
            Entity except, Entity from, Holder<SoundEvent> sound, SoundSource source, float volume, float pitch, long seed) {}

    @Override
    public void gameEvent(Holder<GameEvent> event, Vec3 position, GameEvent.Context context) {}

    @Override
    public void levelEvent(Entity source, int type, BlockPos pos, int data) {}

    @Override
    public void sendBlockUpdated(BlockPos pos, BlockState old, BlockState current, int updateFlags) {}

    @Override
    public void destroyBlockProgress(int id, BlockPos pos, int progress) {}

    @Override
    public void setRespawnData(LevelData.RespawnData data) {
        throw new UnsupportedOperationException();
    }

    @Override
    protected LevelEntityGetter<Entity> getEntities() {
        throw new UnsupportedOperationException();
    }

    @Override
    public Entity getEntity(int id) {
        throw new UnsupportedOperationException();
    }

    @Override
    public Collection<EnderDragonPart> dragonParts() {
        throw new UnsupportedOperationException();
    }

    @Override
    public int getSeaLevel() {
        throw new UnsupportedOperationException();
    }

    @Override
    public Holder<Biome> getUncachedBiome(int x, int y, int z) {
        throw new UnsupportedOperationException();
    }

    @Override
    public ClockManager clockManager() {
        throw new UnsupportedOperationException();
    }

    @Override
    public RecipeAccess recipeAccess() {
        throw new UnsupportedOperationException();
    }

    @Override
    public ChunkSource getChunkSource() {
        throw new UnsupportedOperationException();
    }

    @Override
    public MapItemSavedData getMapData(MapId id) {
        throw new UnsupportedOperationException();
    }

    @Override
    public LevelTickAccess<Block> getBlockTicks() {
        throw new UnsupportedOperationException();
    }

    @Override
    public LevelTickAccess<Fluid> getFluidTicks() {
        throw new UnsupportedOperationException();
    }

    @Override
    public void explode(
            Entity source, DamageSource damageSource, ExplosionDamageCalculator calculator, double x, double y, double z,
            float radius, boolean fire, Level.ExplosionInteraction interaction, ParticleOptions small, ParticleOptions large,
            WeightedList<ExplosionParticleInfo> blockParticles, Holder<SoundEvent> sound) {
        throw new UnsupportedOperationException();
    }
}
