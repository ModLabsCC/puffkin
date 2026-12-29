# What ci/build.sh needs. clang, lld and node are for ci/worldgen_header_parity.sh.
FROM rust:1.100.1-bookworm
RUN apt-get update \
    && apt-get install -y --no-install-recommends clang lld nodejs \
    && rm -rf /var/lib/apt/lists/*
