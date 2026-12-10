# ops/standby

VPS standby for toolaah (U2.15, M33). Rules: `04-lld/02-w2-standby.md` §2-3, gate G-VPS in
`gates.md`. The standby is Linux PostgreSQL 16 only (same image digest as the primary, B1); there
is no native Windows PostgreSQL.

| file | what it is |
|---|---|
| `check.sh` | Read-only standby check. Prints one `PASS`/`FAIL`/`FLAG`/`INFO` line per check and writes `gvps.json`. |
| `tests/run.sh` | Tests for `check.sh` and `deploy/site/vps/`, with stub `psql`, `pg_test_fsync`, `tailscale` and `uname`. No VPS needed. |
| `gpc-probe.py` | G-PC probe: an isolated PG16 primary + sync standby in containers on the PC, real timings, full teardown. Writes `gpc.json`. |
| `tailnet-forward.sh` | CR-113 PC-side tailnet forward of 8080/5432 to `127.0.0.1`, limited to the standby's address (`--dry-run`, `--remove`). Run by Dipen on the PC host only; see "Tailnet forward on the PC". |
| `tests/forward.sh` | Tests for `tailnet-forward.sh` with a `netsh.exe` stub. No network, no Windows, no real `netsh`. |
| `tests/gpc_json.sh` | Safety checks for the committed `evidence/U2.15/gpc.json`, and that no `gvps.json` is tracked. Never runs the probe. |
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

The standby's `host=toolaah-pc port=5432` works only once the PC forwards 5432 from the tailnet to `127.0.0.1:5432` (a host-side forward, set up outside Compose; CR-101, `deploy/pg/README.md`; steps in "Tailnet forward on the PC (CR-113)" below).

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

## Tailnet forward on the PC (CR-113)

`tailnet-forward.sh` forwards the PC's tailnet address, ports 8080 and 5432, to `127.0.0.1:8080`
and `127.0.0.1:5432` with `netsh interface portproxy` (v4tov4), and adds one Windows Firewall rule,
`toolaah-standby-forward`, that allows those two ports only from the standby's tailnet address.

- Dipen runs this on the PC host. The factory and CI never run it.
- It changes no Tailscale state (it never calls `tailscale`) and no Compose or Postgres file.

Prerequisites, on the PC:

1. A WSL terminal started as Administrator (the script calls Windows `netsh.exe` through WSL
   interop), in the repo checkout.
2. The PC's own tailnet IPv4 address, from `tailscale ip -4` on the PC, and the standby's, from
   `tailscale ip -4` on the VPS. Read both by hand and keep them: `--remove` needs the same two.
3. The IP Helper service (`iphlpsvc`) running: `sc.exe query iphlpsvc` shows `RUNNING`.
4. Windows Firewall inbound default action Block on every profile:
   `netsh advfirewall show allprofiles firewallpolicy` shows `BlockInbound`. The restriction to the
   standby depends on it.

Apply (dry-run first, read the six commands, then the same command without `--dry-run`):

```bash
bash ops/standby/tailnet-forward.sh --pc-ip <pc-tailnet-ip> --standby-ip <standby-tailnet-ip> --dry-run
bash ops/standby/tailnet-forward.sh --pc-ip <pc-tailnet-ip> --standby-ip <standby-tailnet-ip>
```

Apply deletes any earlier entries and the rule first, so running it again leaves one set. It
exits 1 if an add fails, and 2 on a bad argument or when `netsh.exe` is not on `PATH`.

Verify:

1. `netsh interface portproxy show v4tov4` shows exactly two entries: `<pc-tailnet-ip>` 8080 to
   `127.0.0.1` 8080, and `<pc-tailnet-ip>` 5432 to `127.0.0.1` 5432.
2. `netsh advfirewall firewall show rule name=toolaah-standby-forward` shows one rule, inbound,
   allow, TCP, `LocalPort` 8080,5432, with the standby's address as `RemoteIP`.
3. From the standby: `pg_isready -h toolaah-pc -p 5432` reports accepting connections (or
   `psql "host=toolaah-pc port=5432 dbname=toolaah user=toolaah_mon"` connects).
4. From another tailnet device (not the standby): connecting to `<pc-tailnet-ip>` on 8080 and 5432
   is refused or times out.

Rollback (the same two addresses), then run the two `show` commands again; they list no entries
and no rule (`No rules match the specified criteria.`):

```bash
bash ops/standby/tailnet-forward.sh --pc-ip <pc-tailnet-ip> --standby-ip <standby-tailnet-ip> --remove --dry-run
bash ops/standby/tailnet-forward.sh --pc-ip <pc-tailnet-ip> --standby-ip <standby-tailnet-ip> --remove
```

`--remove` ignores entries that are already gone (a note on stderr) and exits 0.

Know before applying:

- The forward has never been applied or tested live. Docker Engine runs inside WSL2, so
  `127.0.0.1:5432` on Windows reaches the container only through WSL's localhost forwarding.
  Verify step 3 is how this is confirmed.
- Forwarded connections reach Postgres from the compose gateway address, which
  `deploy/pg/pg_hba.conf` already allows with `scram-sha-256`. No Postgres file changes.
- Only the standby's address can use 8080 through this forward, so other tailnet users do not reach
  the UI this way.
- If the PC's tailnet address changes, run `--remove` with the old address, then apply with the
  new one.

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

## G-PC (isolated) and G-VPS (deferred)

G-VPS is deferred: there is no same-city VPS host yet, and no tailnet or keys for one. G-PC, an
isolated probe on prediator, replaces the pre-merge G-VPS probe until then.

```bash
python3 ops/standby/gpc-probe.py <out.json>
```

It needs docker and a local `postgres:16` image. It checks the image with `docker image inspect`
before it creates anything and never pulls it (`image_pulled: false` in the output).

Isolation:

- It creates only `gpc-*` resources labelled `toolaah.gpc=<ts>`: its own network, its own two
  volumes, and one port bound to 127.0.0.1 only.
- It tears everything down at the end and writes a leftover check into the JSON (`teardown`,
  `torn_down_clean`).
- It touches no other containers, volumes, networks or ports.

What it proves: a sync standby streaming from the primary, and fsync p99, loopback RTT p99 and
commit latency, idle and under load.

What it does not prove: a same-city VPS, a direct tailnet path, the production toolaah images or
real data.

The committed result, `evidence/U2.15/gpc.json`, is `g_pc_pass: false`: fsync p99 was over 10 ms on
a host saturated by the build factory. It is kept unchanged as real evidence. A re-run on a quiet
host is part of G7/G8; `g_pc_pass` must be `true` from a run on a quiet host before go-live.

## Tests

```bash
bash ops/standby/tests/run.sh
# from Windows:  wsl -d Ubuntu -- bash -lc "bash ops/standby/tests/run.sh"
bash ops/standby/tests/gpc_json.sh
# from Windows:  wsl -d Ubuntu -- bash -lc "bash ops/standby/tests/gpc_json.sh"
bash ops/standby/tests/forward.sh
# from Windows:  wsl -d Ubuntu -- bash -lc "bash ops/standby/tests/forward.sh"
```

Needs bash, coreutils, awk and python3 (`tomllib`, `jsonschema`). Not wired into
`factory/checks.sh` or CI; the output is logged in `evidence/U2.15/` (`forward.sh`, which needs
only bash and coreutils: `evidence/CR-113/`).
