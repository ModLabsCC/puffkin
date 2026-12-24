package org.bukkit.event.block;

import org.bukkit.block.Block;
import org.bukkit.entity.Player;
import org.bukkit.event.Cancellable;

public class BlockPlaceEvent extends BlockEvent implements Cancellable {
    private final Player player;
    private boolean isCancelled;

    /** For the server; plugins cannot make one, as they would need an item. */
    BlockPlaceEvent(Block block, Player player) {
        super(block);
        this.player = player;
    }

    public static BlockPlaceEvent make(Block block, Player player) {
        return new BlockPlaceEvent(block, player);
    }

    public Player getPlayer() {
        return player;
    }

    public Block getBlockPlaced() {
        return getBlock();
    }

    public boolean isCancelled() {
        return isCancelled;
    }

    public void setCancelled(boolean cancel) {
        isCancelled = cancel;
    }
}
