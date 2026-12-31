package puffkin.bukkit;

import java.util.Locale;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import wit.blockEntity.BlockEntityType;
import wit.common.BlockPos;
import wit.event.Event;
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

    /** The furnace, brewing stand or hopper that an event is about. */
    public static BlockAt ofContainer(int event, BlockPos position) {
        LoadedWorld world = LoadedWorld.of(Event.containerDetails(event).targetWorld);
        return new BlockAt(world, position.x, position.y, position.z);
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

    public BlockState getState() {
        Material type = getType();
        if (type == Material.FURNACE) {
            return new FurnaceAt(this);
        }
        if (type == Material.BLAST_FURNACE) {
            return new FurnaceAt.Blast(this);
        }
        return type == Material.SMOKER ? new FurnaceAt.Smoking(this) : new StateAt(this);
    }

    /** The server's number for how the block looks. */
    int state() {
        return wit.world.World.getBlockStateId(world.handle(), position());
    }

    void setState(int state) {
        wit.world.World.setBlockState(world.handle(), position(), state,
            BlockFlags.notifyListeners() | BlockFlags.notifyNeighbors());
    }

    /** Null for a block without values of its own. */
    BlockEntityType entity() {
        return wit.world.World.getBlockEntity(world.handle(), position());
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
