# toolaah-core:test (CR-124, 03-hld-test.md §2): the prod build with
# --features test-clock. Build context: repo root. The final stage is the pinned
# Rust base, so curl (healthcheck), bash and setpriv are present; no other
# runtime is added (NFR-5). Nothing secret and no site.toml is copied in.
FROM rust:1.100.0-trixie@sha256:e84068000361bf3d4a5ba2b7647f62893528b1eb9f847d7a23b493f5ce8ea254 AS build

RUN apt-get update \
 && apt-get install -y --no-install-recommends musl-tools=1.2.5-3.1~deb13u1 \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add x86_64-unknown-linux-musl

WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY .config .config
COPY contracts contracts
COPY crates crates
COPY toolaah-ai-adapter toolaah-ai-adapter
COPY tests/e2e tests/e2e
RUN cargo build --release --locked -p toolaah-core-bin --features test-clock --target x86_64-unknown-linux-musl

FROM rust:1.100.0-trixie@sha256:e84068000361bf3d4a5ba2b7647f62893528b1eb9f847d7a23b493f5ce8ea254

COPY --from=build /src/target/x86_64-unknown-linux-musl/release/toolaah-core-bin /usr/local/bin/toolaah-core-bin

USER 65532:65532
ENTRYPOINT ["/usr/local/bin/toolaah-core-bin"]
