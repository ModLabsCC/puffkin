package org.bukkit.scheduler;

import java.util.function.Consumer;
import org.bukkit.plugin.Plugin;

public interface BukkitScheduler {
    int scheduleSyncDelayedTask(Plugin plugin, Runnable task, long delay);

    int scheduleSyncDelayedTask(Plugin plugin, Runnable task);

    int scheduleSyncRepeatingTask(Plugin plugin, Runnable task, long delay, long period);

    void cancelTask(int id);

    void cancelTasks(Plugin plugin);

    BukkitTask runTask(Plugin plugin, Runnable task);

    void runTask(Plugin plugin, Consumer<? super BukkitTask> task);

    BukkitTask runTaskLater(Plugin plugin, Runnable task, long delay);

    void runTaskLater(Plugin plugin, Consumer<? super BukkitTask> task, long delay);

    BukkitTask runTaskTimer(Plugin plugin, Runnable task, long delay, long period);

    void runTaskTimer(Plugin plugin, Consumer<? super BukkitTask> task, long delay, long period);
}
