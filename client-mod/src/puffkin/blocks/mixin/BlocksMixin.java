package puffkin.blocks.mixin;

import java.util.function.Function;
import net.minecraft.resources.ResourceKey;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockBehaviour;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import puffkin.blocks.AddedBlocks;

@Mixin(Blocks.class)
abstract class BlocksMixin {
    @Inject(
            method = "register(Lnet/minecraft/resources/ResourceKey;Ljava/util/function/Function;"
                    + "Lnet/minecraft/world/level/block/state/BlockBehaviour$Properties;)"
                    + "Lnet/minecraft/world/level/block/Block;",
            at = @At("RETURN"))
    private static void puffkin$remember(
            ResourceKey<Block> name,
            Function<BlockBehaviour.Properties, Block> factory,
            BlockBehaviour.Properties properties,
            CallbackInfoReturnable<Block> info) {
        AddedBlocks.remember(info.getReturnValue(), factory);
    }
}
