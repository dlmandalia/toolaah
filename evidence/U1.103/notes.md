# U1.103 notes for the merger

## toolaah-core distroless gap

`03-hld-deploy.md` §1 and the U1.100 spec make the `toolaah-core` final stage a distroless
static image. It has no bash, no coreutils (`timeout`) and no curl, so
`deploy/healthchecks/check-toolaah-core.sh` cannot run inside that image as it stands. The
script defines and tests the check (`GET /readyz` = 200, 200 ms limit). U2.14 or core-bin must
choose how the probe runs there, for example a probe mode built into the core binary, or a
check run from outside the container. Not solved here.

## Probe tools per image

U1.100 (`deploy/images/**`) is not merged on main at checkout time, so this table is against
its spec (`factory/jobs/114-u1-100-m33-deploy/spec.md`). Gaps are for the merger; no
Dockerfile is changed here.

| image | script | tools needed | provided by the U1.100 image? |
|---|---|---|---|
| `toolaah-postgres` | `check-toolaah-postgres.sh` | bash, `timeout`, `/usr/lib/postgresql/16/bin/pg_isready`, `/usr/lib/postgresql/16/bin/psql` | Yes if the final stage is the Debian `postgres:16` image (bash, coreutils and the client tools at that path). An Alpine base would lack bash and use another bin dir; pass `--bin-dir` then. |
| `toolaah-core` | `check-toolaah-core.sh` | bash, `timeout`, `/usr/bin/curl` | **No.** Distroless static: none of them. See the gap above. |
| `toolaah-ai-adapter` | `check-toolaah-ai-adapter.sh` | bash, `timeout`, `/usr/bin/curl` | **Unknown.** The spec gives a final stage with Node and the CLIs but no base. A full Debian `node` image has curl; `-slim` and Alpine variants do not. U1.100 must add curl or pick a base with it. |
| `toolaah-qwen` | `check-toolaah-qwen.sh` | bash, `timeout`, `/usr/bin/curl` | Likely yes: the upstream llama.cpp server image is Ubuntu-based and installs curl for its own `HEALTHCHECK` on `/health`. Verify on the pinned digest. |
| `toolaah-backup` (reuses `toolaah-postgres`) | `check-toolaah-backup.sh` | bash, `timeout`, `find` (GNU, for `-printf`), `date` | Yes on the Debian `postgres:16` base. |
| `toolaah-wa-bridge` | `check-toolaah-wa-bridge.sh` | bash, `timeout`, `/usr/bin/curl` | **Unknown.** "Node LTS base": full Debian `node:<lts>` has curl; `-slim` and Alpine do not. U1.100 must add curl or pick a base with it. |

All scripts also need the files copied into each image (U1.100) and wired into
`healthcheck:` (U2.14). The postgres role check needs local socket access for `--user`
(`postgres` by default) in `pg_hba.conf` (U1.101 / U2.14).
