package puffkin.bukkit;

import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;

/** A block as it was when a plugin asked for it. */
class StateAt implements BlockState {
    final BlockAt block;
    /** A block that is about to be placed has nothing in the world yet. */
    final boolean isPlaced;
    private final Material type;
    private int state;

    StateAt(BlockAt block) {
        this.block = block;
        type = block.getType();
        isPlaced = !block.equals(LoadedWorld.placing);
        state = isPlaced ? block.state() : 0;
    }

    public boolean update() {
        if (block.getType() != type) {
            return false;
        }
        if (isPlaced) {
            block.setState(state);
            write();
            // What comes with the values, such as the fire of a furnace
            state = block.state();
        } else {
            Tasks.INSTANCE.soon(this::write);
        }
        return true;
    }

    /** Writes the values that are not in the state of the block. */
    void write() {}

    public Block getBlock() {
        return block;
    }

    public Material getType() {
        return type;
    }

    public World getWorld() {
        return block.getWorld();
    }

    public int getX() {
        return block.getX();
    }

    public int getY() {
        return block.getY();
    }

    public int getZ() {
        return block.getZ();
    }

    public Location getLocation() {
        return block.getLocation();
    }
}
