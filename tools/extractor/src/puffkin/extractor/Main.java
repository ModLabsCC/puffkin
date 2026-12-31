package puffkin.extractor;

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonElement;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Map;
import java.util.TreeMap;
import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.core.RegistryAccess;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.WorldLoader;
import net.minecraft.server.packs.repository.PackRepository;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.permissions.LevelBasedPermissionSet;
import net.minecraft.util.Util;
import net.minecraft.world.level.WorldDataConfiguration;

/** Writes the game data that puffkin-codegen reads from {@code assets/}, taken from the official server jar. */
public final class Main {
    private static final Gson GSON = new GsonBuilder().disableHtmlEscaping().create();

    private Main() {}

    public static void main(String[] args) throws Exception {
        Path out = Path.of(args[0]);
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        RegistryAccess registries = loadBuiltInPack();

        Map<String, JsonElement> files = new TreeMap<>();
        Protocol.extract(registries, files);
        World.extract(registries, files);
        Blocks.extract(registries, files);
        Items.extract(registries, files);
        Entities.extract(registries, files);
        files.put("item_component_hashes.json", ComponentHashes.extract(registries));

        Files.createDirectories(out);
        for (Map.Entry<String, JsonElement> file : files.entrySet()) {
            Files.writeString(out.resolve(file.getKey()), GSON.toJson(file.getValue()) + "\n");
        }
        // The vanilla background executor would keep the process alive
        System.exit(0);
    }

    /** Loads what a new world without other packs has. This also binds the tags and the item components. */
    private static RegistryAccess loadBuiltInPack() throws Exception {
        PackRepository packs = ServerPacksSource.createVanillaTrustedRepository();
        var config = new WorldLoader.InitConfig(
            new WorldLoader.PackConfig(packs, WorldDataConfiguration.DEFAULT, false, true),
            Commands.CommandSelection.DEDICATED,
            LevelBasedPermissionSet.OWNER);
        return Util.<RegistryAccess>blockUntilDone(executor -> WorldLoader.load(
            config,
            context -> new WorldLoader.DataLoadOutput<>(null, context.datapackDimensions()),
            (resources, managers, layers, cookie) -> layers.compositeAccess(),
            Util.backgroundExecutor(),
            executor)).get();
    }
}
