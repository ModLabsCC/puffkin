package org.bukkit.event.inventory;

import org.bukkit.block.Block;
import org.bukkit.event.Cancellable;
import org.bukkit.event.block.BlockEvent;

public class FurnaceSmeltEvent extends BlockEvent implements Cancellable {
    private boolean isCancelled;

    /** For the server; plugins cannot make one, as they would need items. */
    FurnaceSmeltEvent(Block furnace) {
        super(furnace);
    }

    public static FurnaceSmeltEvent puffkin$make(Block furnace) {
        return new FurnaceSmeltEvent(furnace);
    }

    public boolean isCancelled() {
        return isCancelled;
    }

    public void setCancelled(boolean cancel) {
        isCancelled = cancel;
    }
}
