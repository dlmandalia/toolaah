# ops/standby

VPS standby for toolaah (U2.15, M33). Rules: `04-lld/02-w2-standby.md` §2-3, gate G-VPS in
`gates.md`. The standby is Linux PostgreSQL 16 only (same image digest as the primary, B1); there
is no native Windows PostgreSQL.

| file | what it is |
|---|---|
| `check.sh` | Read-only standby check. Prints one `PASS`/`FAIL`/`FLAG`/`INFO` line per check and writes `gvps.json`. |
| `tests/run.sh` | Tests for `check.sh` and `deploy/site/vps/`, with stub `psql`, `pg_test_fsync`, `tailscale` and `uname`. No VPS needed. |
| `.gitattributes` | Keeps LF line endings so the scripts run from a Windows checkout through `wsl`. |

## Choosing the VPS host

Either way `tailscaled` runs as a Windows service on the VPS host (F18) and the same files are used.

1. **WSL2 with nested virtualisation:** Docker Engine inside WSL2 on the VPS (Docker Desktop is not
   supported on Windows Server). Record `nested_virt_confirmed: true` in `gvps.json`.
2. **A separate Linux host:** only if nested virtualisation does not work, and only once Dipen has
   approved it. Record `separate_host_approved_by_dipen: true` in `gvps.json`.

## Placing the files on the VPS

| repo file | on the VPS |
|---|---|
| `deploy/site/vps/site.toml` | `/etc/toolaah/site.toml` (read-only). Edit the host in `db.url` if the PC's tailnet name is not `toolaah-pc`. |
| `deploy/site/vps/postgresql.conf` | `/etc/toolaah/pg/postgresql.conf` in `toolaah-postgres` (read-only). Edit `host=` in `primary_conninfo` the same way. |
| `deploy/site/vps/pg_hba.conf` | `/etc/toolaah/pg/pg_hba.conf` in `toolaah-postgres` (read-only). |

Secret files, one value per file, mode `600`, mounted at `/run/secrets/<name>`
(`deploy/site/common/secret-files.toml`, `deploy/site/common/README.md`):

- `pg_superuser_password` and `pg_repl_password`: needed by the standby role (pg-init).
- `pg_mon_password`: the `toolaah_mon` password, read only by `check.sh` (`db.mon_password_file`).

Check the config before starting:

```bash
python3 -I -B deploy/site/common/check_site.py /etc/toolaah/site.toml
```

Note: `deploy/compose.yaml` (U2.14) still mounts the PC files in the `standby` profile; see
`evidence/U2.15/defects.md` until that is changed.

## Starting the standby

On the VPS, inside WSL2 (or on the separate Linux host), from the checkout:

```bash
docker compose -p toolaah -f deploy/compose.yaml --profile standby up -d --wait
```

pg-init takes a base backup from the primary on first start (slot `slot_vps`,
`application_name=vps`).

## Running check.sh on the VPS

```bash
bash ops/standby/check.sh [--site /etc/toolaah/site.toml] [--out /tmp/toolaah-gvps.json] [--fsync-dir <dir>]
# from Windows:  wsl -d Ubuntu -- bash -lc "cd ops/standby; bash check.sh"
```

- Run it **under load**: start the paced 10 MB upload plus a save burst against the primary first
  and keep it running for the whole check (gates.md G-VPS, NFR-18).
- `--fsync-dir` must be on the disk that holds the Postgres data volume, so `pg_test_fsync`
  measures the WAL disk.
- It connects to the host in `db.url` as `toolaah_mon`, read-only, using the password from
  `db.mon_password_file` through a temporary 0600 passfile. It reads no environment variables.
- Topology comes from `site.toml`: `db.sync_mode = "vps"` checks every name in
  `db.sync_standbys` (slot `slot_<name>`); `async` skips the replication checks; `any1`/`any2`
  are reserved and fail.
- Exit 0 = no `FAIL`, 1 = a `FAIL`, 2 = bad argument, missing site file or missing tool.
  `FLAG` lines (disk write-back cache, commit-wait > 50 ms) do not change the exit code;
  a commit-wait flag must be sent to Lakshmana.

Checks and thresholds (named constants at the top of `check.sh`): primary is PG 16;
`sync_state` is `sync` or `quorum`; idle lag < 1 MB; reply age <= 10 min; slot lag <= 1 GiB;
fsync p50 >= 0.2 ms and p99 <= 10 ms over 20 `pg_test_fsync` runs; `tailscale ping` (20 pings)
direct with no DERP and RTT p99 <= 40 ms; commit-wait = RTT p99 + fsync p99.

## Filling the attestation fields

`check.sh` writes these as `null`; the operator edits the JSON after the run:

| field | set to `true` when |
|---|---|
| `same_city` | the VPS is in the same city as the PC |
| `under_load` | the paced 10 MB upload + save burst ran during the whole measurement |
| `nested_virt_confirmed` | Docker Engine runs in WSL2 on the VPS (host choice 1) |
| `separate_host_approved_by_dipen` | host choice 2, with Dipen's approval (link it in the PR) |
| `disk_plp` | the disk has power-loss protection (needed when any `write back` cache was flagged) |

Set `gate_complete` to `true` only when `measured_pass` is `true`; `same_city`, `under_load` and
one of `nested_virt_confirmed` / `separate_host_approved_by_dipen` are `true`; and `disk_plp` is
`true` (it may be `false` only if no device was flagged `write back`).

## Recording the result

Copy the filled file to `evidence/U2.15/gvps.json` and commit it in a later commit made from the
real VPS run. The factory never commits a `gvps.json`: U2.14 and U2.15 do not merge until G-VPS
passes.

## Tests

```bash
bash ops/standby/tests/run.sh
# from Windows:  wsl -d Ubuntu -- bash -lc "bash ops/standby/tests/run.sh"
```

Needs bash, coreutils, awk and python3 (`tomllib`, `jsonschema`). Not wired into
`factory/checks.sh` or CI; the output is logged in `evidence/U2.15/`.
