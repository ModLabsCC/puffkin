package dev.soulshale.extractor.golden;

import java.io.BufferedOutputStream;
import java.io.DataOutputStream;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.Map;
import java.util.zip.GZIPOutputStream;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.registries.Registries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.level.biome.FixedBiomeSource;
import net.minecraft.world.level.chunk.ChunkGenerator;
import net.minecraft.world.level.chunk.ChunkGeneratorStructureState;
import net.minecraft.world.level.levelgen.FlatLevelSource;
import net.minecraft.world.level.levelgen.NoiseBasedChunkGenerator;
import net.minecraft.world.level.levelgen.NoiseGeneratorSettings;
import net.minecraft.world.level.levelgen.flat.FlatLevelGeneratorSettings;

/**
 * Records areas of the worlds that {@link WorldSweep} has no kind for, in its format. The kind
 * {@code flat_<preset>} is a superflat world with the settings of that preset and {@code
 * biome_<biome>} is a normal world with only that biome. {@code flat}, the default superflat
 * world, is here too because {@link WorldSweep} gives it the sea level of a normal world.
 */
final class OwnSweep {
  private static final String FLAT = "flat";
  private static final String BIOME = "biome_";

  private OwnSweep() {}

  static boolean records(String area) {
    return area.startsWith(FLAT) || area.startsWith(BIOME);
  }

  static void record(Path out, String area) throws Exception {
    FeatureGoldens.init();
    String[] parts = area.split(":");
    String kind = parts[0];
    long seed = Long.parseLong(parts[1]);
    int x0 = Integer.parseInt(parts[2]);
    int z0 = Integer.parseInt(parts[3]);
    int size = Integer.parseInt(parts[4]);
    WorldSweep.Sweep sweep = sweep(kind, seed);
    for (int z = z0 - 1; z <= z0 + size; z++) {
      for (int x = x0 - 1; x <= x0 + size; x++) {
        sweep.features(x, z);
      }
    }
    Files.createDirectories(out);
    Path file = out.resolve(area.replace(':', '_') + ".bin.gz");
    try (DataOutputStream o =
        new DataOutputStream(
            new BufferedOutputStream(new GZIPOutputStream(Files.newOutputStream(file), 1 << 16)))) {
      o.writeInt(0x56535750);
      o.writeInt(2);
      o.writeUTF(kind);
      o.writeLong(seed);
      o.writeInt(sweep.dimension.minY());
      o.writeInt(sweep.dimension.height());
      o.writeInt(x0);
      o.writeInt(z0);
      o.writeInt(size);
      Map<String, Integer> biomes = new HashMap<>();
      for (int z = z0; z < z0 + size; z++) {
        for (int x = x0; x < x0 + size; x++) {
          sweep.write(sweep.get(x, z), o, biomes);
        }
      }
    }
    WorldSweep.clearWorlds();
  }

  private static WorldSweep.Sweep sweep(String kind, long seed) throws Exception {
    HolderLookup.Provider lookup = FeatureGoldens.lookup;
    boolean flat = kind.startsWith(FLAT);
    WorldSweep.Sweep sweep = new WorldSweep.Sweep(flat ? "flat" : "overworld", seed);
    ChunkGenerator generator;
    if (kind.equals(FLAT)) {
      generator = sweep.generator;
    } else if (flat) {
      Identifier preset = Identifier.withDefaultNamespace(kind.substring(FLAT.length() + 1));
      FlatLevelGeneratorSettings settings =
          lookup
              .lookupOrThrow(Registries.FLAT_LEVEL_GENERATOR_PRESET)
              .getOrThrow(ResourceKey.create(Registries.FLAT_LEVEL_GENERATOR_PRESET, preset))
              .value()
              .settings();
      // The validation below took layers out of them if this preset was recorded before.
      settings.updateLayers();
      generator = new FlatLevelSource(settings);
    } else {
      Identifier biome = Identifier.withDefaultNamespace(kind.substring(BIOME.length()));
      generator =
          new NoiseBasedChunkGenerator(
              new FixedBiomeSource(
                  lookup
                      .lookupOrThrow(Registries.BIOME)
                      .getOrThrow(ResourceKey.create(Registries.BIOME, biome))),
              ((NoiseBasedChunkGenerator) sweep.generator).generatorSettings());
    }
    // The first decorated chunk takes the layers that don't block motion out of the terrain, and
    // only the structures that started before it still see them. Here none does.
    generator.validate();
    ChunkGeneratorStructureState state =
        generator.createState(
            FeatureGoldens.registryAccess.lookupOrThrow(Registries.STRUCTURE_SET),
            sweep.world.randomState,
            seed);
    state.ensureStructuresGenerated();
    set(WorldSweep.Sweep.class, sweep, "generator", generator);
    set(WorldSweep.Sweep.class, sweep, "state", state);
    Object chunks = sweep.world.level.chunkCache;
    set(chunks.getClass(), chunks, "generator", generator);
    set(sweep.world.getClass(), sweep.world, "settings", withSeaLevelOf(generator, sweep));
    return sweep;
  }

  /** The settings that the recorder's levels take their sea level from. */
  private static NoiseGeneratorSettings withSeaLevelOf(
      ChunkGenerator generator, WorldSweep.Sweep sweep) {
    NoiseGeneratorSettings settings = sweep.world.settings;
    return new NoiseGeneratorSettings(
        settings.noiseSettings(),
        settings.defaultFluid(),
        settings.noiseRouter(),
        settings.materialRule(),
        settings.spawnTarget(),
        generator.getSeaLevel(),
        settings.disableMobGeneration(),
        settings.aquifers(),
        settings.useLegacyRandomSource(),
        settings.debugFunctions());
  }

  private static void set(Class<?> type, Object target, String name, Object value)
      throws Exception {
    Field field = type.getDeclaredField(name);
    field.setAccessible(true);
    field.set(target, value);
  }
}
