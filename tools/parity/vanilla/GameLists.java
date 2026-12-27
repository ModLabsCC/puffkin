import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import java.nio.file.Files;
import java.nio.file.Path;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.ai.attributes.DefaultAttributes;
import net.minecraft.world.item.Item;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.properties.Property;

/**
 * Writes the blocks and entities that generate.py makes scenarios for.
 *
 * <p>Usage: {@code GameLists <out.json>}. Each block has its Java class, because blocks of the same
 * class run the same code.
 */
public final class GameLists {
  private GameLists() {}

  public static void main(String[] args) throws Exception {
    SharedConstants.tryDetectVersion();
    Bootstrap.bootStrap();
    JsonObject blocks = new JsonObject();
    for (Block block : BuiltInRegistries.BLOCK) {
      JsonObject entry = new JsonObject();
      entry.addProperty("class", block.getClass().getName());
      entry.addProperty("item", BuiltInRegistries.ITEM.getKey(block.asItem()).toString());
      JsonObject properties = new JsonObject();
      for (Property<?> property : block.getStateDefinition().getProperties()) {
        properties.add(property.getName(), values(property));
      }
      entry.add("properties", properties);
      blocks.add(BuiltInRegistries.BLOCK.getKey(block).toString(), entry);
    }
    JsonObject entities = new JsonObject();
    for (EntityType<?> type : BuiltInRegistries.ENTITY_TYPE) {
      if (type.canSummon()) {
        entities.addProperty(
            BuiltInRegistries.ENTITY_TYPE.getKey(type).toString(),
            DefaultAttributes.hasSupplier(type));
      }
    }
    JsonObject items = new JsonObject();
    for (Item item : BuiltInRegistries.ITEM) {
      items.addProperty(BuiltInRegistries.ITEM.getKey(item).toString(), item.getClass().getName());
    }
    JsonObject lists = new JsonObject();
    lists.add("items", items);
    lists.add("blocks", blocks);
    lists.add("entities", entities);
    Files.writeString(Path.of(args[0]), lists.toString());
    // The bootstrap leaves worker threads behind.
    System.exit(0);
  }

  private static <T extends Comparable<T>> JsonArray values(Property<T> property) {
    JsonArray names = new JsonArray();
    property.getPossibleValues().forEach(value -> names.add(property.getName(value)));
    return names;
  }
}
