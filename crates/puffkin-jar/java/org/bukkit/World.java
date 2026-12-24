package org.bukkit;

import java.util.List;
import java.util.UUID;
import org.bukkit.block.Block;
import org.bukkit.entity.Player;

public interface World {
    String getName();

    UUID getUID();

    Block getBlockAt(int x, int y, int z);

    default Block getBlockAt(Location location) {
        return getBlockAt(location.getBlockX(), location.getBlockY(), location.getBlockZ());
    }

    List<Player> getPlayers();

    Location getSpawnLocation();

    long getSeed();

    int getMinHeight();

    int getMaxHeight();

    int getSeaLevel();

    long getTime();

    void setTime(long time);

    long getFullTime();

    boolean hasStorm();

    boolean isThundering();
}
