#!/usr/bin/env sh
# Runs all GameTests with the program that ci/build.sh or ci/release.sh has built, then packs it.
set -eu

program=$CARGO_TARGET_DIR/release/puffkin
ci/gametests.sh "$program"

# Fails if they are missing.
"$program" --licenses | grep '^wasmtime '
install -m 755 "$program" /out/puffkin-X64-Linux
cd /out
"$program" --version > puffkin-X64-Linux.version
# The download for everybody else. Zstandard would be a third smaller, but small systems and the
# installer of our Pelican egg can only unpack gzip.
tar --owner=0 --group=0 --transform='s/.*/puffkin/' -czf puffkin-X64-Linux.tar.gz puffkin-X64-Linux
for file in puffkin-X64-Linux puffkin-X64-Linux.tar.gz; do
    sha256sum "$file" > "$file.sha256"
done
