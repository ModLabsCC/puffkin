package org.bukkit.block;

public interface Furnace extends BlockState {
    short getBurnTime();

    void setBurnTime(short burnTime);

    short getCookTime();

    void setCookTime(short cookTime);

    int getCookTimeTotal();

    void setCookTimeTotal(int cookTimeTotal);
}
