# Puffkin Blocks

A Fabric mod for players. Blocks that packs and plugins add to a Puffkin server are item displays for the normal game. With this mod they are real blocks: they crack while you mine them and break without a delay, they have light and shadow like any other block, and the game draws them as fast as stone.

**Nobody needs it.** Players with and without the mod see the same world and play together.

## Install it

1. Install the [Fabric Loader](https://fabricmc.net/use/installer/) for Minecraft 26.4.
2. Put [`puffkin-blocks.jar`](https://github.com/ModLabsCC/puffkin/releases/latest/download/puffkin-blocks.jar) from the newest release into the `mods` folder of the game.

It needs no Fabric API, and runs next to it and next to Sodium. There is nothing to set up, neither in the game nor on the server. Other servers don't notice it.

If the game has no models for the blocks of a server yet, it loads its resources once more after joining.

## For pack authors

- A block looks like the item model in its display, turned the same way. A file in `assets/<namespace>/blockstates/<name>.json` of the resource pack replaces that, with everything that the game allows there, such as several models at random.
- An item model that blocks can't have, such as a flat picture from `textures/item`, doesn't work here. Then the block looks like its base.
- If another mod has a block with the same name and the same properties as the base, that one is used, with its own look.

[How to add blocks](../docs/superpowers/specs/2026-12-29-plugin-content.md#blocks)

## For developers

The server asks for the mod while a player joins, but only if it has blocks to show, and says what they are. After that it sends what it sends to everybody, and says in messages of its own where an added block is. [`block_mod.rs`](../crates/puffkin-core/src/net/java/block_mod.rs) describes the messages, and `Message.java` reads them. Raise `PROTOCOL` in both if an older mod could not read them. Its players then get displays until they update.

After a change, build the jar with Python 3.11 or newer and a JDK 25, and commit it:

```bash
JAVA_HOME=<jdk> python client-mod/build.py
```

The first run downloads the game's client, its libraries and the Fabric Loader, and checks them. Jenkins has no Java, so it uploads the committed jar with every release.

For a new Minecraft version, the jar needs another `minecraft` in [`fabric.mod.json`](resources/fabric.mod.json), and a look at each class in `mixin`. They name methods and fields of the game.

## License

GPL-3.0, like the server.
