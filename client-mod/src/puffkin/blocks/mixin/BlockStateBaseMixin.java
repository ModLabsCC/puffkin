package puffkin.blocks.mixin;

import net.minecraft.world.level.block.RenderShape;
import net.minecraft.world.level.block.state.BlockBehaviour;
import net.minecraft.world.level.block.state.BlockState;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import puffkin.blocks.AddedBlock;

@Mixin(BlockBehaviour.BlockStateBase.class)
abstract class BlockStateBaseMixin {
    @Shadow
    protected abstract BlockState asState();

    /** A block can look like something although its base is invisible. */
    @Inject(method = "getRenderShape", at = @At("HEAD"), cancellable = true)
    private void puffkin$showAdded(CallbackInfoReturnable<RenderShape> info) {
        if (AddedBlock.looksByItself(asState())) {
            info.setReturnValue(RenderShape.MODEL);
        }
    }
}
