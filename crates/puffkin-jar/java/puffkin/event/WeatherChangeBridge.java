package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.weather.WeatherChangeEvent;
import puffkin.bukkit.LoadedWorld;
import wit.event.EventType;

public final class WeatherChangeBridge extends Bridge {
    public int type() {
        return EventType.weatherChange();
    }

    public Event read(int event) {
        wit.event.WeatherChangeEvent data = wit.event.Event.getWeatherChange(event);
        WeatherChangeEvent made =
            new WeatherChangeEvent(LoadedWorld.of(data.targetWorld), data.toWeatherState);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        wit.event.WeatherChangeEvent data = wit.event.Event.getWeatherChange(event);
        if (data == null) {
            return false;
        }
        data.cancelled = ((WeatherChangeEvent) changed).isCancelled();
        return wit.event.Event.setWeatherChange(event, data);
    }
}
