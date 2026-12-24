package org.bukkit.event.block;

import org.bukkit.block.Block;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;

public class BlockBreakEvent extends BlockExpEvent implements Cancellable {
    private final Player player;
    private boolean dropsItems = true, isCancelled;

    public BlockBreakEvent(Block block, Player player) {
        super(block, 0);
        this.player = player;
    }

    public Player getPlayer() {
        return player;
    }

    public boolean isDropItems() {
        return dropsItems;
    }

    public void setDropItems(boolean dropsItems) {
        this.dropsItems = dropsItems;
    }

    public boolean isCancelled() {
        return isCancelled;
    }

    public void setCancelled(boolean cancel) {
        isCancelled = cancel;
    }
}
