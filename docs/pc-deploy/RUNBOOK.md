# PC-only stack: start, stop, status, upgrade and rollback (CR-206d)

Five scripts in `ops/pc-deploy/` run the PC-only Compose stack (`deploy/compose.pc-only.yaml`:
`toolaah-postgres`, `toolaah-core`, `toolaah-wa-bridge`) from a recorded image pin. Every command
below is exercised by the self-test at the end of this page.

Related pages, not repeated here:

- [packaging/ROLLBACK.md](../../packaging/ROLLBACK.md): going back to the sheets. `rollback.sh`
  on this page only goes back to the previous toolaah images and database.
- [packaging/CHECKLIST.md](../../packaging/CHECKLIST.md): the go-live checklist.
- [migrate.md](migrate.md): the migration runner and the settings seed, including the first
  install of the database.

## Prerequisites

- Docker with the Compose plugin, on the PC that runs the stack.
- The repo checkout. Run every command from its root, as root (`sudo`), because the default
  folders are under `/var/lib` and `/etc`.
- The site folder `/etc/toolaah`: `secrets/` and `site.toml`, as made by
  `ops/pc-deploy/init-site.sh` (see [init-site.md](init-site.md)). `--secrets-dir` must hold the
  `pg_superuser_password` the running `toolaah-postgres` was initialised with, plus the other
  files `migrate.sh` reads.
- The images built and pinned on this PC: `bash ops/pc-deploy/build-images.sh` writes
  `ops/pc-deploy/pin/images.lock` (see `ops/pc-deploy/pin/README.md`).
- The backup folder `/var/lib/toolaah/backups`, created once: `sudo mkdir -p -m 700
  /var/lib/toolaah/backups`. The state folder is created by the first `start.sh`.

Start and stop the stack only with these scripts. A plain `docker compose -f
deploy/compose.pc-only.yaml up` uses whatever images `build-images.sh` last wrote into the Compose
file, not the recorded pin, and skips the backup and migration.

## Default paths and options

| Option | Default | Scripts |
|---|---|---|
| `--project NAME` | `toolaah` | all five |
| `--compose-file FILE` | `deploy/compose.pc-only.yaml` | all five |
| `--state-dir DIR` | `/var/lib/toolaah/pc-deploy` | all five |
| `--ready-timeout SECONDS` | `300` | `start.sh`, `upgrade.sh`, `rollback.sh` |
| `--secrets-dir DIR` | `/etc/toolaah/secrets` | `upgrade.sh`, `rollback.sh` |
| `--backup-dir DIR` | `/var/lib/toolaah/backups` | `upgrade.sh` |
| `--sql-dir DIR` | `contracts/sql` (the `migrate.sh` default) | `upgrade.sh` |
| `--pin FILE` | none | `start.sh`, `upgrade.sh` |
| `--confirm` | off | `rollback.sh` |

The scripts read no environment variable. An unknown option or an option without its value prints
a `usage:` line and exits 2. Errors are one line on stderr, `<script>: <cause>`.

## Exit codes (all five scripts)

| Exit | Meaning |
|---|---|
| 0 | done |
| 1 | Docker/Compose or another runtime error, or an upgrade/rollback step failed after changes began (`status.sh`: the stack is not all running and ready) |
| 2 | usage or input error: unknown option, missing Compose file, pin, folder or called script, invalid pin |
| 3 | `/readyz` was not 200 within `--ready-timeout` |
| 4 | refused by state: no recorded pin, a `--pin` that differs from the recorded one, no recorded pre-upgrade backup, `--confirm` missing, stack not up for upgrade |
| 5 | `upgrade.sh` only: the pre-upgrade backup failed and nothing was changed |

## The pin and the state folder

A pin is a file in the `images.lock` format of `build-images.sh`: one `<service>
<image>@sha256:<digest>` line per service, `#` comments allowed. It must name every service of the
Compose file and nothing else. Before a script starts, stops or changes anything it checks the pin:
the resolved `docker compose config` must pass `deploy/images/pin-check.sh`, and no digest may be
all zeros. A bad pin exits 2 naming the image.

The scripts never edit the Compose file or the pin. Each run turns the recorded pin into a
temporary Compose override that sets every service's `image:`, and calls
`docker compose -p <project> -f <compose file> -f <that override>`.

The state folder (`/var/lib/toolaah/pc-deploy`, mode 700) holds:

| File | Written by | Content |
|---|---|---|
| `current.pin` | `start.sh` (first start), `upgrade.sh`, `rollback.sh` | a byte copy of the pin in use |
| `previous.pin` | `upgrade.sh`; removed by `rollback.sh` | the pin before the last upgrade |
| `pre-upgrade-backup` | `upgrade.sh`; removed by `rollback.sh` | one line, the absolute backup folder |

Pins are copied, never used in place, because `build-images.sh` overwrites
`ops/pc-deploy/pin/images.lock` on every run. Every write goes to a temp file in the same folder
and is then renamed, so no file is ever half-written.

## Start

```bash
sudo bash ops/pc-deploy/start.sh --pin ops/pc-deploy/pin/images.lock   # first start
sudo bash ops/pc-deploy/start.sh                                       # every later start
```

The first start records the pin as `current.pin` and prints `start: recorded pin ...`. Later
starts use `current.pin`; a `--pin` with different content exits 4 with `use upgrade.sh to change
the pin`. The script runs `docker compose up -d`, then asks `GET /readyz` of `toolaah-core:8080`
from inside `toolaah-postgres` every 2 s until it is 200 (`start: ready (readyz: 200)`) or
`--ready-timeout` has passed (exit 3 with the last result, for example `connection refused` or
`http 503`). On a stack that is already up and ready, no container is recreated or restarted.

## Stop

```bash
sudo bash ops/pc-deploy/stop.sh
```

Runs `docker compose stop` and prints `stop: stopped; volumes kept`. It never removes a container,
a network or a volume, so the database and the WhatsApp queue stay on their volumes. Stopping a
stopped stack exits 0. With no `current.pin` it exits 4.

## Status

```bash
sudo bash ops/pc-deploy/status.sh
```

Read-only: it starts, stops and writes nothing. It prints one line per service,
`<service> <state> <image from current.pin>` (state `running`, `exited`, `missing` or another
Docker state), then `readyz: 200` or `readyz: <result>` from one probe. Exit 0 only when every
service is running and `/readyz` is 200; otherwise exit 1 (4 when no pin is recorded).

## Upgrade

After `build-images.sh` has written a new `images.lock`:

```bash
sudo bash ops/pc-deploy/upgrade.sh --pin ops/pc-deploy/pin/images.lock
```

The stack must be up (`toolaah-postgres` running). In this order it:

1. checks both pins and the stack (exit 2 or 4, nothing changed);
2. takes a backup with `ops/pc-backup/backup.sh` into `--backup-dir` and prints
   `upgrade: pre-upgrade backup <folder>`. If that fails it exits 5 with
   `upgrade: step backup failed; nothing changed`;
3. records `previous.pin` (the old `current.pin`) and `pre-upgrade-backup`;
4. runs `ops/pc-deploy/migrate.sh` (with `--sql-dir` when given), showing its output;
5. replaces `current.pin` with a copy of the new pin;
6. runs `docker compose up -d`, which recreates the containers whose image changed;
7. waits for `/readyz` 200 and prints `upgrade: done, ready (readyz: 200)`.

If step 4, 5, 6 or 7 fails, it prints `upgrade: step <name> failed` and the exact rollback command
with this run's `--project`, `--compose-file`, `--state-dir` and `--secrets-dir`, and exits 1 (3
when not ready in time). It does not roll back by itself. `core` keeps running during the backup,
so writes made between the backup and the switch are in the window a rollback moves to the archive.

`backup.sh`, `migrate.sh` and `restore.sh` run in a throwaway container made from the image of the
running `toolaah-postgres`, on its network, as the calling user, with the repo and
`--secrets-dir` mounted read-only (and the backup folder where needed). They connect over TCP as
`postgres` to `toolaah-postgres:5432`. The lifecycle scripts never read a secret file; they pass
only the folder path.

## Rollback

```bash
sudo bash ops/pc-deploy/rollback.sh             # shows what would happen, changes nothing, exit 4
sudo bash ops/pc-deploy/rollback.sh --confirm
```

Warning: a rollback takes the database back to the pre-upgrade backup. Everything written to
`toolaah` since that backup (bookings, deliveries, messages) is moved to an archive database
`toolaah_pre_rollback_<UTC yyyymmddThhmmssZ>` and is no longer used by toolaah. The archive is
never dropped; nothing on this page removes it.

It needs `previous.pin` and `pre-upgrade-backup` from an upgrade (otherwise exit 4,
`no recorded pre-upgrade backup`), and refuses with exit 1 when a database `toolaah_rollback` is
left over from an earlier attempt. Without `--confirm` it prints the backup folder, the archive
name and the previous pin, then exits 4. With `--confirm` it prints the same lines and:

1. stops `toolaah-core`;
2. restores the backup with `ops/pc-backup/restore.sh` (checksums first) into a new database
   `toolaah_rollback`; on failure `rollback: step restore failed; toolaah database unchanged`;
3. in one transaction, refused while another session is connected, renames `toolaah` to the
   archive name and `toolaah_rollback` to `toolaah`, and prints the archive name;
4. makes `current.pin` the previous pin and removes `previous.pin` and `pre-upgrade-backup`, so a
   second rollback is refused;
5. runs `docker compose up -d` and waits for `/readyz` 200
   (`rollback: done, ready (readyz: 200); archive database <name>`).

If step 2 fails, `toolaah-core` stays stopped on the unchanged database: run `start.sh` to bring it
back.

## Database login on the production stack

The DB runner logs in as `postgres` over TCP from the project network. The `pg_hba` rules in
`deploy/compose.pc-only.yaml` (CR-206b) allow `postgres` only over the local socket, so on the
production stack `upgrade.sh` stops at the backup with exit 5 and nothing changed, and
`rollback.sh --confirm` stops at the restore with `toolaah` unchanged. The scripts fail closed
there by design; the `pg_hba` rule belongs to the PC-only Compose file, not to these scripts.

## Self-test

```bash
bash ops/pc-deploy/test-lifecycle.sh          # Linux
wsl bash ops/pc-deploy/test-lifecycle.sh      # Windows, from the checkout folder (WSL2)
```

It needs only Docker, bash and coreutils. It runs `ops/pc-deploy/test-lifecycle/compose.yaml` as
Compose project `toolaah-pclife-test` with no host port, digest-pinned stand-in images
(`postgres:16` and busybox `httpd` serving `/readyz`) and synthetic secrets, state and backups in
a temp folder, and runs the real `migrate.sh`, `backup.sh` and `restore.sh`. It prints `PASS` or
`FAIL` per case, ends with `test: all cases passed`, and removes its own project's containers,
network and volume on exit. Evidence: `evidence/CR-206d/`.
