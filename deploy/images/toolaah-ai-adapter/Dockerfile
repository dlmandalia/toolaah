# toolaah-ai-adapter (M33, 03-hld-deploy §1): Rust adapter binary plus the Codex
# and Claude CLIs (ADR-013 allows Node here for the CLIs). Build context: repo
# root. CLI credentials are mounted secrets and caches live on the ai-cli-home
# volume; nothing secret is copied in.
FROM rust:1.100.0-trixie@sha256:e84068000361bf3d4a5ba2b7647f62893528b1eb9f847d7a23b493f5ce8ea254 AS build

WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY .config .config
COPY contracts contracts
COPY crates crates
COPY toolaah-ai-adapter toolaah-ai-adapter
COPY tests/e2e tests/e2e
RUN cargo build --release --locked -p toolaah-ai-adapter

FROM node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5

RUN npm install -g --omit=dev @openai/codex@0.172.0 @anthropic-ai/claude-code@2.1.332 \
 && npm cache clean --force

COPY --from=build /src/target/release/toolaah-ai-adapter /usr/local/bin/toolaah-ai-adapter

USER node
ENTRYPOINT ["/usr/local/bin/toolaah-ai-adapter"]
