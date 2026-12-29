#!/usr/bin/env bash
# Checks that the worldgen C headers give the same bits as their Rust crates, natively and as a
# freestanding wasm32 module built without a sysroot:
#   puffkin_worldgen_math.h against puffkin-worldgen-math,
#   puffkin_worldgen_helpers.h against puffkin-worldgen-api's helpers.
# Needs gcc, g++, clang, wasm-ld and node.
set -euo pipefail

root="$(git rev-parse --show-toplevel)"
include="$root/crates/puffkin-worldgen-api/include"
driver="$root/crates/puffkin-worldgen-api/tests/header_parity"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT

# FMA is what makes the clang check below worth it. Every 64-bit ARM processor has it, and clang does
# not know the flag there.
native=()
[ "$(uname -m)" != x86_64 ] || native=(-march=native)
strict=(-std=c99 -pedantic -Wall -Wextra -Wconversion -Werror -O2 -I "$include")
# GCC 12 keeps the memory of its address sanitizer where newer kernels can load the program itself.
# That crashes one in four runs, unless the program has a fixed address.
sanitized=("${strict[@]}" -ffp-contract=off -fsanitize=undefined,address -fno-sanitize-recover=all
    -fno-pie -no-pie)

# parity <name> <crate> <example> <driver.c>
parity() {
    local name="$1" crate="$2" example="$3" source="$driver/$4"
    local dir="$out/$name"
    mkdir -p "$dir"

    cargo run --locked --quiet -p "$crate" --example "$example" > "$dir/rust.txt"

    check() {
        local build="$1"
        if ! diff -q "$dir/rust.txt" "$dir/$build.txt" > /dev/null; then
            echo "$name $build output differs from $crate"
            diff "$dir/rust.txt" "$dir/$build.txt" > "$dir/$build.diff" || true
            head -n 20 "$dir/$build.diff"
            exit 1
        fi
        echo "$name $build: identical ($(wc -l < "$dir/rust.txt") lines)"
    }

    gcc "${sanitized[@]}" "$source" -o "$dir/gcc" -lm
    "$dir/gcc" > "$dir/gcc.txt"
    check gcc

    # No -ffp-contract flag: the header's pragma has to keep clang from fusing into FMA.
    clang -std=gnu99 -Wall -Wextra -Werror -O2 "${native[@]}" -I "$include" \
        "$source" -o "$dir/clang" -lm
    "$dir/clang" > "$dir/clang.txt"
    check clang

    g++ -std=c++11 -Wall -Wextra -Werror -fsyntax-only -x c++ -I "$include" "$source"

    # Without a sysroot there is no memset, so clang has to use the instruction for it.
    clang "${strict[@]}" --target=wasm32 -mbulk-memory -nostdlib -Wl,--no-entry \
        "$source" -o "$dir/parity.wasm"
    node "$driver/run.mjs" "$dir/parity.wasm" > "$dir/wasm.txt"
    check wasm
}

parity math puffkin-worldgen-math header_parity parity.c
parity helpers puffkin-worldgen-api helpers_header_parity helpers_parity.c

# The helpers that call the host run natively against an in-memory chunk.
gcc "${sanitized[@]}" "$driver/chunk_helpers.c" -o "$out/chunk_helpers" -lm
"$out/chunk_helpers"

cargo test --locked -p puffkin-worldgen-math --no-default-features --features libm
