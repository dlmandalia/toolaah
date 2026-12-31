# CR-210 defects: the PC-only stack does not boot from a clean state

The evidence run (`bash ops/pc-e2e/run.sh` at `1b959e9d`, clean tree, WSL2 Ubuntu 24.04,
2026-12-31) stops at step `boot`. `summary.json` has `preflight: pass`, `boot: fail`, and
`not_run` for `ui` through `restart`. `teardown` passes, with 0 containers and 0 volumes left. Every
cause is outside `ops/pc-e2e/**` and `evidence/CR-210/**`, so this job does not fix any of them
(spec, Out of scope).

## In the evidence run

| # | Step | Observed (`steps/02-boot.log`, `containers/*.log`) | Expected | Owner |
|---|---|---|---|---|
| 1 | boot | `start.sh` exits 1: `docker compose up failed: dependency failed to start: container toolaah-pce2e-toolaah-postgres-1 is unhealthy`. `toolaah-postgres` is `restarting exit=19`, with `initdb: error: cannot be run as root` and `toolaah-pg-init: initdb failed for data dir /var/lib/postgresql/data` on every start. `toolaah-core` is never started (`created`). | On an empty `pgdata` volume, `toolaah-pg-init` runs `initdb` as the `postgres` user (its header says it drops to that user "as the base image entrypoint does"), and `toolaah-postgres` comes up | `deploy/pg-init/toolaah-pg-init` (U1.101, M33), run as root by `deploy/compose.pc-only.yaml` (#992) |
| 2 | boot | `toolaah-wa-bridge` is `restarting exit=2` with `toolaah-wa-bridge: start failed: storage EACCES`. The new `waqueue` volume is owned by root, and the image runs as `node` with no `/var/lib/toolaah/waqueue` to copy ownership from. | The bridge can write its queue on a fresh `waqueue` volume | `deploy/images/toolaah-wa-bridge/Dockerfile` / `deploy/compose.pc-only.yaml` (#992) |
| 3 | boot | Every `healthcheck:` in `deploy/compose.pc-only.yaml` runs `/usr/local/bin/check-toolaah-{postgres,core,wa-bridge}.sh`. None of the three images contains that file: `/usr/local/bin` of `toolaah-postgres` and `toolaah-wa-bridge` holds no `check-*`, and `toolaah-core` holds only `bin/toolaah-core-bin` (distroless, no shell). So `toolaah-core`'s `depends_on: condition: service_healthy` can never be met, even once #1 is fixed. | Each healthcheck command exists in its image, so a healthy service is reported healthy | `deploy/compose.pc-only.yaml` and `deploy/images/*/Dockerfile` (#992; scripts in `deploy/healthchecks/`) |

## Found after #1 to #3, in a diagnostic run (not the evidence)

To find out whether more defects sit behind #1 to #3, and to check that the driver's later steps
work, I made one more run, by hand. It was a scratch copy of `run.sh`, kept outside the repo and
never committed, against its own throwaway clone. In that clone it changed only
`deploy/compose.pc-only.yaml` and the secret modes. It set `user: postgres` on `toolaah-postgres`
and `user: root` on `toolaah-wa-bridge`. It turned the healthchecks off and set `depends_on` to
`service_started`. It passed `-c hba_file=/etc/toolaah/pg/pg_hba.conf -c listen_addresses=*`
after `--` to `toolaah-pg-init`, added a `host all postgres 172.31.101.0/24 scram-sha-256` rule,
and made the secret files mode 644.

With those changes, all nine steps passed: boot, UI, import, both WhatsApp modes, backup and
restore with equal counts and ledger head, restart with an identical snapshot, and teardown to 0
containers and 0 volumes. The secret grep found 0 hits. None of those changes is in this branch.
These are the defects each change works around:

| # | Step | Observed | Expected | Owner |
|---|---|---|---|---|
| 4 | boot | `toolaah-pg-init` execs `postgres -D <data>` without the mounted `/etc/toolaah/pg/postgresql.conf` or `pg_hba.conf` (Compose `command:` passes only `--config`). Postgres logs `listening on IPv4 address "0.0.0.0"`, and the initdb `pg_hba.conf` (loopback only) applies, so core gets `no pg_hba.conf entry for host "172.31.101.3", user "toolaah_app"` and retries forever. | The Compose configs `postgresql_conf` and `pg_hba_conf` are the ones in effect | `deploy/pg-init/toolaah-pg-init` / `deploy/compose.pc-only.yaml` (#992) |
| 5 | boot, backup_restore | With #4 fixed, the Compose `pg_hba` allows `postgres` only over the local socket (`peer`). `migrate.sh`, `seed-settings.sh`, `backup.sh` and `restore.sh` connect as `postgres` over TCP from the project network, as `db_run` in `upgrade.sh` does, and get `no pg_hba.conf entry for host "172.31.101.4", user "postgres"`. `docs/pc-deploy/RUNBOOK.md` ("Database login on the production stack") already says so. | The documented way to run the four DB scripts against the PC-only stack can log in | `deploy/compose.pc-only.yaml` `pg_hba_conf` (#992) or the runner in `ops/pc-deploy/*` (#994) |
| 6 | boot | `init-site.sh` makes the secrets mode 600, owned by the user who runs it. Compose `secrets:` with `file:` bind-mounts them with that mode, and `toolaah-core` runs as `65532:65532`, so it cannot read `/run/secrets/pg_app_password`. A `--user 65532:65532` container reading an `init-site.sh` secret gets `Permission denied`. Postgres hits the same problem once #1 is fixed by running as `postgres`. | The services can read their secrets as made by `init-site.sh` | `ops/pc-deploy/init-site.sh` (#993) / `deploy/compose.pc-only.yaml` (#992) |

## Handled by the driver, not defects

These are recorded in `ops/pc-e2e/README.md`:

- `init-site.sh` does not make `sheets_sa.json` or `smtp_password`, which the Compose file
  mounts. `docs/pc-deploy/init-site.md` tells the operator to add them by hand, so the driver
  writes synthetic ones.
- The Compose file reads its site folder from `./site/pc-single` next to itself. The driver runs a
  throwaway clone in which that path is a symlink to the `init-site.sh --dir` output.
- The core port is the Compose file's `127.0.0.1:18080`; preflight checks that it is free.
- The spec's booking (`b 10 kg 7500` in the direct chat of `919800000001@s.whatsapp.net`) cannot
  save a trade in the merged core. Direct messages go to the pending-delivery report, and
  bookings are taken only in the LKS Bullion group with the party in the text. The driver books
  `10 peti Example A` and `5 peti Example A` from the same fixture contact in the seed's group
  JID. In the diagnostic run, each saved one trade for `EXA`. In outbound mode the stub got one
  👀 and one 👍 for the message, and nothing else.
