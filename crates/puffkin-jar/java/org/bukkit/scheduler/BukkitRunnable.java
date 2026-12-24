package org.bukkit.scheduler;

import org.bukkit.plugin.Plugin;
import puffkin.bukkit.Tasks;

public abstract class BukkitRunnable implements Runnable {
    private BukkitTask task;

    public boolean isCancelled() {
        checkScheduled();
        return task.isCancelled();
    }

    public void cancel() {
        checkScheduled();
        task.cancel();
    }

    public BukkitTask runTask(Plugin plugin) {
        checkNotYetScheduled();
        return task = Tasks.INSTANCE.runTask(plugin, (Runnable) this);
    }

    public BukkitTask runTaskLater(Plugin plugin, long delay) {
        checkNotYetScheduled();
        return task = Tasks.INSTANCE.runTaskLater(plugin, (Runnable) this, delay);
    }

    public BukkitTask runTaskTimer(Plugin plugin, long delay, long period) {
        checkNotYetScheduled();
        return task = Tasks.INSTANCE.runTaskTimer(plugin, (Runnable) this, delay, period);
    }

    public int getTaskId() {
        checkScheduled();
        return task.getTaskId();
    }

    private void checkScheduled() {
        if (task == null) {
            throw new IllegalStateException("Not scheduled yet");
        }
    }

    private void checkNotYetScheduled() {
        if (task != null) {
            throw new IllegalStateException("Already scheduled as " + task.getTaskId());
        }
    }
}
