package puffkin.bukkit;

import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import java.util.logging.Level;
import java.util.logging.Logger;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.entity.Player;
import org.bukkit.plugin.PluginManager;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.scheduler.BukkitScheduler;
import puffkin.Scope;
import wit.context.Context;

public final class RunningServer implements Server {
    public static final RunningServer INSTANCE = new RunningServer();

    private static final class ServerLogger extends Logger {
        ServerLogger() {
            super("Minecraft", null);
        }

        public void log(Level level, String message) {
            log(level, message, null);
        }

        public void log(Level level, String message, Throwable thrown) {
            if (isLoggable(level)) {
                Log.write(level, null, message, thrown);
            }
        }
    }

    public static JavaPlugin plugin;
    /** Stays valid until the plugin is unloaded. */
    public static int context;

    private final Logger logger = new ServerLogger();

    private RunningServer() {}

    /** The server's handle for this call. */
    public static int handle() {
        Scope scope = Scope.current();
        if (scope.server == 0) {
            scope.server = Context.getServer(context);
        }
        return scope.server;
    }

    public String getName() {
        return "Blazekin - Paper-compatible";
    }

    public String getVersion() {
        String version = wit.server.Server.getMinecraftVersion(handle());
        return version + "-blazekin (MC: " + version + ")";
    }

    public String getMinecraftVersion() {
        return wit.server.Server.getMinecraftVersion(handle());
    }

    public Collection<? extends Player> getOnlinePlayers() {
        List<Player> players = new ArrayList<>();
        for (int player : wit.server.Server.getAllPlayers(handle())) {
            players.add(OnlinePlayer.of(player));
        }
        return Collections.unmodifiableList(players);
    }

    public Player getPlayerExact(String name) {
        for (Player player : getOnlinePlayers()) {
            if (player.getName().equalsIgnoreCase(name)) {
                return player;
            }
        }
        return null;
    }

    public Player getPlayer(String name) {
        Player found = getPlayerExact(name);
        if (found != null) {
            return found;
        }
        String start = name.toLowerCase(Locale.ENGLISH);
        int least = Integer.MAX_VALUE;
        for (Player player : getOnlinePlayers()) {
            if (player.getName().toLowerCase(Locale.ENGLISH).startsWith(start)) {
                int more = Math.abs(player.getName().length() - start.length());
                if (more < least) {
                    found = player;
                    least = more;
                }
            }
        }
        return found;
    }

    public int getPort() {
        return wit.server.Server.getPort(handle());
    }

    public boolean getOnlineMode() {
        return wit.server.Server.isOnlineMode(handle());
    }

    public int broadcastMessage(String message) {
        int count = 1;
        getConsoleSender().sendMessage(message);
        for (Player player : getOnlinePlayers()) {
            player.sendMessage(message);
            count++;
        }
        return count;
    }

    public PluginCommand getPluginCommand(String name) {
        return Commands.find(name);
    }

    public boolean isPrimaryThread() {
        return true;
    }

    public World getWorld(UUID id) {
        for (World world : getWorlds()) {
            if (world.getUID().equals(id)) {
                return world;
            }
        }
        return null;
    }

    public int getMaxPlayers() {
        return wit.server.Server.getMaxPlayers(handle());
    }

    public PluginManager getPluginManager() {
        return Events.INSTANCE;
    }

    public BukkitScheduler getScheduler() {
        return Tasks.INSTANCE;
    }

    public ConsoleCommandSender getConsoleSender() {
        return Console.INSTANCE;
    }

    public List<World> getWorlds() {
        List<World> worlds = new ArrayList<>();
        for (int world : wit.server.Server.getAllWorlds(handle())) {
            worlds.add(LoadedWorld.of(world));
        }
        return worlds;
    }

    public World getWorld(String name) {
        for (World world : getWorlds()) {
            if (world.getName().equalsIgnoreCase(name)) {
                return world;
            }
        }
        return null;
    }

    public Player getPlayer(UUID id) {
        int player = wit.server.Server.getPlayerByUuid(handle(), OnlinePlayer.id(id));
        return player == 0 ? null : OnlinePlayer.of(player);
    }

    public Logger getLogger() {
        return logger;
    }

    public String toString() {
        return "CraftServer{serverName=" + getName() + ",serverVersion=" + getVersion() + "}";
    }
}
