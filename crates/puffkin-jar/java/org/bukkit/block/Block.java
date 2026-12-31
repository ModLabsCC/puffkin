package org.bukkit.block;

import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;

public interface Block {
    Block getRelative(int x, int y, int z);

    Material getType();

    World getWorld();

    int getX();

    int getY();

    int getZ();

    Location getLocation();

    void setType(Material type);

    void setType(Material type, boolean applyPhysics);

    boolean isEmpty();

    BlockState getState();
}
