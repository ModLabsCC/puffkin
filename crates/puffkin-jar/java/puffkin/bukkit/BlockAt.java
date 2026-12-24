package puffkin.bukkit;

import java.util.Locale;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import wit.common.BlockPos;
import wit.world.BlockFlags;

public final class BlockAt implements Block {
    private final LoadedWorld world;
    private final int x, y, z;

    public BlockAt(LoadedWorld world, int x, int y, int z) {
        this.world = world;
        this.x = x;
        this.y = y;
        this.z = z;
    }

    /** The block a player is about to place, which plugins already see in the world. */
    public static BlockAt placed(World world, BlockPos position, String name) {
        BlockAt block = new BlockAt((LoadedWorld) world, position.x, position.y, position.z);
        LoadedWorld.placing = block;
        LoadedWorld.placed = material(name);
        LoadedWorld.isChanged = false;
        return block;
    }

    /** Ends the time a block is about to be placed, and does what plugins did to it. */
    public void settle() {
        Material changed = LoadedWorld.placed;
        LoadedWorld.placing = null;
        LoadedWorld.placed = null;
        if (LoadedWorld.isChanged) {
            Tasks.INSTANCE.soon(() -> setType(changed));
        }
    }

    private static Material material(String name) {
        return Material.getMaterial(
            name.substring(name.indexOf(':') + 1).toUpperCase(Locale.ROOT));
    }

    private BlockPos position() {
        BlockPos position = new BlockPos();
        position.x = x;
        position.y = y;
        position.z = z;
        return position;
    }

    public Material getType() {
        if (equals(LoadedWorld.placing)) {
            return LoadedWorld.placed;
        }
        return material(wit.world.World.getBlock(world.handle(), position()).name);
    }

    public boolean isEmpty() {
        return getType().isAir();
    }

    public void setType(Material type) {
        setType(type, true);
    }

    public void setType(Material type, boolean applyPhysics) {
        if (type == null) {
            throw new IllegalArgumentException("Material cannot be null");
        }
        if (equals(LoadedWorld.placing)) {
            LoadedWorld.placed = type;
            LoadedWorld.isChanged = true;
            return;
        }
        int flags = BlockFlags.notifyListeners()
            | (applyPhysics ? BlockFlags.notifyNeighbors() : BlockFlags.forceState());
        String name = "minecraft:" + type.name().toLowerCase(Locale.ROOT);
        if (!wit.world.World.setBlockByName(world.handle(), position(), name, flags)) {
            throw new IllegalArgumentException(type + " is not a block");
        }
    }

    public Block getRelative(int x, int y, int z) {
        return new BlockAt(world, this.x + x, this.y + y, this.z + z);
    }

    public Location getLocation() {
        return new Location(world, x, y, z);
    }

    public World getWorld() {
        return world;
    }

    public int getX() {
        return x;
    }

    public int getY() {
        return y;
    }

    public int getZ() {
        return z;
    }

    public boolean equals(Object other) {
        return other instanceof BlockAt block && block.x == x && block.y == y && block.z == z
            && block.world.equals(world);
    }

    public int hashCode() {
        return y << 24 ^ x ^ z ^ world.hashCode();
    }
}
