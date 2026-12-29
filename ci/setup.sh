# Sourced by ci/build.sh and ci/release.sh: gets the compiler and the checkout ready.
# ci/jenkins-build.sh puts the commit in /src and mounts a persistent cache at /cache.

export HOME=/cache CARGO_HOME=/cache/cargo RUSTUP_HOME=/cache/rustup CARGO_TARGET_DIR=/cache/target
# Older builds left versions of the tools from ci/Dockerfile in the cache.
export PATH="/usr/local/bin:$CARGO_HOME/bin:$PATH"
export RUSTUP_TOOLCHAIN="$RUST_VERSION"
export RUSTFLAGS=-Dwarnings CARGO_INCREMENTAL=0
# The license texts of all libraries have to come with the program.
export PUFFKIN_LICENSES=/tmp/licenses.gz

# Builds of different branches share the cache, so only one may run at a time.
exec 9>/cache/lock
flock --nonblock 9 || { echo 'Waiting for another Puffkin build'; flock 9; }

# Cargo never deletes old results, and the nodes have other things to store too.
mkdir -p /cache/target
if [ "$(du -sm /cache/target | cut -f1)" -gt 150000 ]; then
    echo 'The cache is over 150 GB, so this build starts without it'
    rm -rf /cache/target
fi

rustup toolchain install "$RUSTUP_TOOLCHAIN" --no-self-update --profile minimal \
    --component clippy,rustfmt --target wasm32-wasip3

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

# The puffkin-data build script only downloads the vanilla datapack when it runs and finds none,
# so start over when the Minecraft version or the bundled tags change, or a download was cut short.
datapack=$(git rev-parse HEAD:crates/puffkin-data/build.rs HEAD:assets/conventional_tags)
if [ "$(cat .git/datapack 2>/dev/null)" != "$datapack" ]; then
    rm -rf assets/datapack .git/datapack
    touch crates/puffkin-data/build.rs
fi
