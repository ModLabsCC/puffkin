#!/usr/bin/env sh
# Lints and tests everything. Started by ci/jenkins-build.sh.
#   build.sh             for main, where ci/release.sh does the rest
#   build.sh program     also builds the Linux server, runs all GameTests with it and packs it
#   build.sh gametests   also runs all GameTests, with an unoptimized server
set -eu

# One compiler process can need 8 GB. More jobs run into the container's memory limit.
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
# Fat LTO is too slow and memory hungry to run on every push. ci/release.sh uses it.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16

# Claude sessions in the cloud start with Claude's Git identity, and main cannot be corrected later.
# Commits up to this one are older than the check.
git -C /src log --format='%h %ae %ce %(trailers:key=Co-Authored-By,separator=%x20)' \
    bc2f90e11113ac6ee15adee52625aa64008b33f0.. > /tmp/authors
if grep -iF noreply@anthropic.com /tmp/authors; then
    echo 'These commits name Claude as author, committer or co-author. AGENTS.md says how to commit.' >&2
    exit 1
fi

. /src/ci/setup.sh

cargo install --locked cargo-nextest@0.9.154
cargo install --locked cargo-deny@0.22.3
cargo install --locked typos-cli@1.53.0

cargo fmt --check
typos
# Not the advisories, because a new one would stop every build until somebody looks at it.
cargo deny check bans licenses sources
python3 ci/licenses.py "$PUFFKIN_LICENSES"

# What puffcube.net/puffkin shows. First, because a table it cannot read should not cost an hour.
python3 -m unittest discover -s ci
# This checkout has only one commit, and the page about contributors needs all of them.
python3 ci/status.py /src > /out/status.json

# Each compiler for puffkin-data needs 8 GB. This test only needs that crate, so building it first
# keeps the release build from adding a third one to the two that check and compile the crate.
cargo clippy --locked --workspace --all-features --test recipe_matching
printf '%s\n' "$datapack" > .git/datapack
cargo test --locked --workspace --no-run --test recipe_matching

release=
if [ "${1:-}" = program ]; then
    cargo build --locked --release --jobs 6 -p puffkin --bin puffkin > /tmp/release.log 2>&1 &
    release=$!
fi
cargo clippy --locked --workspace --all-targets --all-features --keep-going
cargo nextest run --locked --workspace --profile ci --no-run
# With the features of the whole workspace, or most of the server would be compiled again.
cargo build --locked --workspace --tests --bin puffkin-headless-client-bot
cargo test --locked --workspace --doc
ci/worldgen_header_parity.sh
if [ -n "$release" ]; then
    built=yes
    wait "$release" || built=no
    cat /tmp/release.log
    [ "$built" = yes ]
fi

# Some tests measure CPU time, so they run after all compilers are done.
# Jenkins needs the report for failed tests too, so copy it before stopping.
tests=passed
cargo nextest run --locked --workspace --profile ci || tests=failed
cp target/nextest/ci/junit.xml /out/
"$CARGO_TARGET_DIR/debug/puffkin-headless-client-bot" || tests=failed
if [ -n "$release" ]; then
    ci/package.sh || tests=failed
elif [ "${1:-}" = gametests ]; then
    cargo build --locked --workspace --tests --bin puffkin
    ci/gametests.sh "$CARGO_TARGET_DIR/debug/puffkin" || tests=failed
fi
[ "$tests" = passed ]
