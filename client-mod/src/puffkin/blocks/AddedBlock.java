package puffkin.blocks;

import java.util.List;
import java.util.Map;
import net.minecraft.client.color.block.BlockTintSource;
import net.minecraft.resources.Identifier;
import net.minecraft.tags.TagKey;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import org.jspecify.annotations.Nullable;

/** A block that a server adds, as a block of this game. It stays until the game ends. */
public final class AddedBlock {
    /**
     * What the server says about a block, but for its tags. Empty or -1 is as in the base.
     *
     * @param model the item model that the block looks like. Without one it looks like what the
     *     server sends instead
     * @param sent what the server sends for each state
     * @param turns how the model of each state turns, in quarters. Two bits for x, then two for y
     */
    record Definition(
            Identifier name,
            Identifier base,
            float hardness,
            float blastResistance,
            int light,
            int requiresTool,
            String sound,
            int mapColor,
            String model,
            List<Integer> sent,
            List<Byte> turns) {}

    final Definition definition;
    final Block block;
    final Block base;
    /** Another mod has a block with this name, and that one knows how it looks. */
    final boolean isOfOtherMod;
    /** The tags that it has in addition to those of its base. */
    List<TagKey<Block>> tags = List.of();
    /** Whether the resources that are loaded have models for it. */
    volatile boolean hasModels;
    /** The colors of the item model. Every other state has those of the base. */
    volatile Map<BlockState, List<BlockTintSource>> tints = Map.of();

    AddedBlock(Definition definition, Block block, Block base, boolean isOfOtherMod) {
        this.definition = definition;
        this.block = block;
        this.base = base;
        this.isOfOtherMod = isOfOtherMod;
        hasModels = isOfOtherMod;
    }

    /** Whether the models of {@link BlockModels} are all that one sees of a block. */
    public static boolean looksByItself(BlockState state) {
        AddedBlock added = of(state);
        return added != null && !added.isOfOtherMod;
    }

    static @Nullable AddedBlock of(BlockState state) {
        return ((Holder) state.getBlock()).puffkin$added();
    }

    List<BlockState> states() {
        return block.getStateDefinition().getPossibleStates();
    }

    BlockState ofBase(BlockState state) {
        List<BlockState> states = base.getStateDefinition().getPossibleStates();
        return states.get(states().indexOf(state));
    }

    /** What the server sends for a state. */
    BlockState sent(BlockState state) {
        return Block.stateById(definition.sent().get(states().indexOf(state)));
    }

    /**
     * The state that is at a place where the server sends {@code sent}, and {@code known} was
     * before. The server sends the same for many states, and says which one it is later.
     */
    static BlockState keep(BlockState known, BlockState sent) {
        AddedBlock added = of(known);
        if (added == null || added.sent(known) == sent) {
            return added == null ? sent : known;
        }
        int index = added.definition.sent().indexOf(Block.getId(sent));
        return index < 0 ? sent : added.states().get(index);
    }

    /** What the mod adds to every block. */
    public interface Holder {
        @Nullable AddedBlock puffkin$added();

        void puffkin$setAdded(AddedBlock added);
    }
}
