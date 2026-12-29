#!/usr/bin/env sh
# Runs ci/build.sh in a container, because the Jenkins node has Docker but no C compiler.
set -eu

cd "$(dirname "$0")/.."
if [ "$(uname -sm)" != 'Linux x86_64' ]; then
    printf 'Unsupported Jenkins build platform: %s\n' "$(uname -sm)" >&2
    exit 1
fi

# Jenkins empties the workspace before each build, so the cache lives outside it.
cache="$HOME/.cache/puffkin-ci"
out="$PWD/target/jenkins"
mkdir -p "$cache" "$out"

docker build --quiet --tag puffkin-ci - < ci/Dockerfile

# Only these builds report crashes to us.
official=
[ "${BRANCH_NAME:-}" != main ] || official='--env PUFFKIN_OFFICIAL_BUILD=1'

# The node also hosts running servers. They get the CPU first, and if the node runs out of memory
# the build is killed instead of a server.
# shellcheck disable=SC2086 # No argument at all if it is empty
docker run --rm --init $official \
    --user "$(id -u):$(id -g)" --cap-drop ALL --security-opt no-new-privileges \
    --cpus 12 --cpu-shares 256 --memory 24g --memory-swap 24g --oom-score-adj 1000 --pids-limit 4096 \
    --volume "$PWD:/src:ro" --volume "$out:/out" --volume "$cache:/cache" \
    puffkin-ci /src/ci/build.sh
