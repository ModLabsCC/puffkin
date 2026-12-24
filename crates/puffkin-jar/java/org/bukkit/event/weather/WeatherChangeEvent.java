package org.bukkit.event.weather;

import org.bukkit.World;
import org.bukkit.event.Cancellable;

public class WeatherChangeEvent extends WeatherEvent implements Cancellable {
    private final boolean isRaining;
    private boolean isCancelled;

    public WeatherChangeEvent(World world, boolean isRaining) {
        super(world);
        this.isRaining = isRaining;
    }

    public boolean toWeatherState() {
        return isRaining;
    }

    public boolean isCancelled() {
        return isCancelled;
    }

    public void setCancelled(boolean cancel) {
        isCancelled = cancel;
    }
}
