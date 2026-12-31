# Data extractor

Writes the Java Edition data in `assets/*.json` from Mojang's official 26.4.1
server jar. A small Java program starts the game's registries, loads the
built-in data pack and reads every value from there. It doesn't start a server
and needs no mod loader. The files have the shape that `tools/puffkin-codegen`
reads. `item_poses.json` comes from the models in the client jar, because the
server has none.

You need Python 3.11 or newer and a JDK 25. The first run downloads both jars
and checks their SHA-1. Nothing from the jars is stored in the repository.

```bash
# Compare assets/ with vanilla
python tools/extractor/extract.py check --report report.json

# Write the extracted files to a folder
python tools/extractor/extract.py --out extracted
```

`--out assets` replaces the committed files. Run `puffkin-codegen` afterwards.

| Option | Meaning |
| :-- | :-- |
| `--jar PATH` | Use this server jar and don't download it. |
| `--client-jar PATH` | The same for the client jar. |
| `--java-home PATH` | Folder of the JDK. Without it, `JAVA_HOME` and the usual install folders are searched. |
| `--work DIR` | Cache for the jar, the classes and the output. The default is `target/extractor`. |
| `--assets DIR` | Folder that `check` compares. The default is `assets`. |

## The report

`check` ignores the order of object keys. It compares shapes, sound types,
properties and block entity types by value or name, because their numbers only
link entries within the files. `hash_key` is such a number too, so it isn't
compared. Everything else has to be equal. A list of names is compared by
position, which is the id of the entry.

A file with `differences_total` 0 can still lack entries. Look at `missing` and
`extra` too.

## Values that need an explanation

- **Shape offset:** Flowers, bamboo and similar blocks move with their position.
  Their shapes and side flags are the ones at 0, 0, 0. Puffkin adds the rest.
- **Experience of animals:** Vanilla rolls it when the animal dies, so
  `experience_reward` is 0 for them. Puffkin has code for the roll.
- **Sounds:** Some mobs pick a sound at random or by their state. The file has
  the sound that a new mob picks most often.

- **Hashes of item components:** `item_component_hashes.json` is for a test, not
  for the game. Clients send a hash instead of what an item has. The file has
  examples for each component: how it is written, how the game saves it and its
  hash. A new component needs one in `ComponentHashes.java`, unless an item has
  it by default.

## Not covered

- `multi_noise_sample_no_blend_no_beard_0_0_0.json`, which is a test fixture.
- The folders in `assets/`, the Bedrock files and the images.
- Values that the files have no field for. Examples are the dash and saddle
  sounds of nautiluses and the experience of creaking hearts and spawners.

For a new Minecraft version, change `VERSION`, `JAR_SHA1` and `CLIENT_SHA1` in `extract.py`.
The compiler and the extractor's own checks then show what has moved.
