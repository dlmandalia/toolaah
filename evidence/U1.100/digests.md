# U1.100 resolved image digests

Each digest below was read from its registry on 2026-11-27 while building U1.100
(no Docker daemon on the build host, so the registry HTTP API was used directly).
The digest is the multi-arch index digest returned in the `Docker-Content-Digest`
header for the tag. Every `sha256:` value in `deploy/images/*/Dockerfile` appears here.

Resolve commands (`<repo>` and `<tag>` as in each row):

- Docker Hub (`DH`):
  `tok=$(curl -s "https://auth.docker.io/token?service=registry.docker.io&scope=repository:<repo>:pull" | sed -E 's/.*"token":"([^"]+)".*/\1/'); curl -sI -H "Authorization: Bearer $tok" -H "Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json" https://registry-1.docker.io/v2/<repo>/manifests/<tag> | grep -i docker-content-digest`
- GHCR (`GH`):
  `tok=$(curl -s "https://ghcr.io/token?scope=repository:<repo>:pull" | sed -E 's/.*"token":"([^"]+)".*/\1/'); curl -sI -H "Authorization: Bearer $tok" -H "Accept: <same as DH>" https://ghcr.io/v2/<repo>/manifests/<tag> | grep -i docker-content-digest`
- GCR (`GCR`, anonymous):
  `curl -sI -H "Accept: <same as DH>" https://gcr.io/v2/<repo>/manifests/<tag> | grep -i docker-content-digest`

|image|tag|digest|resolved|command|used in|
|---|---|---|---|---|---|
|`postgres`|`16.16-trixie`|`sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a`|2026-11-27|DH, repo `library/postgres`|toolaah-postgres|
|`rust`|`1.100.0-trixie`|`sha256:e84068000361bf3d4a5ba2b7647f62893528b1eb9f847d7a23b493f5ce8ea254`|2026-11-27|DH, repo `library/rust`|toolaah-core, toolaah-ai-adapter (build stages)|
|`gcr.io/distroless/static-debian13`|`nonroot`|`sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5`|2026-11-27|GCR, repo `distroless/static-debian13`|toolaah-core (final stage)|
|`node`|`26.13.1-trixie-slim`|`sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5`|2026-11-27|DH, repo `library/node`|toolaah-ai-adapter (final stage), toolaah-wa-bridge|
|`ghcr.io/ggml-org/llama.cpp`|`server-b12808`|`sha256:535b0b2eb8e184668698ebe8204f86ed5e57825965fc5b81b9992c556822e6b9`|2026-11-27|GH, repo `ggml-org/llama.cpp`|toolaah-qwen|

## Version choices

- **Node LTS:** 26 is the active LTS on 2026-11-27 (`node:lts-trixie-slim` and
  `node:26-trixie-slim` resolved to the same digest as `26.13.1-trixie-slim`).
- **llama.cpp server:** `server-b12808` was the newest `server-b*` build tag on GHCR;
  the moving `server` tag resolved to the same digest.
- **Debian base:** trixie (Debian 13, current stable) for every image, so the
  ai-adapter binary built on `rust:1.100.0-trixie` runs on the trixie Node base.
- **Rust:** `1.100.0`, matching `rust-toolchain.toml`.

## Exact versions installed inside the images

|what|version|source|resolved|
|---|---|---|---|
|`@openai/codex` (npm)|`0.172.0`|`curl -s https://registry.npmjs.org/@openai/codex/latest`|2026-11-27|
|`@anthropic-ai/claude-code` (npm)|`2.1.332`|`curl -s https://registry.npmjs.org/@anthropic-ai/claude-code/latest`|2026-11-27|
|`musl-tools` (Debian trixie apt)|`1.2.5-3.1~deb13u1`|`curl -s https://sources.debian.org/api/src/musl/` (suite `trixie`)|2026-11-27|
