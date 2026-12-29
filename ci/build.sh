#!/usr/bin/env sh
# Lints, tests and builds the Linux server. Started by ci/jenkins-build.sh, which mounts
# the checkout at /src, the persistent cache at /cache and the artifact directory at /out.
set -eu

export HOME=/cache CARGO_HOME=/cache/cargo RUSTUP_HOME=/cache/rustup CARGO_TARGET_DIR=/cache/target
export PATH="$CARGO_HOME/bin:$PATH"
export RUSTUP_TOOLCHAIN="$RUST_VERSION"
export RUSTFLAGS=-Dwarnings CARGO_INCREMENTAL=0
# One compiler process can need 8 GB. More jobs run into the container's memory limit.
export CARGO_BUILD_JOBS=3
# Fat LTO is too slow and memory hungry to run on every push.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16

# Claude sessions in the cloud start with Claude's Git identity, and main cannot be corrected later.
# Commits up to this one are older than the check.
git -C /src log --format='%h %ae %ce %(trailers:key=Co-Authored-By,separator=%x20)' \
    bc2f90e11113ac6ee15adee52625aa64008b33f0.. > /tmp/authors
if grep -iF noreply@anthropic.com /tmp/authors; then
    echo 'These commits name Claude as author, committer or co-author. AGENTS.md says how to commit.' >&2
    exit 1
fi

# Builds of different branches share the cache, so only one may run at a time.
exec 9>/cache/lock
flock --nonblock 9 || { echo 'Waiting for another Puffkin build'; flock 9; }

rustup toolchain install "$RUSTUP_TOOLCHAIN" --no-self-update --profile minimal \
    --component clippy,rustfmt --target wasm32-wasip3
cargo install --locked cargo-nextest@0.9.154
cargo install --locked cargo-deny@0.22.3
cargo install --locked typos-cli@1.53.0

# Cargo goes by timestamps. The checkout stays in the cache and git only writes files that differ
# from the previous build, so crates without changes are not compiled again.
# A killed build can leave git locks behind. Nothing else uses this checkout.
rm -f /cache/src/.git/*.lock
git init --quiet /cache/src
cd /cache/src
git fetch --quiet --depth 1 /src HEAD
# Checkout would rewrite files that only got a new timestamp.
git update-index -q --refresh || true
git checkout --quiet --force --detach FETCH_HEAD
git clean --quiet -ffdx --exclude=/assets/datapack

cargo fmt --check
typos
# Not the advisories, because a new one would stop every build until somebody looks at it.
cargo deny check bans licenses sources
# The license texts of all libraries have to come with the program.
export PUFFKIN_LICENSES=/tmp/licenses.gz
python3 ci/licenses.py "$PUFFKIN_LICENSES"

# What puffcube.net/puffkin shows. First, because a table it cannot read should not cost an hour.
python3 -m unittest discover -s ci
# This checkout has only one commit, and the page about contributors needs all of them.
python3 ci/status.py /src > /out/status.json

# The puffkin-data build script only downloads the vanilla datapack when it runs and finds none,
# so start over when the Minecraft version or the bundled tags change, or a download was cut short.
datapack=$(git rev-parse HEAD:crates/puffkin-data/build.rs HEAD:assets/conventional_tags)
if [ "$(cat .git/datapack 2>/dev/null)" != "$datapack" ]; then
    rm -rf assets/datapack .git/datapack
    touch crates/puffkin-data/build.rs
fi
# Each compiler for puffkin-data needs 8 GB. This test only needs that crate, so building it first
# keeps the release build from adding a third one to the two that check and compile the crate.
cargo clippy --locked --workspace --all-features --test recipe_matching
printf '%s\n' "$datapack" > .git/datapack
cargo test --locked --workspace --no-run --test recipe_matching

cargo build --locked --release --jobs 6 -p puffkin --bin puffkin > /tmp/release.log 2>&1 &
release=$!
cargo clippy --locked --workspace --all-targets --all-features --keep-going
cargo nextest run --locked --workspace --profile ci --no-run
cargo test --locked --workspace --doc
ci/worldgen_header_parity.sh
built=yes
wait "$release" || built=no
cat /tmp/release.log
[ "$built" = yes ]

# Some tests measure CPU time, so they run after all compilers are done.
# Jenkins needs the report for failed tests too, so copy it before stopping.
tests=passed
cargo nextest run --locked --workspace --profile ci || tests=failed
cp target/nextest/ci/junit.xml /out/
cargo run --locked -p puffkin-headless-client-bot || tests=failed

# All GameTests, with the program that Puffcube gets. The server writes its files to this folder.
mkdir /tmp/gametests
cd /tmp/gametests
"$CARGO_TARGET_DIR/release/puffkin" --tests --report --packs /cache/src/assets/tests/worldgen-datapacks > /tmp/gametests.log 2>&1 || {
    tests=failed
    cat /tmp/gametests.log
}
cp report.xml /out/gametests.xml
[ "$tests" = passed ]

# Fails if they are missing.
"$CARGO_TARGET_DIR/release/puffkin" --licenses | grep '^wasmtime '
install -m 755 "$CARGO_TARGET_DIR/release/puffkin" /out/puffkin-X64-Linux
cd /out
# The download for everybody else. Zstandard would be a third smaller, but small systems and the
# installer of our Pelican egg can only unpack gzip.
tar --owner=0 --group=0 --transform='s/.*/puffkin/' -czf puffkin-X64-Linux.tar.gz puffkin-X64-Linux
for file in puffkin-X64-Linux puffkin-X64-Linux.tar.gz; do
    sha256sum "$file" > "$file.sha256"
done
