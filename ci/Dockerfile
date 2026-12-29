# What the builds need. clang, lld and node are for ci/worldgen_header_parity.sh, minisign is for ci/release.py.
FROM rust:1.100.1-bookworm
RUN apt-get update \
    && apt-get install -y --no-install-recommends clang lld minisign nodejs \
    && rm -rf /var/lib/apt/lists/*
# The build has the user of Jenkins, which differs between the nodes.
RUN mkdir /src && mkdir --mode 1777 /cache /out && git config --system safe.directory /src
