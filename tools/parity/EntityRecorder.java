import com.google.gson.Gson;
import com.mojang.authlib.GameProfile;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.List;
import java.util.UUID;
import net.minecraft.core.UUIDUtil;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.TagParser;
import net.minecraft.resources.Identifier;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ClientInformation;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.util.ProblemReporter;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.Interaction;
import net.minecraft.world.level.storage.TagValueInput;
import net.minecraft.world.level.storage.TagValueOutput;
import net.minecraft.world.phys.Vec3;

final class EntityRecorder {
    record Case(String name, String kind, String snbt, String[] keys) {}
    record Frame(String data, double[] bounds, boolean pickable, boolean projectile,
                 boolean pushable, boolean attacked, boolean interacted) {}
    record Trace(String name, String input, String[] keys, List<Frame> frames) {}

    static void run(MinecraftServer server, Path input, Path output) throws Exception {
        var gson = new Gson();
        var cases = gson.fromJson(Files.readString(input), Case[].class);
        var player = new ServerPlayer(server, server.overworld(),
                new GameProfile(new UUID(0, 42), "Parity"), ClientInformation.createDefault());
        var traces = new ArrayList<Trace>();
        for (var c : cases) {
            var nbt = TagParser.parseCompoundFully(c.snbt);
            nbt.putString("id", "minecraft:" + c.kind);
            var frames = new ArrayList<Frame>();
            var type = BuiltInRegistries.ENTITY_TYPE.getOptional(Identifier.parse(c.kind)).orElseThrow();
            var initial = encode(nbt);
            for (int pass = 0; pass < 2; pass++) {
                var entity = type.create(server.overworld(), EntitySpawnReason.COMMAND);
                entity.load(TagValueInput.create(ProblemReporter.DISCARDING, server.registryAccess(), nbt));
                entity.setPos(8, 270, 8);
                if (pass == 0) {
                    snapshot(entity, c, player, frames);
                    entity.setPos(9, 271, 10);
                    if (entity instanceof Interaction target) {
                        target.interact(player, InteractionHand.MAIN_HAND, Vec3.ZERO);
                        target.skipAttackInteraction(player);
                    }
                    entity.tick();
                }
                nbt = snapshot(entity, c, player, frames);
            }
            traces.add(new Trace(c.name, initial, c.keys, frames));
        }
        Files.writeString(output, gson.toJson(traces));
    }

    private static CompoundTag snapshot(Entity entity, Case c, ServerPlayer player,
                                        List<Frame> frames) throws Exception {
        var output = TagValueOutput.createWithContext(ProblemReporter.DISCARDING, entity.registryAccess());
        entity.saveWithoutId(output);
        var saved = output.buildResult();
        var selected = new CompoundTag();
        for (var key : c.keys) {
            if (saved.contains(key)) selected.put(key, saved.get(key));
        }
        var box = entity.getBoundingBox();
        frames.add(new Frame(encode(selected),
                new double[]{box.getXsize(), box.getYsize(), box.getZsize()},
                entity.isPickable(), entity.canBeHitByProjectile(), entity.isPushable(),
                matches(saved, "attack", player), matches(saved, "interaction", player)));
        return saved;
    }

    private static boolean matches(CompoundTag saved, String key, ServerPlayer player) {
        var action = saved.getCompoundOrEmpty(key);
        return Arrays.equals(action.getIntArray("player").orElse(null), UUIDUtil.uuidToIntArray(player.getUUID()))
                && action.getLongOr("timestamp", -1) == player.level().getGameTime();
    }

    private static String encode(CompoundTag tag) throws Exception {
        var buffer = new ByteArrayOutputStream();
        NbtIo.write(tag, new DataOutputStream(buffer));
        return HexFormat.of().formatHex(buffer.toByteArray());
    }
}
