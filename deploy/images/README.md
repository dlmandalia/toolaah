# deploy/images (M33, U1.100)

One Dockerfile per image in `03-hld-deploy.md` §1. Every external base image is
pinned by digest (NFR-20, ADR-008). The build context of every Dockerfile is the
repo root, for example `docker build -f deploy/images/toolaah-core/Dockerfile .`.

The images are not built or run in this unit: building, running and wiring them
into `deploy/compose.yaml` is U2.14. The tests here are static (no Docker daemon,
no network).

## Images

|image|base (pinned)|contents|user|
|---|---|---|---|
|`toolaah-postgres`|`postgres:16.16-trixie`|PostgreSQL 16 plus the `toolaah-pg-init` entrypoint. Also the image of the `toolaah-backup` service and of the PC-only one-shot `toolaah-secrets-init`, which have no Dockerfile of their own. CR-214: `/usr/local/bin/check-toolaah-postgres.sh` (the healthcheck; `pg_isready` and `psql` come from the base, `gosu` too) and `/usr/local/bin/toolaah-secrets-init` (from `ops/pc-deploy/secrets-init/`).|starts as root; pg-init drops to `postgres` through `gosu` (CR-214)|
|`toolaah-core`|build `rust:1.100.0-trixie`, final `gcr.io/distroless/static-debian13:nonroot`|static (musl) `toolaah-core-bin` binary only. No shell, no managed runtime. Its healthcheck is the binary itself: `/usr/local/bin/toolaah-core-bin --healthcheck` (CR-214).|`65532:65532`|
|`toolaah-ai-adapter`|build `rust:1.100.0-trixie`, final `node:26.13.1-trixie-slim`|`toolaah-ai-adapter` binary plus `@openai/codex@0.172.0` and `@anthropic-ai/claude-code@2.1.332` (npm, exact versions).|`node`|
|`toolaah-qwen`|`ghcr.io/ggml-org/llama.cpp:server-b12808`|llama.cpp server as published. No model files: they come from the `models` volume.|`65532:65532`|
|`toolaah-wa-bridge`|`node:26.13.1-trixie-slim` (build and final)|the built bridge (`dist/`, production `node_modules`). CR-214: `/usr/local/bin/check-toolaah-wa-bridge.sh` (the healthcheck), `curl` at `/usr/bin/curl` (apt, pinned), and `/var/lib/toolaah/waqueue` owned by `node:node`, so a fresh `waqueue` volume is writable by `node`.|`node`|

Digests, resolve dates and the commands used: `evidence/U1.100/digests.md`.

No Dockerfile has an `ENV` or `ARG` instruction, and none copies `secrets/`,
`site.toml`, site config or credential files (NFR-13, NFR-23, ADR-014). Config
comes from `--config /etc/toolaah/site.toml` via Compose `command:`; secrets are
mounted at `/run/secrets/<name>`. Env inherited from a base image is not ours.
Node appears only in `toolaah-ai-adapter` and `toolaah-wa-bridge` (NFR-5, ADR-013).

## Pin rule

Every external image reference in `FROM`, in `COPY --from=<image>` and in a
Compose `image:` key has the form:

    <name>[:<tag>]@sha256:<64 lowercase hex>

- Exempt: `scratch`, a stage named earlier with `AS` (case-insensitive), and a
  numeric stage index in `COPY --from=`.
- Rejected: a tag-only reference, a bare name, the tag `latest` (even with a
  digest), any reference containing `$` (a build variable), and a malformed
  digest (wrong length, uppercase hex, other algorithm).
- Compose `image:` lines get no exemption, including our own `toolaah-*` images.
- Anything installed by version is pinned exactly (the two CLIs, `musl-tools`, the bridge's `curl`),
  and the word `latest` appears in no Dockerfile.

## pin-check.sh

    bash deploy/images/pin-check.sh <file>...

Plain bash and awk; no Docker, no network; it never writes a file. It reads each
file line by line (a trailing `\r` is ignored), checks `FROM` (skipping flags such
as `--platform=...`, and recording `AS <stage>`), every `--from=` flag of `COPY`,
and every `image:` key (with or without quotes, a list dash or a trailing comment).

|exit|meaning|
|---|---|
|0|every reference is pinned|
|1|at least one unpinned reference; one `<file>:<line>: <reason>` line per offence on stderr|
|2|no arguments (usage on stderr), or a path that is missing, a directory or unreadable (path named on stderr); nothing is checked|

U2.14 and CI can run it on `deploy/compose.yaml` and `deploy/images/*/Dockerfile`.

## Tests

    bash deploy/images/test.sh

Runs `AT-NFR-20-a`, `AT-NFR-5-a`, `images_implements_port_against_mock`,
`images_no_env_no_secrets` and `images_errors_typed_zero_writes`, one `PASS`/`FAIL`
line each. Inputs are in `test-fixtures/`; `test-fixtures/expected-images.txt` is
the image list from `03-hld-deploy.md` §1 (without `toolaah-backup`). On Windows run
it through WSL: `wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/<id>; bash deploy/images/test.sh"`.

## Refreshing a digest

1. Pick the new tag (for example a new `postgres:16.x-trixie`).
2. Resolve its digest from the registry with one of the commands in
   `evidence/U1.100/digests.md` (or `docker buildx imagetools inspect <ref>`,
   `crane digest <ref>`, `skopeo inspect docker://<ref>`). Never type one by hand.
3. Update the `FROM` line (tag and digest) in the Dockerfile.
4. Update the row in `evidence/U1.100/digests.md` (tag, digest, date, command), or
   the later unit's own evidence file.
5. Run `bash deploy/images/pin-check.sh deploy/images/*/Dockerfile` and
   `bash deploy/images/test.sh`.

## Files from other units

These paths are referenced, not created, here. The owning units must provide them
at these paths (or update the Dockerfile in their own PR).

|Dockerfile|path it expects|owner|
|---|---|---|
|toolaah-postgres|`deploy/pg-init/toolaah-pg-init`, an executable copied to `/usr/local/bin/toolaah-pg-init` and used as `ENTRYPOINT`; it starts as root and drops to `postgres`|U1.101|
|toolaah-postgres|`deploy/healthchecks/check-toolaah-postgres.sh` to `/usr/local/bin/check-toolaah-postgres.sh`, and `ops/pc-deploy/secrets-init/toolaah-secrets-init` to `/usr/local/bin/toolaah-secrets-init`, both copied unchanged|U1.103, CR-214|
|toolaah-wa-bridge|`deploy/healthchecks/check-toolaah-wa-bridge.sh` to `/usr/local/bin/check-toolaah-wa-bridge.sh`, copied unchanged|U1.103|
|toolaah-core|`crates/toolaah-core-bin/` (Cargo package `toolaah-core-bin`), built with the workspace files `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.config/`, `contracts/`, `crates/`, `toolaah-ai-adapter/`, `tests/e2e/`; binary `target/x86_64-unknown-linux-musl/release/toolaah-core-bin`|U0.9, U2.01|
|toolaah-ai-adapter|`toolaah-ai-adapter/` (Cargo package `toolaah-ai-adapter`), same workspace files; binary `target/release/toolaah-ai-adapter`|M31 units|
|toolaah-wa-bridge|`toolaah-wa-bridge/` with `package.json`, `package-lock.json` and an `npm run build` that writes `dist/main.js`|wa-bridge units|
|all|a repo-root `.dockerignore` (at least `target/`, `node_modules/`, `secrets/`, `.git/`) so the build context stays small and never carries secrets|U2.14|
