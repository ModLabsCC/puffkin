package puffkin.blocks.mixin;

import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.multiplayer.prediction.BlockStatePredictionHandler;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.block.state.BlockState;
import org.spongepowered.asm.mixin.Final;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.ModifyVariable;
import puffkin.blocks.Message;

@Mixin(ClientLevel.class)
abstract class ClientLevelMixin implements Message.ServerBlocks {
    @Shadow @Final private BlockStatePredictionHandler blockStatePredictionHandler;

    @Override
    public BlockState puffkin$known(BlockPos position) {
        Object predicted = ((BlockStatePredictionHandlerAccess) blockStatePredictionHandler)
                .puffkin$serverVerifiedStates()
                .get(position.asLong());
        return predicted == null
                ? ((ClientLevel) (Object) this).getBlockState(position)
                : ((ServerVerifiedStateAccess) predicted).puffkin$blockState();
    }

    @ModifyVariable(method = "setServerVerifiedBlockState", at = @At("HEAD"), argsOnly = true)
    private BlockState puffkin$keepAdded(BlockState sent, BlockPos position) {
        return Message.correct((ClientLevel) (Object) this, position, sent);
    }
}
