#!/usr/bin/env sh
# Lints, tests and builds the Linux server. Started by ci/jenkins-build.sh, which mounts
# the checkout at /src, the persistent cache at /cache and the artifact directory at /out.
set -eu

export HOME=/cache CARGO_HOME=/cache/cargo RUSTUP_HOME=/cache/rustup CARGO_TARGET_DIR=/cache/target
export PATH="$CARGO_HOME/bin:$PATH"
export RUSTUP_TOOLCHAIN="$RUST_VERSION"
export RUSTFLAGS=-Dwarnings CARGO_INCREMENTAL=0
# One compiler process can need several GB. More jobs run into the container's memory limit.
export CARGO_BUILD_JOBS=2
# Fat LTO is too slow and memory hungry to run on every push.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16

# Builds of different branches share the cache, so only one may run at a time.
exec 9>/cache/lock
flock --nonblock 9 || { echo 'Waiting for another Blazekin build'; flock 9; }

rustup toolchain install "$RUSTUP_TOOLCHAIN" --no-self-update --profile minimal \
    --component clippy,rustfmt --target wasm32-wasip3
cargo install --locked cargo-nextest@0.9.154

# Cargo goes by timestamps. Cloning after taking the lock makes every source newer than the
# previous build, which may have been another branch.
git clone --quiet --shared /src /tmp/blazekin
cd /tmp/blazekin

cargo fmt --check

# Without this directory, the pumpkin-data build script downloads the vanilla server jar.
# Its hash is part of the name because the script sets the Minecraft version.
vanilla="/cache/vanilla-$(sha256sum < crates/pumpkin-data/build.rs | cut -c1-16)"
if [ -d "$vanilla" ]; then
    mkdir -p assets/datapack/data
    cp -R "$vanilla" assets/datapack/data/minecraft
fi
cargo clippy --locked --workspace --all-targets --all-features --keep-going
if [ ! -d "$vanilla" ]; then
    rm -rf /cache/vanilla-*
    cp -R assets/datapack/data/minecraft /cache/vanilla-new
    mv /cache/vanilla-new "$vanilla"
fi

# Jenkins needs the report for failed tests too, so copy it before stopping.
tests=passed
cargo nextest run --locked --workspace --profile ci || tests=failed
cp target/nextest/ci/junit.xml /out/
[ "$tests" = passed ]
cargo test --locked --workspace --doc

cargo build --locked --release -p pumpkin --bin blazekin
install -m 755 "$CARGO_TARGET_DIR/release/blazekin" /out/blazekin-X64-Linux
cd /out
sha256sum blazekin-X64-Linux > blazekin-X64-Linux.sha256
