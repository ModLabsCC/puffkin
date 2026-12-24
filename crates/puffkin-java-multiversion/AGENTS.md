# puffkin-java-multiversion

The root [AGENTS.md](../../AGENTS.md) applies here too. This crate lets older Java clients join. The server writes every packet once, in the current format, and `crates/puffkin-core/src/net/java` passes it through here on the way to an older client. What the client sends comes back the same way.

## Layout

- `src/packet/translator.rs` picks the translation for a packet id. A packet without an entry only changes its id.
- `src/translate/` has one file per kind of packet. `eras!` names the layouts a packet had, `X::of(version)` picks one. Don't compare versions by hand where an era fits.
- `src/legacy/` writes older layouts of packets core has as structs, `src/legacy/removed/` packets the current version no longer has.
- `src/generated/` comes from `assets/java_multiversion` with `cargo run --locked -p puffkin-codegen -- java-multiversion`.

## Rules

- A translator returns `None` for a payload the client could not read. The packet is dropped then: a missing packet is a glitch, an unreadable one disconnects.
- The generated id tables give `0` for things the client lacks, which is also the id of a real entry. Use the `client_id` helpers, or check for it.
- Clients keep their own version's registries. Names and ids of synced registries have to exist there.
- Entity data only older clients have, such as the wood of a boat, is listed in `OLDER_FIELDS` of the codegen and filled in `src/translate/entity_data/older.rs`. The `waterfall` tests name every field that stays empty.
- Check a layout against the matching ViaBackwards or ViaRewind step, or better the older version's own code. The version a layout changed in is the most common mistake.
- Round trips prove little here. Compare with known bytes, and join with a client of the version.

## When the server moves to a new version

1. The fixtures in `src/packet/parity.rs` hold the bytes of the version being left. Packets whose layout changed fail there: add an era for them.
2. Add the version to `JavaMinecraftVersion` and `KNOWN_VERSIONS`.
3. Add its packet ids with `PUFFKIN_PACKET_IDS_APPEND=<version folder>` and the codegen command above. A renamed packet shows up as a new row: merge it into its old row under the new name, and list the old name in `aliases`.
4. Add its new items and texts to `item_versions.toml` and `translation_versions.toml`, and the mapping files of ViaBackwards.
