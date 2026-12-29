# Third-Party Assets & Attribution Notice

This repository contains data files, protocol mappings, and game assets necessary for Minecraft protocol compatibility, server emulation, and world generation.

---

### 1. Minecraft data
* **Files**:
  * Most of the JSON files in `assets/`, such as `blocks.json`, `items.json`, `entities.json`, `sounds.json` and `en_us_java.json`, and `en_us_bedrock.lang`.
  * `crates/puffkin-data/src/generated/`, which is made from those files and from the data pack in Mojang's server jar. It includes recipes, loot tables, advancements, biomes, texts and the building templates of vanilla's structures.
  * `assets/tests/`, where most files record what vanilla generates, to compare Puffkin with it.
* **Copyright**: © Mojang Studios / Microsoft Corporation.
* **Terms**: This data is extracted from Minecraft or derived from it. It is only here so that Puffkin is compatible with the game and its clients. Mojang has not approved it, and it is **not** under Puffkin's GPLv3 license. The [Minecraft End User License Agreement (EULA)](https://www.minecraft.net/en-us/eula) and the [Minecraft Usage Guidelines](https://www.minecraft.net/en-us/usage-guidelines) apply to it.
* **Not in this repository**: Mojang's program code, textures, models, sounds and music. Mojang's data packs as they are in the server jar are not in it either. The build downloads them from Mojang.

Puffkin is not an official Minecraft product. It is not approved by or associated with Mojang or Microsoft.

---

### 2. Bedrock & Geyser Mappings
* **Files**: `assets/bedrock/`
* **Copyright**: © 2019-2026 GeyserMC (https://geysermc.org) and contributors.
* **License**: MIT License (see `assets/bedrock/LICENSE-GEYSER`).
* **Bedrock Dedicated Server (BDS) Data**: Portions of Bedrock state metadata are mined from BDS under standard Minecraft usage guidelines.

---

### 3. Conventional Tags (`c:`)
* **Files**: `assets/conventional_tags/data/c/tags/`
* **Standard**: Fabric & NeoForge Conventional / Common Tags specification.
* **License**: Apache-2.0 / MIT.

---

### 4. Puffkin Source Code & Plugin API
* **Server Source Code**: The server source code, custom tools, and code generators, including those taken over from Pumpkin, are licensed under the **GNU General Public License v3.0 (GPLv3)** (see the root `LICENSE` file).
* **Plugin API**: The `puffkin-plugin-api` and `puffkin-plugin-wit` crates are dual-licensed under **MIT OR Apache-2.0** to allow plugin authors to use their preferred license.
