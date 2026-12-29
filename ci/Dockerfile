# What the builds need. clang, lld and node are for ci/worldgen_header_parity.sh, minisign is for ci/release.py.
FROM rust:1.100.1-bookworm
RUN apt-get update \
    && apt-get install -y --no-install-recommends clang lld minisign nodejs \
    && rm -rf /var/lib/apt/lists/*
# The tools of ci/build.sh. A machine without a cache would need eight minutes to compile them.
RUN set -eu; \
    arch=$(uname -m); \
    case "$arch" in \
        x86_64) \
            nextest=4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31; \
            deny=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c; \
            typos=e9f7ad767336661a22b4977e929bdb8fef3d3d1ddb630e0cace651058e762681 ;; \
        aarch64) \
            nextest=991bd6d0abb41769429936b95e3ae3f925e61a6098cc205d73aca3b1bffabe80; \
            deny=7058ed596d0c395c793f8b9da2a5f9c1701bcf80988bead0e3774b30fc15b68d; \
            typos=836dc050ba38f728ec8ed35ecb6d47d2959a8a6a9f22003c2dac0e08e605f7e6 ;; \
    esac; \
    get() { \
        curl --fail --silent --show-error --location --retry 3 --output /tmp/tool "https://github.com/$3"; \
        echo "$2  /tmp/tool" | sha256sum --check --quiet; \
        mkdir /tmp/tools; \
        tar --extract --gzip --file /tmp/tool --directory /tmp/tools; \
        find /tmp/tools -type f -name "$1" -exec install --mode 755 {} /usr/local/bin/ \;; \
        rm -r /tmp/tool /tmp/tools; \
        "$1" --version; \
    }; \
    get cargo-nextest "$nextest" "nextest-rs/nextest/releases/download/cargo-nextest-0.9.154/cargo-nextest-0.9.154-$arch-unknown-linux-gnu.tar.gz"; \
    get cargo-deny "$deny" "EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-$arch-unknown-linux-musl.tar.gz"; \
    get typos "$typos" "crate-ci/typos/releases/download/v1.53.0/typos-v1.53.0-$arch-unknown-linux-musl.tar.gz"
# The build has the user of Jenkins, which differs between the nodes.
RUN mkdir /src && mkdir --mode 1777 /cache /out && git config --system safe.directory /src
