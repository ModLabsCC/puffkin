package puffkin.bukkit;

import java.util.HashMap;
import java.util.Map;
import java.util.UUID;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.entity.Player;
import org.bukkit.plugin.Plugin;
import puffkin.Scope;
import wit.common.Position;
import wit.player.BedrockDisconnectReason;
import wit.player.BedrockKickOptions;
import wit.player.JavaKickOptions;
import wit.player.SocketTeardownPolicy;
import wit.text.TextComponent;
import wit.uuid.Uuid;

public final class OnlinePlayer implements Player {
    private static final Map<UUID, OnlinePlayer> PLAYERS = new HashMap<>();

    private final UUID id;
    private final String name;
    private LoadedWorld world;
    private Location last;
    private Scope scope;
    private int handle;

    private OnlinePlayer(UUID id, String name) {
        this.id = id;
        this.name = name;
    }

    /** The one object for the player a handle is for. */
    public static OnlinePlayer of(int handle) {
        if (handle == 0) {
            return null;
        }
        Uuid uuid = wit.player.Player.getId(handle);
        UUID id = new UUID(uuid.high, uuid.low);
        OnlinePlayer player = PLAYERS.get(id);
        if (player == null) {
            player = new OnlinePlayer(id, wit.player.Player.getName(handle));
            PLAYERS.put(id, player);
        }
        player.scope = Scope.current();
        player.handle = handle;
        return player;
    }

    static Uuid id(UUID id) {
        Uuid uuid = new Uuid();
        uuid.high = id.getMostSignificantBits();
        uuid.low = id.getLeastSignificantBits();
        return uuid;
    }

    /** The player's handle for this call, 0 when the player has left. */
    private int handle() {
        if (scope != Scope.current()) {
            handle = wit.server.Server.getPlayerByUuid(RunningServer.handle(), id(id));
            scope = Scope.current();
        }
        return handle;
    }

    /** The online player an entity's number is for. */
    public static OnlinePlayer byNumber(int number) {
        for (int player : wit.server.Server.getAllPlayers(RunningServer.handle())) {
            if (wit.world.Entity.getId(wit.player.Player.asEntity(player)) == number) {
                return of(player);
            }
        }
        return null;
    }

    /** One more handle, for the server to keep. */
    public int again() {
        return wit.server.Server.getPlayerByUuid(RunningServer.handle(), id(id));
    }

    /** The handle for something that needs the player on the server. */
    private int online() {
        int player = handle();
        if (player == 0) {
            throw new IllegalStateException(name + " is not online");
        }
        return player;
    }

    /** A player who left keeps the object others may hold, and gets a new one on return. */
    static void left(UUID id) {
        PLAYERS.remove(id);
    }

    public String getName() {
        return name;
    }

    public UUID getUniqueId() {
        return id;
    }

    public boolean isOnline() {
        return handle() != 0;
    }

    public World getWorld() {
        int player = handle();
        if (player != 0) {
            world = LoadedWorld.of(wit.player.Player.getWorld(player));
        }
        return world;
    }

    public void sendMessage(String message) {
        int player = handle();
        if (player != 0 && message != null) {
            wit.player.Player.sendSystemMessage(
                player, TextComponent.fromLegacyString(message), false);
        }
    }

    public void sendMessage(String... messages) {
        for (String message : messages) {
            sendMessage(message);
        }
    }

    public boolean hasPermission(String name) {
        int player = handle();
        if (player == 0) {
            return false;
        }
        Boolean set = wit.player.Player.hasPermissionSet(player, name);
        // Operators have what nobody has decided about
        return set != null ? set : wit.player.Player.hasPermission(player, name) || isOp();
    }

    public boolean isOp() {
        return wit.server.OpManager.isOp(
            wit.server.Server.getOpManager(RunningServer.handle()), id(id));
    }

    public Location getLocation() {
        int player = handle();
        if (player != 0) {
            Position at = wit.player.Player.getPosition(player);
            last = new Location(getWorld(), at._0, at._1, at._2, wit.player.Player.getYaw(player),
                wit.player.Player.getPitch(player));
        }
        return last == null ? null : last.clone();
    }

    public boolean teleport(Location location) {
        if (location == null) {
            throw new IllegalArgumentException("location cannot be null");
        }
        if (location.getWorld() == null) {
            throw new IllegalArgumentException("location.world cannot be null");
        }
        int player = handle();
        if (player == 0 || getHealth() <= 0) {
            return false;
        }
        Position to = new Position();
        to._0 = location.getX();
        to._1 = location.getY();
        to._2 = location.getZ();
        wit.player.Player.teleport(player, to, location.getYaw(), location.getPitch(),
            ((LoadedWorld) location.getWorld()).again());
        return true;
    }

    public int getEntityId() {
        return wit.world.Entity.getId(wit.player.Player.asEntity(online()));
    }

    public double getHealth() {
        return Math.min(Math.max(0, wit.player.Player.getHealth(online())),
            wit.player.Player.getMaxHealth(online()));
    }

    public void setHealth(double health) {
        double most = wit.player.Player.getMaxHealth(online());
        // Also catches what is no number
        if (!((float) health >= 0 && health <= most)) {
            throw new IllegalArgumentException(
                "Health value (" + health + ") must be between 0 and " + most);
        }
        if (health == 0) {
            wit.player.Player.kill(online());
        } else {
            wit.player.Player.setHealth(online(), (float) health);
        }
    }

    public int getFoodLevel() {
        return wit.player.Player.getFoodLevel(online());
    }

    public void setFoodLevel(int level) {
        wit.player.Player.setFoodLevel(online(), Math.min(Math.max(level, 0), 20));
    }

    public GameMode getGameMode() {
        int mode = wit.player.Player.getGamemode(online());
        return mode == wit.common.GameMode.creative() ? GameMode.CREATIVE
            : mode == wit.common.GameMode.adventure() ? GameMode.ADVENTURE
            : mode == wit.common.GameMode.spectator() ? GameMode.SPECTATOR : GameMode.SURVIVAL;
    }

    public void setGameMode(GameMode mode) {
        if (mode == null) {
            throw new IllegalArgumentException("GameMode cannot be null");
        }
        wit.player.Player.setGamemode(online(), switch (mode) {
            case CREATIVE -> wit.common.GameMode.creative();
            case SURVIVAL -> wit.common.GameMode.survival();
            case ADVENTURE -> wit.common.GameMode.adventure();
            case SPECTATOR -> wit.common.GameMode.spectator();
        });
    }

    public void chat(String message) {
        wit.player.Player.chat(online(), message);
    }

    public boolean performCommand(String command) {
        return wit.player.Player.performCommand(online(), command);
    }

    public void kickPlayer(String message) {
        int player = handle();
        if (player == 0) {
            return;
        }
        String text = message == null ? "" : message;
        int java = wit.player.Player.asJava(player);
        if (java != 0) {
            JavaKickOptions options = new JavaKickOptions();
            options.reason = TextComponent.fromLegacyString(text);
            options.logToConsole = false;
            options.teardownPolicy = SocketTeardownPolicy.graceful();
            wit.player.JavaPlayer.kick(java, options);
        } else {
            BedrockKickOptions options = new BedrockKickOptions();
            options.reason = BedrockDisconnectReason.kicked();
            options.message = text;
            options.teardownPolicy = SocketTeardownPolicy.graceful();
            wit.player.BedrockPlayer.kick(wit.player.Player.asBedrock(player), options);
        }
    }

    public boolean isSneaking() {
        return wit.player.Player.isSneaking(online());
    }

    public void setSneaking(boolean sneak) {
        wit.player.Player.setSneaking(online(), sneak);
    }

    public boolean isSprinting() {
        return wit.player.Player.isSprinting(online());
    }

    public int getLevel() {
        return wit.player.Player.getExperienceLevel(online());
    }

    public void setLevel(int level) {
        if (level < 0) {
            throw new IllegalArgumentException(
                "Experience level must not be negative (" + level + ")");
        }
        wit.player.Player.setExperienceLevel(online(), level);
    }

    public boolean getAllowFlight() {
        return wit.player.Player.getAbilities(online()).allowFlying;
    }

    public void setAllowFlight(boolean flight) {
        if (isFlying() && !flight) {
            wit.player.Player.setFlying(online(), false);
        }
        wit.player.Player.setAllowFlight(online(), flight);
    }

    public boolean isFlying() {
        return wit.player.Player.isFlying(online());
    }

    public void setFlying(boolean value) {
        if (!getAllowFlight() && value) {
            throw new IllegalArgumentException(
                "Player is not allowed to fly (check #getAllowFlight())");
        }
        wit.player.Player.setFlying(online(), value);
    }

    public void hidePlayer(Plugin plugin, Player player) {
        if (plugin == null || player == null) {
            throw new IllegalArgumentException("hidden player cannot be null");
        }
        int other = ((OnlinePlayer) player).again();
        if (player != this && other != 0) {
            wit.player.Player.hidePlayer(online(), other);
        }
    }

    public void showPlayer(Plugin plugin, Player player) {
        if (plugin == null || player == null) {
            throw new IllegalArgumentException("shown player cannot be null");
        }
        int other = ((OnlinePlayer) player).again();
        if (player != this && other != 0) {
            wit.player.Player.showPlayer(online(), other);
        }
    }

    public boolean canSee(Player player) {
        int other = ((OnlinePlayer) player).again();
        return other == 0 || wit.player.Player.canSee(online(), other);
    }

    public int getPing() {
        return wit.player.Player.getPing(online());
    }

    public void sendTitle(String title, String subtitle, int fadeIn, int stay, int fadeOut) {
        int player = online();
        wit.player.Player.sendTitleAnimation(player, fadeIn, stay, fadeOut);
        // The client shows both with the title, so it goes last
        if (subtitle != null) {
            wit.player.Player.showSubtitle(player, TextComponent.fromLegacyString(subtitle));
        }
        if (title != null) {
            wit.player.Player.showTitle(player, TextComponent.fromLegacyString(title));
        }
    }

    public Server getServer() {
        return RunningServer.INSTANCE;
    }

    public int hashCode() {
        return id.hashCode();
    }

    public boolean equals(Object other) {
        return other instanceof OnlinePlayer player && player.id.equals(id);
    }

    public String toString() {
        return "CraftPlayer{name=" + name + '}';
    }
}
