package puffkin.blocks.mixin;

import net.minecraft.world.level.block.Block;
import org.jspecify.annotations.Nullable;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Unique;
import puffkin.blocks.AddedBlock;

@Mixin(Block.class)
abstract class BlockMixin implements AddedBlock.Holder {
    @Unique private volatile @Nullable AddedBlock puffkin$added;

    @Override
    public @Nullable AddedBlock puffkin$added() {
        return puffkin$added;
    }

    @Override
    public void puffkin$setAdded(AddedBlock added) {
        puffkin$added = added;
    }
}
