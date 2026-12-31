package org.bukkit.block;

import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;

public interface BlockState {
    Block getBlock();

    Material getType();

    World getWorld();

    int getX();

    int getY();

    int getZ();

    Location getLocation();

    boolean update();
}
