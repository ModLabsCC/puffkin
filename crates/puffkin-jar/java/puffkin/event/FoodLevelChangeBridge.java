package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import puffkin.bukkit.OnlinePlayer;
import wit.event.EventType;

public final class FoodLevelChangeBridge extends Bridge {
    public int type() {
        return EventType.foodLevelChange();
    }

    public Event read(int event) {
        wit.event.FoodLevelChangeEvent data = wit.event.Event.getFoodLevelChange(event);
        FoodLevelChangeEvent made =
            new FoodLevelChangeEvent(OnlinePlayer.byNumber(data.entityId), data.foodLevel);
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        FoodLevelChangeEvent made = (FoodLevelChangeEvent) changed;
        wit.event.FoodLevelChangeEvent data = wit.event.Event.getFoodLevelChange(event);
        if (data == null) {
            return false;
        }
        data.foodLevel = made.getFoodLevel();
        data.cancelled = made.isCancelled();
        return wit.event.Event.setFoodLevelChange(event, data);
    }
}
