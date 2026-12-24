package org.bukkit;

import java.util.Collection;
import java.util.List;
import java.util.UUID;
import java.util.logging.Logger;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.entity.Player;
import org.bukkit.plugin.PluginManager;
import org.bukkit.scheduler.BukkitScheduler;

public interface Server {
    String BROADCAST_CHANNEL_USERS = "bukkit.broadcast.user";
    String BROADCAST_CHANNEL_ADMINISTRATIVE = "bukkit.broadcast.admin";

    String getName();

    String getVersion();

    String getMinecraftVersion();

    Collection<? extends Player> getOnlinePlayers();

    int getMaxPlayers();

    int getPort();

    boolean getOnlineMode();

    default int broadcastMessage(String message) {
        throw new UnsupportedOperationException();
    }

    Player getPlayer(String name);

    Player getPlayerExact(String name);

    Player getPlayer(UUID id);

    PluginManager getPluginManager();

    BukkitScheduler getScheduler();

    List<World> getWorlds();

    World getWorld(String name);

    World getWorld(UUID id);

    Logger getLogger();

    PluginCommand getPluginCommand(String name);

    ConsoleCommandSender getConsoleSender();

    boolean isPrimaryThread();
}
