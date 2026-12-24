# Third-Party Assets & Attribution Notice

This directory contains data files and protocol mappings necessary for Minecraft protocol compatibility across multiple versions.

---

### Protocol Version Translation (ViaVersion / ViaBackwards / ViaRewind)
* **Files**: `viabackwards/`, `viarewind/`
* **Copyright**: © ViaVersion contributors (https://github.com/ViaVersion).
* **License**: GPLv3 / MIT.

---

### Minecraft Data
* **Files**: `tracked_data/`, `meta_data_type/`, `packet_ids/`, `item_versions.toml`, `translation_versions.toml`.
* **Copyright**: © Mojang Studios / Microsoft Corporation.
* **Terms**: These files are extracted or derived from Minecraft client and server releases. They are provided solely for compatibility, server emulation, and interoperability under the terms of the [Minecraft End User License Agreement (EULA)](https://www.minecraft.net/en-us/eula) and [Mojang Brand and Assets Guidelines](https://www.minecraft.net/en-us/usage-guidelines).
* **Note**: `puffkin-codegen` takes the server jars from Mojang's official release servers and writes what it needs into the git-ignored `datapacks/`: the jar's data files for 1.19.4 and newer, and the reports of the jar's own data generator for the registries built into the game before 1.19.4.
