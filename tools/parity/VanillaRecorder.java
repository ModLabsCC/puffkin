import com.google.gson.Gson;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.function.BooleanSupplier;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.gametest.framework.GameTestServer;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.world.Container;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.storage.LevelStorageSource;

/** Local test driver compiled against the pinned vanilla game-test server. */
public final class VanillaRecorder {
    record Action(int tick, int[] pos, String block, Integer stones) {}
    record Scenario(int lane, int ticks, Action[] actions, int[][] watch) {
        ChunkPos chunk() {
            return new ChunkPos(lane % 8, lane / 8);
        }

        BlockPos at(int[] pos) {
            var c = chunk();
            return new BlockPos(c.getMinBlockX() + pos[0], 270 + pos[1], c.getMinBlockZ() + pos[2]);
        }

        void apply(ServerLevel level, int tick) {
            for (var a : actions) {
                if (a.tick != tick) continue;
                var pos = at(a.pos);
                if (a.block != null) {
                    var block = BuiltInRegistries.BLOCK.getOptional(Identifier.parse(a.block)).orElseThrow();
                    level.setBlockAndUpdate(pos, block.defaultBlockState());
                }
                if (a.stones != null) {
                    var container = (Container) level.getBlockEntity(pos);
                    container.setItem(0, new ItemStack(Items.STONE, a.stones));
                    container.setChanged();
                }
            }
        }

        int[][] observe(ServerLevel level) {
            var row = new int[watch.length][2];
            for (int i = 0; i < watch.length; i++) {
                var pos = at(watch[i]);
                row[i][0] = Block.getId(level.getBlockState(pos));
                int total = -1;
                if (level.getBlockEntity(pos) instanceof Container inv) {
                    total = 0;
                    for (int j = 0; j < inv.getContainerSize(); j++) total += inv.getItem(j).getCount();
                }
                row[i][1] = total;
            }
            return row;
        }
    }

    public static void main(String[] args) {
        try {
            recordScenarios(args);
        } catch (Throwable failure) {
            failure.printStackTrace();
            System.exit(1);
        }
        // Vanilla keeps background executors alive after the server closes.
        System.exit(0);
    }

    private static void recordScenarios(String[] args) throws Throwable {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var gson = new Gson();
        var storage = LevelStorageSource.createDefault(Files.createTempDirectory(Path.of("."), "world-"));
        var access = storage.createAccess("parity");
        try (var server = GameTestServer.create(Thread.currentThread(), access,
                ServerPacksSource.createPackRepository(access), Optional.empty(), false, 1)) {
            var lookup = MethodHandles.privateLookupIn(GameTestServer.class, MethodHandles.lookup());
            var init = lookup.findVirtual(GameTestServer.class, "initServer", MethodType.methodType(boolean.class));
            if (!(boolean) init.invokeExact(server)) throw new IllegalStateException("GameTest startup failed");
            if (args.length == 3 && args[2].equals("entities")) {
                EntityRecorder.run(server, Path.of(args[0]), Path.of(args[1]));
                return;
            }
            var scenarios = gson.fromJson(Files.readString(Path.of(args[0])), Scenario[].class);
            // Run MinecraftServer's normal tick without starting the built-in test batches.
            var tick = lookup
                    .findSpecial(MinecraftServer.class, "tickServer",
                            MethodType.methodType(void.class, BooleanSupplier.class), GameTestServer.class)
                    .bindTo(server);
            var drain = lookup.findVirtual(GameTestServer.class, "waitUntilNextTick",
                    MethodType.methodType(void.class)).bindTo(server);
            BooleanSupplier always = () -> true;
            var world = server.overworld();
            var traces = new ArrayList<List<int[][]>>();
            int last = 0;
            for (var s : scenarios) {
                world.getChunkSource().updateChunkForced(s.chunk(), true);
                world.getChunk(s.chunk().x(), s.chunk().z());
                traces.add(new ArrayList<>());
                last = Math.max(last, s.ticks);
            }
            long deadline = System.nanoTime() + java.time.Duration.ofSeconds(30).toNanos();
            while (true) {
                tick.invokeExact(always);
                drain.invokeExact();
                // A loaded chunk can still be waiting for its transition to ticking.
                while (world.getChunkSource().pollTask()) {
                    // Drain work that the dedicated server normally pumps between ticks.
                }
                boolean ready = true;
                for (var s : scenarios) ready &= world.isPositionTickingWithEntitiesLoaded(s.chunk().pack());
                if (ready) break;
                if (System.nanoTime() - deadline >= 0) {
                    var missing = new ArrayList<Integer>();
                    for (var s : scenarios) {
                        if (!world.isPositionTickingWithEntitiesLoaded(s.chunk().pack())) missing.add(s.lane);
                    }
                    throw new IllegalStateException("Inactive lanes after 30 seconds: " + missing);
                }
                Thread.sleep(2);
            }
            for (int t = 0; t <= last; t++) {
                for (var s : scenarios) s.apply(world, t);
                if (t > 0) {
                    long before = world.getGameTime();
                    tick.invokeExact(always);
                    drain.invokeExact();
                    if (world.getGameTime() != before + 1) throw new IllegalStateException("Tick did not advance");
                }
                for (int i = 0; i < scenarios.length; i++) {
                    var scenario = scenarios[i];
                    if (t <= scenario.ticks) {
                        if (!world.isPositionTickingWithEntitiesLoaded(scenario.chunk().pack())) {
                            throw new IllegalStateException("Inactive lane " + scenario.lane);
                        }
                        traces.get(i).add(scenario.observe(world));
                    }
                }
            }
            Files.writeString(Path.of(args[1]), gson.toJson(traces));
        }
    }
}
