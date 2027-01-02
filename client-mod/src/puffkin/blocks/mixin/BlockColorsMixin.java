package puffkin.blocks.mixin;

import java.util.List;
import net.minecraft.client.color.block.BlockColors;
import net.minecraft.client.color.block.BlockTintSource;
import net.minecraft.world.level.block.state.BlockState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import puffkin.blocks.BlockModels;

@Mixin(BlockColors.class)
abstract class BlockColorsMixin {
    @Inject(method = "getTintSources", at = @At("HEAD"), cancellable = true)
    private void puffkin$tintAdded(
            BlockState state, CallbackInfoReturnable<List<BlockTintSource>> info) {
        List<BlockTintSource> tints = BlockModels.tints((BlockColors) (Object) this, state);
        if (tints != null) {
            info.setReturnValue(tints);
        }
    }
}
