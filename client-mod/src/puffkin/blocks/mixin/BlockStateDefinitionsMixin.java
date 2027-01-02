package puffkin.blocks.mixin;

import java.util.function.Function;
import net.minecraft.client.resources.model.BlockStateDefinitions;
import net.minecraft.resources.Identifier;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.StateDefinition;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;
import puffkin.blocks.AddedBlocks;

@Mixin(BlockStateDefinitions.class)
abstract class BlockStateDefinitionsMixin {
    /** The resource packs are those of the server that the player is on. */
    @Inject(method = "definitionLocationToBlockStateMapper", at = @At("RETURN"), cancellable = true)
    private static void puffkin$preferAdded(
            CallbackInfoReturnable<Function<Identifier, StateDefinition<Block, BlockState>>> info) {
        Function<Identifier, StateDefinition<Block, BlockState>> definitions = info.getReturnValue();
        info.setReturnValue(name -> {
            Block added = AddedBlocks.named(name);
            return added == null ? definitions.apply(name) : added.getStateDefinition();
        });
    }
}
