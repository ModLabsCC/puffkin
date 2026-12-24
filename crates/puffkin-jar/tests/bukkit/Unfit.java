import java.io.File;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.generator.ChunkGenerator;
import org.bukkit.plugin.java.JavaPlugin;

/** Plugins that need Java, each for another reason. */
public class Unfit {
    public static class Threads extends JavaPlugin {
        @Override public void onEnable() {
            new Thread(() -> getLogger().info("elsewhere")).start();
        }
    }

    public static class Reflection extends JavaPlugin {
        @Override public void onEnable() {
            try {
                Class.forName("org.bukkit.Bukkit").getMethod("getServer").invoke(null);
            } catch (ReflectiveOperationException e) {
                throw new IllegalStateException(e);
            }
        }
    }

    public static class Files extends JavaPlugin {
        @Override public void onEnable() {
            getLogger().info("there " + new File("server.properties").exists());
        }
    }

    public static class Events extends JavaPlugin implements Listener {
        @Override public void onEnable() {
            getServer().getPluginManager().registerEvents(this, this);
        }

        @EventHandler public void move(PlayerMoveEvent event) {}
    }

    /** Nothing here is called by the plugin, but the server would. */
    public static class Generator extends JavaPlugin {
        @Override public ChunkGenerator getDefaultWorldGenerator(String world, String id) {
            return null;
        }
    }
}
