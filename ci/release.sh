#!/usr/bin/env sh
# Builds the Linux server for everybody, with full optimization. ci/jenkins-build.sh starts it for
# builds of main, next to ci/build.sh, which has all other checks.
set -eu

. /src/ci/setup.sh

python3 ci/licenses.py "$PUFFKIN_LICENSES"
# More compilers at a time run into the container's memory limit. The last step alone needs 14 GB.
cargo build --locked --release --jobs 6 -p puffkin --bin puffkin
printf '%s\n' "$datapack" > .git/datapack
ci/package.sh
