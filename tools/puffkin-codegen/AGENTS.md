# puffkin-codegen

The root [AGENTS.md](../../AGENTS.md) applies here too. This tool turns the extracted vanilla data in `assets/` into the Rust code in `crates/puffkin-data/src/generated/`.

- Each generator in `src/` is usually named after its input: `block.rs` reads `assets/blocks.json`, `item.rs` reads `items.json`, `loot_table.rs` reads the loot tables in `assets/datapack/`, and so on. `main.rs` lists them all.
- Regenerate everything with `cargo run --locked -p puffkin-codegen`, or a single output with `-- <output name>`. `-- wit` regenerates the WIT data and the host packet mappings for the plugin API, `-- java-multiversion` the tables for older Java clients.
- A codegen run can rewrite generated files you didn't mean to change. Keep only the files your change needs and revert the rest.
- `puffkin-data` is on the critical path of every build, and each literal costs the compiler time. Write a table with thousands of rows as bytes into a `.bin` file and read it in a `static`, like `block_states.bin`. The result in the server is the same. Give all rows the same size and read them with `as_chunks`, because function calls are slow at compile time. If the table keeps slices of the bytes, those have to be a `static` too: a constant is generated again for each slice.
- If generated data looks wrong at runtime, check the generator before blaming the JSON. A JSON variant the generator doesn't handle can fall through to a default without any error.
- If the value you need isn't in `assets/` at all, add it to `tools/extractor`, which reads Mojang's official server jar, not to a hand-written table here.
