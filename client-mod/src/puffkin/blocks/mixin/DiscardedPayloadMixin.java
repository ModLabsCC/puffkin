package puffkin.blocks.mixin;

import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.common.custom.DiscardedPayload;
import net.minecraft.resources.Identifier;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import puffkin.blocks.Message;

@Mixin(DiscardedPayload.class)
abstract class DiscardedPayloadMixin {
    /** The game asks for this if it doesn't know a channel. */
    @Inject(method = "codec", at = @At("HEAD"), cancellable = true)
    private static void puffkin$readMessage(
            Identifier channel, int maxSize, CallbackInfoReturnable<StreamCodec<?, ?>> info) {
        if (channel.equals(Message.CHANNEL)) {
            info.setReturnValue(Message.CODEC);
        }
    }
}
