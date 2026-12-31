import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.block.Furnace;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.bukkit.event.inventory.FurnaceBurnEvent;
import org.bukkit.event.inventory.FurnaceSmeltEvent;
import org.bukkit.event.inventory.FurnaceStartSmeltEvent;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.player.PlayerToggleSneakEvent;
import org.bukkit.event.weather.WeatherChangeEvent;
import org.bukkit.plugin.java.JavaPlugin;

/** Handles every event the library has. */
public class Sample extends JavaPlugin implements Listener {
    private int joined;

    @Override public void onEnable() {
        getServer().getPluginManager().registerEvents(this, this);
        Bukkit.getScheduler().runTaskTimer(this, () -> getLogger().info("joined " + joined), 20, 20);
    }

    @Override public boolean onCommand(CommandSender sender, Command command, String label,
        String[] args) {
        if (sender instanceof Player player && args.length == 1) {
            player.sendMessage("Hello " + args[0]);
            player.setHealth(Double.parseDouble(args[0]));
            return true;
        }
        return false;
    }

    @EventHandler public void join(PlayerJoinEvent event) {
        event.setJoinMessage(++joined + " " + event.getPlayer().getName());
    }

    @EventHandler public void quit(PlayerQuitEvent event) {
        event.setQuitMessage(null);
    }

    @EventHandler(priority = EventPriority.HIGH, ignoreCancelled = true)
    public void chat(AsyncPlayerChatEvent event) {
        event.setMessage(event.getMessage().toUpperCase());
    }

    @EventHandler public void command(PlayerCommandPreprocessEvent event) {
        event.setCancelled(event.getMessage().startsWith("/no"));
    }

    @EventHandler public void sneak(PlayerToggleSneakEvent event) {
        event.setCancelled(event.isSneaking());
    }

    @EventHandler public void breaks(BlockBreakEvent event) {
        event.setCancelled(event.getBlock().getType() == Material.STONE);
    }

    @EventHandler public void burn(FurnaceBurnEvent event) {
        event.setBurnTime(event.getBurnTime() * 2);
    }

    @EventHandler public void start(FurnaceStartSmeltEvent event) {
        event.setTotalCookTime(event.getTotalCookTime() / 2);
        if (event.getBlock().getState() instanceof Furnace furnace) {
            furnace.setBurnTime(Short.MAX_VALUE);
            furnace.update();
        }
    }

    @EventHandler public void smelt(FurnaceSmeltEvent event) {
        event.setCancelled(event.getBlock().getY() < 0);
    }

    @EventHandler public void place(BlockPlaceEvent event) {
        event.getBlock().setType(Material.DIRT);
    }

    @EventHandler public void food(FoodLevelChangeEvent event) {
        event.setFoodLevel(20);
    }

    @EventHandler(priority = EventPriority.MONITOR) public void seen(PlayerJoinEvent event) {
        getLogger().info("seen " + event.getPlayer().getName());
    }

    @EventHandler public void weather(WeatherChangeEvent event) {
        event.setCancelled(event.toWeatherState());
    }
}
