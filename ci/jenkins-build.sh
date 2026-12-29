#!/usr/bin/env sh
# Runs the build in a container, because the Jenkins nodes have Docker but no C compiler.
#   jenkins-build.sh                     ci/build.sh, for pull requests with the program or the GameTests
#   jenkins-build.sh release <version>   ci/release.sh
set -eu

cd "$(dirname "$0")/.."
system=$(uname -sm)
if [ "$system" != 'Linux x86_64' ] && [ "$system" != 'Darwin arm64' ]; then
    printf 'Unsupported Jenkins build platform: %s\n' "$system" >&2
    exit 1
fi

# By its ID, because a build of another branch may give the name to another image meanwhile.
image=$(docker build --quiet --tag puffkin-ci - < ci/Dockerfile)

# Jenkins empties the workspace before each build, so the caches live outside it. Both containers
# run at the same time for main, so the release has its own.
if [ "${1:-}" = release ]; then
    cache=puffkin-release
    # Only these builds report crashes to us.
    set -- --memory 20g --memory-swap 20g --env "PUFFKIN_RELEASE=$2" --env PUFFKIN_OFFICIAL_BUILD=1 \
        "$image" /src/ci/release.sh
else
    cache=puffkin-ci
    if [ "$(docker info --format '{{.MemTotal}}')" -lt 32000000000 ]; then
        # The Mac and the EC2 fleet have memory for two compilers. The Mac could not build the
        # program for our servers anyway, because its containers are Linux for ARM.
        set -- --memory 16g --memory-swap 16g --env CARGO_BUILD_JOBS=2 "$image" /src/ci/build.sh gametests
    else
        program=program
        [ "${BRANCH_NAME:-}" != main ] || program=
        set -- --memory 24g --memory-swap 24g "$image" /src/ci/build.sh "$program"
    fi
fi
# On the built-in node Jenkins runs in a container itself. Docker cannot mount a folder from there,
# so the cache is a volume, and the commit and the results get copied. On the Mac, a volume is faster.
if [ ! -f /.dockerenv ] && [ "$system" != 'Darwin arm64' ]; then
    cache="$HOME/.cache/$cache"
    # Docker would create it for root.
    mkdir -p "$cache"
fi

# The nodes also host running servers. They get the CPU first, and if a node runs out of memory
# the build is killed instead of a server.
cpus=$(docker info --format '{{.NCPU}}')
[ "$cpus" -le 12 ] || cpus=12
container=$(docker create --init \
    --user "$(id -u):$(id -g)" --cap-drop ALL --security-opt no-new-privileges \
    --cpus "$cpus" --cpu-shares 256 --oom-score-adj 1000 --pids-limit 4096 \
    --volume "$cache:/cache" "$@")
trap 'docker rm --force "$container" > /dev/null' EXIT
trap 'exit 143' HUP INT TERM
docker cp --quiet --archive .git "$container:/src/.git"
docker cp --quiet --archive ci "$container:/src/ci"

# Jenkins needs the report for failed tests too.
result=0
docker start --attach "$container" || result=$?
mkdir -p target/jenkins
docker cp --quiet "$container:/out/." target/jenkins
exit "$result"
