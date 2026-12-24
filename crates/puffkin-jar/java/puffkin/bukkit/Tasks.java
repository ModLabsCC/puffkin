package puffkin.bukkit;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;
import java.util.logging.Level;
import org.bukkit.plugin.IllegalPluginAccessException;
import org.bukkit.plugin.Plugin;
import org.bukkit.scheduler.BukkitScheduler;
import org.bukkit.scheduler.BukkitTask;
import wit.Scheduler;

/**
 * Runs all tasks from one task of the server, which runs each tick while there are any. The
 * server's own tasks have no order within a tick, and Bukkit's do.
 */
public final class Tasks implements BukkitScheduler {
    public static final Tasks INSTANCE = new Tasks();

    private static final class Task implements BukkitTask {
        final int id;
        final Plugin plugin;
        final Object work;
        /** Below 1 for a task that runs once. */
        final long period;
        long next;
        boolean isCancelled;

        Task(int id, Plugin plugin, Object work, long period) {
            this.id = id;
            this.plugin = plugin;
            this.work = work;
            this.period = period;
        }

        public int getTaskId() {
            return id;
        }

        public Plugin getOwner() {
            return plugin;
        }

        public boolean isSync() {
            return true;
        }

        public boolean isCancelled() {
            return isCancelled;
        }

        public void cancel() {
            INSTANCE.cancelTask(id);
        }
    }

    private final Map<Integer, Task> tasks = new HashMap<>();
    /** The one to run next is the last. */
    private final List<Task> pending = new ArrayList<>();
    /** Bukkit's first task has the number 2. */
    private int last = 1;
    private long tick;
    /** Tells a late run of an earlier heartbeat from the current one. */
    private int heartbeat;
    private int serverId;
    private boolean isBeating;

    private Tasks() {}

    private Task add(Plugin plugin, Object work, long delay, long period) {
        if (plugin == null) {
            throw new IllegalArgumentException("Plugin cannot be null");
        }
        if (work == null) {
            throw new IllegalArgumentException("Task cannot be null");
        }
        if (!plugin.isEnabled()) {
            throw new IllegalPluginAccessException(
                "Plugin attempted to register task while disabled");
        }
        return start(plugin, work, delay, period);
    }

    private Task start(Plugin plugin, Object work, long delay, long period) {
        Task task = new Task(++last, plugin, work, period == 0 ? 1 : period);
        tasks.put(task.id, task);
        queue(task, tick + Math.max(delay, 0));
        if (!isBeating) {
            isBeating = true;
            serverId = Scheduler.scheduleRepeatingTask(++heartbeat, 1, 1);
        }
        return task;
    }

    private void queue(Task task, long next) {
        task.next = next;
        int place = pending.size();
        while (place > 0 && isBefore(pending.get(place - 1), task)) {
            place--;
        }
        pending.add(place, task);
    }

    private static boolean isBefore(Task task, Task other) {
        return task.next == other.next ? task.id < other.id : task.next < other.next;
    }

    /** Does something of the server's own in the next tick. */
    void soon(Runnable work) {
        start(RunningServer.plugin, work, 1, -1);
    }

    public void beat(int number) {
        if (!isBeating || number != heartbeat) {
            return;
        }
        tick++;
        List<Task> repeated = new ArrayList<>();
        while (!pending.isEmpty() && pending.get(pending.size() - 1).next <= tick) {
            Task task = pending.remove(pending.size() - 1);
            run(task);
            if (task.period > 0 && !task.isCancelled) {
                repeated.add(task);
            } else {
                tasks.remove(task.id);
            }
        }
        for (Task task : repeated) {
            if (!task.isCancelled) {
                queue(task, tick + task.period);
            }
        }
        rest();
    }

    private void rest() {
        if (isBeating && tasks.isEmpty()) {
            isBeating = false;
            Scheduler.cancelTask(serverId);
        }
    }

    @SuppressWarnings("unchecked")
    private static void run(Task task) {
        try {
            if (task.work instanceof Runnable work) {
                work.run();
            } else {
                ((Consumer<BukkitTask>) task.work).accept(task);
            }
        } catch (Throwable thrown) {
            task.plugin.getLogger().log(Level.WARNING, "Task #" + task.id + " for "
                + task.plugin.getDescription().getFullName() + " generated an exception", thrown);
        }
    }

    public void cancelTask(int id) {
        Task task = tasks.remove(id);
        if (task != null) {
            task.isCancelled = true;
            pending.remove(task);
            rest();
        }
    }

    public void cancelTasks(Plugin plugin) {
        List<Integer> ids = new ArrayList<>(tasks.keySet());
        for (int id : ids) {
            cancelTask(id);
        }
    }

    public int scheduleSyncDelayedTask(Plugin plugin, Runnable task, long delay) {
        return add(plugin, task, delay, -1).id;
    }

    public int scheduleSyncDelayedTask(Plugin plugin, Runnable task) {
        return add(plugin, task, 0, -1).id;
    }

    public int scheduleSyncRepeatingTask(Plugin plugin, Runnable task, long delay, long period) {
        return add(plugin, task, delay, period).id;
    }

    public BukkitTask runTask(Plugin plugin, Runnable task) {
        return add(plugin, task, 0, -1);
    }

    public void runTask(Plugin plugin, Consumer<? super BukkitTask> task) {
        add(plugin, task, 0, -1);
    }

    public BukkitTask runTaskLater(Plugin plugin, Runnable task, long delay) {
        return add(plugin, task, delay, -1);
    }

    public void runTaskLater(Plugin plugin, Consumer<? super BukkitTask> task, long delay) {
        add(plugin, task, delay, -1);
    }

    public BukkitTask runTaskTimer(Plugin plugin, Runnable task, long delay, long period) {
        return add(plugin, task, delay, period);
    }

    public void runTaskTimer(
        Plugin plugin, Consumer<? super BukkitTask> task, long delay, long period) {
        add(plugin, task, delay, period);
    }
}
