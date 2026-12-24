package puffkin.bukkit;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.Player;
import puffkin.Scope;
import wit.world.WorldSpawnLocation;

public final class LoadedWorld implements World {
    private static final Map<UUID, LoadedWorld> WORLDS = new HashMap<>();

    /** The place of a block that is about to be placed, and what plugins see there. */
    static BlockAt placing;
    static Material placed;
    static boolean isChanged;

    private final String name;
    /** What the server finds it by. */
    private final String key;
    private final UUID id;
    private Scope scope;
    private int handle;

    private LoadedWorld(int handle, UUID id) {
        this.id = id;
        String folder = wit.world.World.getId(handle);
        String dimension = wit.world.World.getDimension(handle);
        int[] worlds = wit.server.Server.getAllWorlds(RunningServer.handle());
        if (wit.world.World.getId(worlds[0]).equals(folder)) {
            name = folder + suffix(dimension);
            key = dimension;
        } else {
            // One that a plugin added has a folder of its own
            name = folder;
            key = folder;
        }
    }

    private static String suffix(String dimension) {
        return switch (dimension) {
            case "minecraft:overworld" -> "";
            case "minecraft:the_nether" -> "_nether";
            case "minecraft:the_end" -> "_the_end";
            default -> "_" + dimension.replace(':', '_');
        };
    }

    /** The one object for the world a handle is for. */
    public static LoadedWorld of(int handle) {
        wit.uuid.Uuid uuid = wit.world.World.getUuid(handle);
        UUID id = new UUID(uuid.high, uuid.low);
        LoadedWorld world = WORLDS.get(id);
        if (world == null) {
            world = new LoadedWorld(handle, id);
            WORLDS.put(id, world);
        }
        world.scope = Scope.current();
        world.handle = handle;
        return world;
    }

    public int handle() {
        if (scope != Scope.current()) {
            int found = wit.server.Server.getWorldByName(RunningServer.handle(), key);
            if (found == 0) {
                throw new IllegalStateException("World unloaded");
            }
            handle = found;
            scope = Scope.current();
        }
        return handle;
    }

    /** How messages name a world. */
    public static String key(World world) {
        String key = ((LoadedWorld) world).key;
        return key.indexOf(':') < 0 ? "minecraft:" + key : key;
    }

    /** One more handle, for the server to keep. */
    int again() {
        return wit.server.Server.getWorldByName(RunningServer.handle(), key);
    }

    public String getName() {
        return name;
    }

    public UUID getUID() {
        return id;
    }

    public Block getBlockAt(int x, int y, int z) {
        return new BlockAt(this, x, y, z);
    }

    public Block getBlockAt(Location location) {
        return getBlockAt(location.getBlockX(), location.getBlockY(), location.getBlockZ());
    }

    public List<Player> getPlayers() {
        List<Player> players = new ArrayList<>();
        for (int player : wit.server.Server.getPlayersInWorld(RunningServer.handle(), again())) {
            players.add(OnlinePlayer.of(player));
        }
        return players;
    }

    public Location getSpawnLocation() {
        WorldSpawnLocation spawn = wit.world.World.getSpawnLocation(handle());
        return new Location(
            this, spawn.pos.x, spawn.pos.y, spawn.pos.z, spawn.yaw, spawn.pitch);
    }

    public long getSeed() {
        return wit.world.World.getSeed(handle());
    }

    public int getMinHeight() {
        return wit.world.World.getMinY(handle());
    }

    public int getMaxHeight() {
        return getMinHeight() + wit.world.World.getHeight(handle());
    }

    public int getSeaLevel() {
        return wit.world.World.getSeaLevel(handle());
    }

    public long getTime() {
        long time = getFullTime() % 24000;
        return time < 0 ? time + 24000 : time;
    }

    public void setTime(long time) {
        long margin = (time - getFullTime()) % 24000;
        if (margin < 0) {
            margin += 24000;
        }
        wit.world.World.setTimeOfDay(handle(), getFullTime() + margin);
    }

    public long getFullTime() {
        return wit.world.World.getTimeOfDay(handle());
    }

    public boolean hasStorm() {
        return wit.world.World.isRaining(handle());
    }

    public boolean isThundering() {
        return wit.world.World.isThundering(handle());
    }

    public int hashCode() {
        return id.hashCode();
    }

    public boolean equals(Object other) {
        return other instanceof LoadedWorld world && world.id.equals(id);
    }

    public String toString() {
        return "CraftWorld{name=" + name + '}';
    }
}
