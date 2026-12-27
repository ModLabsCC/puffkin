#!/usr/bin/env sh
# Compares Mojang's server with the newest Puffkin on the Jenkins node. Runs each of the TESTS once
# and writes the results to target/testbench/servers.json. TESTS is basic, all or some names.
set -eu

# No test starts after that many minutes.
minutes=20
case "${TESTS:=basic}" in
    basic) TESTS='startup empty players chunks tnt' ;;
    all) TESTS='' minutes=45 ;;
esac

cd "$(dirname "$0")/.."
cache="$HOME/.cache/puffkin-testbench"
out="$PWD/target/testbench"
mkdir -p "$cache/new" "$out"

# The same file that Puffcube gets. While main is being built there is none, so use the last one.
build="$PWD/../ModLabs_puffkin_main/target/jenkins"
if cp "$build/puffkin-X64-Linux" "$build/puffkin-X64-Linux.sha256" "$cache/new/" &&
    (cd "$cache/new" && sha256sum --check puffkin-X64-Linux.sha256); then
    mv "$cache/new/puffkin-X64-Linux" "$cache/puffkin"
fi
[ -x "$cache/puffkin" ] || { echo 'There is no finished build of main yet' >&2; exit 1; }

vanilla=26.4.1
if [ ! -f "$cache/vanilla-$vanilla.jar" ]; then
    curl -fsS --output "$cache/new/vanilla.jar" \
        https://piston-data.mojang.com/v1/objects/20079a472e74225dc17f924ae69eb7710b372f58/server.jar
    echo "ca9ff6a1b27e603d4abb3660eb00884019675471f8cfe99a4f4659d2c79ffa96  $cache/new/vanilla.jar" |
        sha256sum --check
    mv "$cache/new/vanilla.jar" "$cache/vanilla-$vanilla.jar"
fi

# The node also hosts running servers. They get the CPU first, and if the node runs out of memory
# the testbench is killed instead of a server.
limits='--rm --init --cap-drop ALL --security-opt no-new-privileges
    --cpu-shares 256 --oom-score-adj 1000 --pids-limit 4096'

# shellcheck disable=SC2016,SC2086 # The container knows RUST_VERSION, and limits are many words.
docker run $limits --cpus 8 --memory 8g --memory-swap 8g \
    --volume "$PWD:/src:ro" --volume "$cache:/cache" --workdir /src \
    --env CARGO_HOME=/cache/cargo --env CARGO_TARGET_DIR=/cache/target \
    --env CARGO_PROFILE_RELEASE_LTO=off --env CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
    rust:1.100.1-bookworm sh -c \
    'RUSTUP_TOOLCHAIN=$RUST_VERSION cargo build --locked --release -p puffkin-bench-bots'

docker build --tag puffkin-testbench - < ci/testbench.Dockerfile

# A build that Jenkins had to kill may have left its container behind.
docker rm --force puffkin-testbench 2>/dev/null || true
# The server gets the four cores that are the quietest, and the players get others. The other
# services use about a tenth to a fifth of each core. No network, because everybody plays inside
# the container.
# shellcheck disable=SC2086
docker run $limits --name puffkin-testbench --network none \
    --cpuset-cpus 4-13 --memory 10g --memory-swap 10g \
    --volume "$PWD/benchmarks:/benchmarks:ro" --volume "$cache:/cache:ro" --volume "$out:/out" \
    puffkin-testbench python3 /benchmarks/servers.py --accept-eula \
    --bots /cache/target/release/puffkin-bench-bots --work /tmp/servers --out /out/servers.json \
    --cpus 8,9,10,11 --bot-cpus 4,5,6,7,12,13 --noise 0.25 \
    ${TESTS:+--scenarios $TESTS} --rounds 1 --minutes "$minutes" \
    "vanilla=/cache/vanilla-$vanilla.jar" puffkin=/cache/puffkin
