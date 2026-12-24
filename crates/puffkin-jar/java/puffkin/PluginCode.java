package puffkin;

import org.bukkit.event.Event;
import org.bukkit.event.Listener;
import org.bukkit.plugin.java.JavaPlugin;
import puffkin.event.Bridge;

/** What the converter knows about the plugin and Java would ask reflection for. */
public final class PluginCode {
    private PluginCode() {}

    /** Its description as texts, in the order {@link puffkin.bukkit.Description} reads them. */
    public static native String description();

    public static native JavaPlugin create();

    /** The numbers of the methods of a listener that handle events. */
    public static native int[] handlers(Listener listener);

    /** The place of a handler's priority in EventPriority. */
    public static native int priority(int handler);

    public static native boolean ignoresCancelled(int handler);

    /** What gives a handler its events. */
    public static native Bridge bridge(int handler);

    public static native void handle(int handler, Listener listener, Event event);
}
