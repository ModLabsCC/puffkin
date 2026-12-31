package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.inventory.FurnaceStartSmeltEvent;
import puffkin.bukkit.BlockAt;
import wit.event.EventType;

public final class FurnaceStartSmeltBridge extends Bridge {
    public int type() {
        return EventType.furnaceStartSmelt();
    }

    public Event read(int event) {
        wit.event.FurnaceStartSmeltEvent data = wit.event.Event.getFurnaceStartSmelt(event);
        FurnaceStartSmeltEvent made = FurnaceStartSmeltEvent.puffkin$make(
            BlockAt.ofContainer(event, data.blockPos), data.cookingTime);
        return made;
    }

    public boolean write(int event, Event changed) {
        FurnaceStartSmeltEvent made = (FurnaceStartSmeltEvent) changed;
        wit.event.FurnaceStartSmeltEvent data = wit.event.Event.getFurnaceStartSmelt(event);
        if (data == null) {
            return false;
        }
        data.cookingTime = Math.max(0, made.getTotalCookTime());
        return wit.event.Event.setFurnaceStartSmelt(event, data);
    }
}
