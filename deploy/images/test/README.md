# Test-stack images (CR-124, 03-hld-test.md §2)

Test-only Dockerfiles for `compose.test.yml --profile full`. The prod
Dockerfiles in `deploy/images/toolaah-*/` are not used or changed here. Every
file has the repo root as build context, no `ARG` or `ENV`, copies no secret or
`site.toml`, runs as a non-root `USER`, and pins every base by a digest already
in `evidence/U1.100/digests.md` (`deploy/images/pin-check.sh` passes on them).

| image | Dockerfile | differs from prod |
|---|---|---|
| `toolaah-core:test` | `toolaah-core.Dockerfile` | built with `--features test-clock`; the final stage is the pinned `rust:1.100.0-trixie` base instead of distroless, so the `curl` healthcheck, `bash` and `setpriv` (the Compose secret-copy step) are there. No Node (NFR-5). |
| `toolaah-wa-bridge:test` | `toolaah-wa-bridge.Dockerfile` | `npm run build`, which keeps `dist/fake` (the CR-123 test listener and fake clock); `/var/lib/toolaah/waqueue` is created owned by `node` so the `waqueue_t` volume is writable. Entry point stays `node /app/dist/main.js`. |
| `toolaah-ai-adapter:test` | `toolaah-ai-adapter.Dockerfile` | same build and final stage as prod. Prompts come from a read-only mount of `./prompts`. |
| `toolaah-gowa-stub:test` | `toolaah-gowa-stub.Dockerfile` | the GOWA stub (`toolaah-gowa-stub/`) on the pinned `node:26.13.1-trixie-slim` base instead of unpinned `node:22-alpine`; sources copied from repo-root paths. |

## Run order

From the repo root:

1. `bash tests/stack-secrets.sh` writes the four dummy `tests/.secrets/pg_*_password`
   files (git-ignored, mode 0600; existing files are kept; no value is printed).
2. `bash deploy/images/test/build.sh` builds the four images and tags them `:test`.
3. `docker compose -f compose.test.yml --profile full up -d --wait` starts the
   Postgres pair, the `toolaah-db-seed` step (every `contracts/sql/NNNN_*.sql`,
   then `tests/site/seed.sql`), then the app services with `tests/site/stack.toml`
   as `site.toml`.
4. `docker compose -f compose.test.yml --profile full down -v` stops it and drops
   its volumes. Touch no other Compose project on the daemon.

`bash deploy/images/test/test.sh` is the static check (no Docker): pins, no
`ARG`/`ENV`/secrets, non-root `USER`, no Node in core, and `tests/stack-secrets.sh`.
The last recorded run is in `evidence/CR-124/`.
