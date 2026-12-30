# Build cache

Makes local builds faster. Run it once in every new clone or worktree, before the first build:

```sh
python tools/build-cache/build_cache.py
```

It does three things:

- **Reuses earlier builds.** A shared checkout in `~/.cache/puffkin-build` is moved forward to the commit of `main` that yours is based on and built there. Then its results are copied into your `target` folder, so Cargo only compiles what you changed. The incremental data comes along, so that the first change to a large crate is fast as well.
- **Checks on several threads.** It writes `.cargo/config.toml`, which makes Cargo start rustc and Clippy through `rustc_wrapper.rs`. Puffkin's crates are then checked on eight threads. The wrapper also makes the incremental data independent of the folder, so without it the copy is worth less.
- **Compiles only what a change can affect.** Cargo compiles every crate that depends on a changed one again. `rustc_wrapper.rs` compares what the changed crate shows to others, which includes its inline and generic functions. If only code inside other functions changed, the crates on top get their last results again, and just the program is linked. Lines that move count as a change, because messages of a panic name them. So a changed value or condition builds faster than a new line.

To prepare something other than the debug server, pass the Cargo command:

```sh
python tools/build-cache/build_cache.py clippy --locked --workspace --all-targets
python tools/build-cache/build_cache.py build --locked --profile profiling -p puffkin
```

A profile that already has results in your `target` folder is left alone.

## Good to know

- Both compiler options are unstable, so the wrapper sets `RUSTC_BOOTSTRAP`. It skips optimized builds, so releases, benchmarks and performance comparisons are not affected. CI doesn't use any of this.
- The wrapper keeps the last results of a crate in a folder that ends in `.kept` next to them. They are hard links and need no space of their own.
- If the compiler crashes or hangs, delete `.cargo/config.toml` and build again before looking for a bug in the code.
- Only one checkout can use the cache at a time. The others wait.
- Cargo decides by file times what is up to date. The tool copies the times together with the results, and files that differ from the shared checkout count as new.
- The cache starts from zero when the compiler or `Cargo.lock` changes. Otherwise it would collect results that nobody needs any more, and copy them into every checkout.
- It needs about as much space as a `target` folder and can be deleted at any time. To keep it on another drive, set `PUFFKIN_BUILD_CACHE` to a folder there.
