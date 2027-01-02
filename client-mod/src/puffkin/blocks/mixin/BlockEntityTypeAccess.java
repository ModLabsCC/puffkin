package puffkin.blocks.mixin;

import java.util.Set;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.entity.BlockEntityType;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Mutable;
import org.spongepowered.asm.mixin.gen.Accessor;

@Mixin(BlockEntityType.class)
public interface BlockEntityTypeAccess {
    @Accessor("validBlocks")
    Set<Block> puffkin$validBlocks();

    @Mutable
    @Accessor("validBlocks")
    void puffkin$setValidBlocks(Set<Block> blocks);
}
