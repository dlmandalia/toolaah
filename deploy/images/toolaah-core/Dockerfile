# toolaah-core (M33, 03-hld-deploy §1): static Rust binary on distroless.
# Build context: repo root. Only the workspace sources are copied in.
# No shell or curl in the final stage: the Compose healthcheck is the binary's own
# probe, toolaah-core-bin --healthcheck (CR-214; GET /readyz on 127.0.0.1:8080).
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
RUN cargo build --release --locked -p toolaah-core-bin --target x86_64-unknown-linux-musl

FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5

COPY --from=build /src/target/x86_64-unknown-linux-musl/release/toolaah-core-bin /usr/local/bin/toolaah-core-bin
# CR-207: the toolaah-ui production build must exist in toolaah-ui/dist first; see toolaah-ui/README.md.
COPY toolaah-ui/dist /usr/local/share/toolaah-ui

USER 65532:65532
ENTRYPOINT ["/usr/local/bin/toolaah-core-bin"]
