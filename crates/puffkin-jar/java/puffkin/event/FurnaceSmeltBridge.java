package puffkin.event;

import org.bukkit.event.Event;
import org.bukkit.event.inventory.FurnaceSmeltEvent;
import puffkin.bukkit.BlockAt;
import wit.event.EventType;

public final class FurnaceSmeltBridge extends Bridge {
    public int type() {
        return EventType.furnaceSmelt();
    }

    public Event read(int event) {
        wit.event.FurnaceSmeltEvent data = wit.event.Event.getFurnaceSmelt(event);
        FurnaceSmeltEvent made =
            FurnaceSmeltEvent.puffkin$make(BlockAt.ofContainer(event, data.blockPos));
        made.setCancelled(data.cancelled);
        return made;
    }

    public boolean write(int event, Event changed) {
        FurnaceSmeltEvent made = (FurnaceSmeltEvent) changed;
        wit.event.FurnaceSmeltEvent data = wit.event.Event.getFurnaceSmelt(event);
        if (data == null) {
            return false;
        }
        data.cancelled = made.isCancelled();
        return wit.event.Event.setFurnaceSmelt(event, data);
    }
}
