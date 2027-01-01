# CR-214 evidence: the PC-only stack boots clean (#1006, #1000)

Host: WSL2 Ubuntu 24.04 on the Windows PC (the Windows host per the factory rules), Docker
29 with the containerd image store, Docker Compose 2.40.3, no buildx. All measurements are
real runs on 2026-12-31 (UTC).

| File | What |
|---|---|
| `build-images.log` | full output of `bash ops/pc-deploy/build-images.sh` (plain `docker build`, exit 0); its `image:` lines and `ops/pc-deploy/pin/images.lock` are committed as written |
| `images.log` | contents of each pinned image: the healthcheck files in `/usr/local/bin`, `curl`, `waqueue` owned by `node`, core's `--healthcheck` exiting 1 with nothing listening, `docker buildx` absent |
| `run.sh` | the driver of the isolated run below |
| `run.log` | every `CHECK PASS/FAIL` line of the last run, in order |
| `steps/NN-<step>.log` | each step's commands and full output |
| `containers/<service>.log` | `docker logs` of the four containers at the end of the run |
| `self-tests.log` | the repo self-tests (pg-init, healthchecks, images, secrets-init, init-site, pin, site, pc-deploy, lifecycle, switch-back, pc-backup) |

## Isolated run

`bash evidence/CR-214/run.sh HEAD`: a `git clone` of the branch in a `mktemp -d` folder (not
changed by the run), Compose project `toolaah-cr214-<random>`, fresh volumes, its own state and
backup folders, `init-site.sh` with its default `--dir` (the clone's `deploy/site/pc-single`),
synthetic `sheets_sa.json` and `smtp_password`, no WhatsApp (no gowa service; `outbound_enabled =
false`). The core port is the Compose file's `127.0.0.1:18080`, checked free at run time
(`01-preflight.log`). At the end the project is removed with `down -v` and the clone deleted.

Last run: 0 failed checks (`run.log`). In order:

1. Preflight and `init-site.sh`: host secrets `700`/`600`, owned by the operator; the clone has
   no git change.
2. First install: `toolaah-postgres` alone becomes `healthy`; `db-run.sh pc-deploy/migrate.sh`
   and `db-run.sh pc-deploy/seed-settings.sh` exit 0.
3. `start.sh --pin` exits 0. `docker compose ps`: postgres, core and bridge `(healthy)`,
   `toolaah-secrets-init` `Exited (0)`. `status.sh` exits 0. `GET http://127.0.0.1:18080/readyz`
   is 200; only core publishes a port, on 127.0.0.1. Core's log has no exit-4 line and core never
   restarted.
4. Postgres: every `postgres` process runs as the user `postgres` (PID 1 included);
   `SHOW listen_addresses` is `127.0.0.1,172.31.101.10` and `SHOW hba_file` is
   `/etc/toolaah/pg/pg_hba.conf`. Core's sessions are `toolaah_app` (and `toolaah_mon` for its
   monitor pool), never `postgres`. A TCP login as `postgres` without a password is refused.
   `SHOW max_wal_senders` is `0`, and a logical-replication login (`replication=database`) as
   `postgres` with its password from the project network is refused (`number of requested
   standby connections exceeds max_wal_senders (currently 0)`, ADR-052 addendum).
5. Secrets: core's `/run/secrets` (volume `core-secrets`, read-only) holds exactly its five files,
   each `400 65532:65532`; the bridge's holds only `core_bridge_token`, `400 node`; Postgres sees
   only `pg_superuser_password`.
6. `db-run.sh pc-backup/backup.sh` and `db-run.sh pc-backup/restore.sh --target-db
   toolaah_cr214_restore` exit 0, with equal row counts in all 56 tables.
7. `upgrade.sh` (backup, migrate, switch, ready) exits 0; `rollback.sh --confirm` (restore,
   swap, start) exits 0 and `/readyz` is 200 again.
8. `stop.sh` / `start.sh`, then `docker compose restart`: all healthy again, the row counts and a
   marker row are unchanged, and the bridge can write its queue dir.
9. Unhealthy is reported: with Postgres stopped, core turns `unhealthy`
   (`toolaah-core-bin: healthcheck: http status 503`); with `/var/lib/toolaah/waqueue` mode 555,
   the bridge turns `unhealthy` (`check-toolaah-wa-bridge.sh: queue not writable`). Both are
   `healthy` again afterwards.
10. Secret grep: 7 secrets checked (the five from `init-site.sh` plus the two synthetic ones),
    0 hits in `evidence/CR-214/` (`steps/98-secret-grep.log`). Teardown: 0 containers, 0 volumes.

## Findings outside CR-214

- **Core does not recover from a Postgres-only restart.** After `docker compose stop` / `start`
  of `toolaah-postgres` alone, a running core keeps logging `ack_gate: replication read failed:
  ... got 0 bytes at EOF`, `/readyz` stays 503 and the healthcheck keeps it `unhealthy`
  (`steps/12-unhealthy.log`, `NOTE` line). Restarting core fixes it; restarting the whole stack
  (step 8) is not affected. The probe reports the real state; the reconnect is core runtime
  code outside this issue's `owned_paths`.
- **`compose-rules.sh deploy/compose.yaml` fails on `origin/main` already**: it reports the
  bind mounts `./pg/postgresql.conf` and `./pg/pg_hba.conf` of `toolaah-postgres` (NFR-15). The
  spec forbids changing `deploy/compose.yaml`, and the rule change allowed by R20 covers only the
  two secret volumes, so this still fails; see `build.md`.
