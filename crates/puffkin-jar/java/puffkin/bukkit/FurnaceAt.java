package puffkin.bukkit;

import org.bukkit.block.BlastFurnace;
import org.bukkit.block.Furnace;
import org.bukkit.block.Smoker;
import wit.blockEntity.BlastingFurnaceBlockEntity;
import wit.blockEntity.BlockEntityType;
import wit.blockEntity.FurnaceBlockEntity;
import wit.blockEntity.SmokerBlockEntity;

class FurnaceAt extends StateAt implements Furnace {
    /** The server counts in numbers without a sign of this size. */
    private static final int LONGEST = 0xffff;

    static final class Blast extends FurnaceAt implements BlastFurnace {
        Blast(BlockAt block) {
            super(block);
        }
    }

    static final class Smoking extends FurnaceAt implements Smoker {
        Smoking(BlockAt block) {
            super(block);
        }
    }

    private int burnTime, cookTime, cookTimeTotal;

    FurnaceAt(BlockAt block) {
        super(block);
        BlockEntityType entity = isPlaced ? block.entity() : null;
        if (entity == null) {
            return;
        }
        switch (entity.tag) {
            case BlockEntityType.FURNACEBLOCKENTITY -> {
                int furnace = entity.furnaceBlockEntity;
                burnTime = FurnaceBlockEntity.getLitTimeRemaining(furnace);
                cookTime = FurnaceBlockEntity.getCookingTimeSpent(furnace);
                cookTimeTotal = FurnaceBlockEntity.getCookingTotalTime(furnace);
            }
            case BlockEntityType.BLASTINGFURNACEBLOCKENTITY -> {
                int furnace = entity.blastingFurnaceBlockEntity;
                burnTime = BlastingFurnaceBlockEntity.getLitTimeRemaining(furnace);
                cookTime = BlastingFurnaceBlockEntity.getCookingTimeSpent(furnace);
                cookTimeTotal = BlastingFurnaceBlockEntity.getCookingTotalTime(furnace);
            }
            case BlockEntityType.SMOKERBLOCKENTITY -> {
                int furnace = entity.smokerBlockEntity;
                burnTime = SmokerBlockEntity.getLitTimeRemaining(furnace);
                cookTime = SmokerBlockEntity.getCookingTimeSpent(furnace);
                cookTimeTotal = SmokerBlockEntity.getCookingTotalTime(furnace);
            }
            default -> {}
        }
    }

    void write() {
        BlockEntityType entity = block.entity();
        if (entity == null) {
            return;
        }
        switch (entity.tag) {
            case BlockEntityType.FURNACEBLOCKENTITY -> {
                int furnace = entity.furnaceBlockEntity;
                FurnaceBlockEntity.setCookingTotalTime(furnace, ticks(cookTimeTotal));
                FurnaceBlockEntity.setCookingTimeSpent(furnace, ticks(cookTime));
                FurnaceBlockEntity.setLitTimeRemaining(furnace, ticks(burnTime));
            }
            case BlockEntityType.BLASTINGFURNACEBLOCKENTITY -> {
                int furnace = entity.blastingFurnaceBlockEntity;
                BlastingFurnaceBlockEntity.setCookingTotalTime(furnace, ticks(cookTimeTotal));
                BlastingFurnaceBlockEntity.setCookingTimeSpent(furnace, ticks(cookTime));
                BlastingFurnaceBlockEntity.setLitTimeRemaining(furnace, ticks(burnTime));
            }
            case BlockEntityType.SMOKERBLOCKENTITY -> {
                int furnace = entity.smokerBlockEntity;
                SmokerBlockEntity.setCookingTotalTime(furnace, ticks(cookTimeTotal));
                SmokerBlockEntity.setCookingTimeSpent(furnace, ticks(cookTime));
                SmokerBlockEntity.setLitTimeRemaining(furnace, ticks(burnTime));
            }
            default -> {}
        }
    }

    private static int ticks(int time) {
        return Math.max(0, Math.min(time, LONGEST));
    }

    public short getBurnTime() {
        return (short) burnTime;
    }

    public void setBurnTime(short burnTime) {
        this.burnTime = burnTime;
    }

    public short getCookTime() {
        return (short) cookTime;
    }

    public void setCookTime(short cookTime) {
        this.cookTime = cookTime;
    }

    public int getCookTimeTotal() {
        return cookTimeTotal;
    }

    public void setCookTimeTotal(int cookTimeTotal) {
        this.cookTimeTotal = cookTimeTotal;
    }
}
