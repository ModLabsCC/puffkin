#!/usr/bin/env sh
# Runs ci/build.sh in a container, because the Jenkins node has Docker but no C compiler.
set -eu

cd "$(dirname "$0")/.."
if [ "$(uname -sm)" != 'Linux x86_64' ]; then
    printf 'Unsupported Jenkins build platform: %s\n' "$(uname -sm)" >&2
    exit 1
fi

# Jenkins empties the workspace before each build, so the cache lives outside it.
cache="$HOME/.cache/blazekin-ci"
out="$PWD/target/jenkins"
mkdir -p "$cache" "$out"

# The node also hosts running servers. The limits keep builds from starving them.
docker run --rm --init \
    --user "$(id -u):$(id -g)" --cap-drop ALL --security-opt no-new-privileges \
    --cpus 6 --memory 15g --memory-swap 15g --pids-limit 4096 \
    --volume "$PWD:/src:ro" --volume "$out:/out" --volume "$cache:/cache" \
    rust:1.100.1-bookworm /src/ci/build.sh
