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
import puffkin.bukkit.RunningServer;

public final class Bukkit {
    private Bukkit() {}

    public static Server getServer() {
        return RunningServer.INSTANCE;
    }

    public static String getName() {
        return getServer().getName();
    }

    public static String getVersion() {
        return getServer().getVersion();
    }

    public static String getMinecraftVersion() {
        return getServer().getMinecraftVersion();
    }

    public static Collection<? extends Player> getOnlinePlayers() {
        return getServer().getOnlinePlayers();
    }

    public static int getMaxPlayers() {
        return getServer().getMaxPlayers();
    }

    public static int getPort() {
        return getServer().getPort();
    }

    public static boolean getOnlineMode() {
        return getServer().getOnlineMode();
    }

    public static int broadcastMessage(String message) {
        return getServer().broadcastMessage(message);
    }

    public static Player getPlayer(String name) {
        return getServer().getPlayer(name);
    }

    public static Player getPlayerExact(String name) {
        return getServer().getPlayerExact(name);
    }

    public static Player getPlayer(UUID id) {
        return getServer().getPlayer(id);
    }

    public static PluginManager getPluginManager() {
        return getServer().getPluginManager();
    }

    public static BukkitScheduler getScheduler() {
        return getServer().getScheduler();
    }

    public static List<World> getWorlds() {
        return getServer().getWorlds();
    }

    public static World getWorld(String name) {
        return getServer().getWorld(name);
    }

    public static World getWorld(UUID id) {
        return getServer().getWorld(id);
    }

    public static Logger getLogger() {
        return getServer().getLogger();
    }

    public static PluginCommand getPluginCommand(String name) {
        return getServer().getPluginCommand(name);
    }

    public static ConsoleCommandSender getConsoleSender() {
        return getServer().getConsoleSender();
    }

    public static boolean isPrimaryThread() {
        return getServer().isPrimaryThread();
    }
}
