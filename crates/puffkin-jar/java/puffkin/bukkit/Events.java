package puffkin.bukkit;

import java.util.ArrayList;
import java.util.List;
import java.util.logging.Level;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.plugin.IllegalPluginAccessException;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginManager;
import org.bukkit.plugin.java.JavaPlugin;
import puffkin.PluginCode;
import puffkin.event.Bridge;
import wit.context.Context;

/** Brings the server's events to the plugin's listeners. */
public final class Events implements PluginManager {
    public static final Events INSTANCE = new Events();

    /** All handlers of one event with one of the server's priorities; it knows it by its place. */
    private static final class Group {
        final Bridge bridge;
        final int type, priority;
        /** The server has no priority for monitors, so two of Bukkit's can be in here. */
        final List<Handler> handlers = new ArrayList<>();

        Group(Bridge bridge, int priority) {
            this.bridge = bridge;
            this.type = bridge.type();
            this.priority = priority;
        }

        void add(Handler handler) {
            int place = handlers.size();
            while (place > 0 && handlers.get(place - 1).priority > handler.priority) {
                place--;
            }
            handlers.add(place, handler);
        }
    }

    private record Handler(int number, int priority, Listener listener) {}

    private final List<Group> groups = new ArrayList<>();

    private Events() {}

    public void registerEvents(Listener listener, Plugin plugin) {
        if (!plugin.isEnabled()) {
            throw new IllegalPluginAccessException(
                "Plugin attempted to register " + listener + " while not enabled");
        }
        for (int number : PluginCode.handlers(listener)) {
            int priority = PluginCode.priority(number);
            group(PluginCode.bridge(number), serverPriority(priority))
                .add(new Handler(number, priority, listener));
        }
    }

    public void disablePlugin(Plugin plugin) {
        if (!plugin.isEnabled()) {
            return;
        }
        plugin.getLogger().info("Disabling " + plugin.getDescription().getFullName());
        try {
            JavaPlugin.enable((JavaPlugin) plugin, false);
        } catch (Throwable thrown) {
            Log.write(Level.SEVERE, null, "Error occurred while disabling "
                + plugin.getDescription().getFullName(), thrown);
        }
        Tasks.INSTANCE.cancelTasks(plugin);
        clear();
    }

    private Group group(Bridge bridge, int priority) {
        int type = bridge.type();
        for (Group group : groups) {
            if (group.type == type && group.priority == priority) {
                return group;
            }
        }
        Group group = new Group(bridge, priority);
        Context.registerEvent(
            RunningServer.context, groups.size(), type, priority, true);
        groups.add(group);
        return group;
    }

    private static int serverPriority(int priority) {
        return switch (EventPriority.values()[priority]) {
            case LOWEST -> wit.event.EventPriority.lowest();
            case LOW -> wit.event.EventPriority.low();
            case NORMAL -> wit.event.EventPriority.normal();
            case HIGH -> wit.event.EventPriority.high();
            case HIGHEST, MONITOR -> wit.event.EventPriority.highest();
        };
    }

    public void handle(int place, int event) {
        Group group = groups.get(place);
        if (group.handlers.isEmpty()) {
            return;
        }
        Event made = group.bridge.read(event);
        if (made == null) {
            return;
        }
        for (Handler handler : group.handlers.toArray(new Handler[0])) {
            if (made instanceof Cancellable cancellable && cancellable.isCancelled()
                && PluginCode.ignoresCancelled(handler.number)) {
                continue;
            }
            try {
                PluginCode.handle(handler.number, handler.listener, made);
            } catch (Throwable thrown) {
                Log.write(Level.SEVERE, null, "Could not pass event " + made.getEventName()
                    + " to " + RunningServer.plugin.getDescription().getFullName(), thrown);
            }
        }
        if (!group.bridge.write(event, made)) {
            Log.write(Level.WARNING, null, made.getEventName() + " was over before the plugin "
                + "finished with it, because it waited too long. Its changes were ignored", null);
        }
    }

    public void clear() {
        for (Group group : groups) {
            group.handlers.clear();
        }
    }
}
