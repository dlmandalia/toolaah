# U3.21 restore drill: latest full + WAL, and one PITR

**Result: `pass: false`, blocked route** (spec Requirement 10). No restore ran: there is no real
U2.24 backup or marked event, no reachable standby, and no drill host with pgBackRest and PG16.

## Host, image and order of steps

Planned: on a host with pgBackRest and the PG16 binaries, a throwaway container from the
standby's `toolaah-postgres` image digest (`--memory=4g`, its own empty volume at
`/var/lib/toolaah-restore-drill`), running `deploy/restore-drill/restore-drill.sh` as on main with
[drill.conf](drill.conf) (paths only; `secret_dir` is a mode-700 dir outside the repo).

Run on the PC (primary site; WSL2 Ubuntu 24.04 and Windows PowerShell 5.1), in this order:

1. `check_summary.py` against the evidence dir before `summary.json` existed (red), then
   `--self-test` ([red.log](red.log)).
2. Prerequisite probes ([linux.log](linux.log) §1): `deploy/restore-drill/`, `ops/backup-run/`,
   `deploy/backup/` and `tools/test-all.*` are on main; `evidence/U2.24/` is a stub run with no
   `vps/04-mark.json`; no pgBackRest, `psql`, `pg_ctl` or PG16 binaries; no U2.24 secret files;
   the standby does not resolve and Tailscale reports `NoState`; `toolaah-postgres` is a
   placeholder digest.
3. U1.106 secret/config assumption against U1.105 as shipped (§2).
4. Secret include dir: not built, there are no secret files to build it from (§3).
5. `capture_reference.sh` as committed (§4): stops at `psql not found`; no reference files.
6. `restore-drill.sh --drill both`, then `--drill pitr` on its own (§5): both exit 10 `CONFIG`
   (no reference file), `target touched: no`, no summary file.
7. `bash deploy/restore-drill/test.sh` (U1.106 fakes, not the drill; §6) and
   `bash tools/test-all.sh` (§7): exit 1 with `coverage`, `pg`, `cov-hot` and `holdout` failing
   and `coverage-gate` (89.99%) and `ui` passing. This branch changes no code, and those failures
   are not a drill prerequisite, so no D-58x is filed for them. Per-test holdout lines are filtered
   out by the logged command.
8. `final state:`, [secret_scan.sh](secret_scan.sh) (`secret scan: 0 matches`; no secret file was
   readable on this host), `summary.json` and the check run (end of `linux.log`).
9. [windows.log](windows.log): the U1.106 suite through `wsl`, the check's `--self-test` and the
   check run, from Windows PowerShell. `tools\test-all.ps1` was not run: its `ui` step runs
   `npm ci` in the shared worktree (it would replace the Linux `node_modules`), and the host has no
   Windows `cargo`.

## How the reference values are captured

[capture_reference.sh](capture_reference.sh) runs only `SELECT`s inside `BEGIN READ ONLY` and
`pgbackrest info`:

- `reference-latest.txt`, on the standby right before the drill: `ledger_head` `last_seq` and
  `encode(last_hash,'hex')`, `rows.<t>` = `count(*)` for every base table in `public`, and
  `flush_lsn` = `pg_stat_replication.flush_lsn` for `application_name='vps'` on the primary. The
  standby `pg_last_wal_replay_lsn()` and the newest backup label and stop time are `#` comments.
- `reference-pitr.txt`, from `evidence/U2.24/vps/04-mark.json`: `target_name` = `name`,
  `flush_lsn` = `primary_lsn`, `ledger_last_seq` = `max(seq)` of standby events with
  `at <= time_utc` and its hash (0 and 32 zero bytes if none), `rows.event` = that seq, and every
  other table only when the standby head is still at that seq.
- `capture_reference.sh --recheck --standby <conninfo>` after the drill re-reads `ledger_head` and
  exits 1 when it moved (stale latest reference: re-capture and re-run).

## U1.106 "Assumptions for U3.21"

| assumption | result |
|---|---|
| Throwaway local instance only, not `compose.test.yml --profile db` | Confirmed: `drill.conf` targets its own dir in a throwaway container |
| PITR target is a named restore point (`--type=name`) | Confirmed against U2.24 as shipped: `ops/backup-run/run.sh` marks with `pg_create_restore_point` and writes `name` to `04-mark.json` |
| Reference values come from files, not queried by the drill | Confirmed: `capture_reference.sh` writes the files the drill reads |
| Backup label parsed from the last `backup: <label>` line of `pgbackrest info` | Unconfirmed: no real pgBackRest or repo ([D-580](../../defects/D-580.md), [D-581](../../defects/D-581.md)) |
| Secrets only through `--config-include-path=<secret_dir>` with mode-600 `*.conf` | Contradicted: U1.105 renders one config holding the secrets ([D-582](../../defects/D-582.md)) |
| RTO per drill, `info` to end of `checks`, capped at 1800 s | Confirmed: matches the 03-w3 §3 gate; not measured ([D-580](../../defects/D-580.md)) |
| "Live row counts" = tables in the reference file | Confirmed: the latest reference lists every base table in `public` |
| "0 acked txns missing" = replay LSN >= reference `flush_lsn`; PITR uses the mark LSN | Confirmed: `reference-pitr.txt` takes `flush_lsn` from the mark `primary_lsn` |
| Checks over a private unix socket with a drill-owned `hba_file` | Unconfirmed against a real restored PG16 ([D-581](../../defects/D-581.md)) |
| On `both`, a failed `latest` stops the run | Confirmed by the U1.106 suite (`linux.log` §6, `windows.log`) |
| Exit codes are fixed | Confirmed: the real runs exit 10 `CONFIG` with the documented message (`linux.log` §5) |
| Real pgBackRest accepts a `pg1-path` holding only the marker (no `--delta`) | Unconfirmed: no real pgBackRest ([D-581](../../defects/D-581.md)) |
| Port check (`/var/run/postgresql`, `/tmp`, `localhost`) covers the primary and standby sockets | Unconfirmed: no drill host ([D-581](../../defects/D-581.md)) |

## Gate results

| gate | latest | pitr |
|---|---|---|
| `ledger_head` seq and hash match the standby | not measured (`null`) | not measured (`null`) |
| row counts match the standby | not measured (`rows: null`) | not measured (`rows: null`) |
| 0 acked txns missing vs standby `flush_lsn` | not measured (`null`) | not measured (`null`) |
| RTO <= 1800 s (NFR-10) | not measured (`total_s: null`) | not measured (`total_s: null`) |
| `drill_exit` | 10 `CONFIG` | 10 `CONFIG` |
| `U3_21_evidence_summary_json_complete` | FAIL (null numbers, no image digests) | |

## Re-run the check

```
python3 evidence/restore-drill/check_summary.py evidence/restore-drill
python3 evidence/restore-drill/check_summary.py --self-test
```

## Defects

- [D-580](../../defects/D-580.md): no real U2.24 backup run, marked event or secret files (U2.24, M34).
- [D-581](../../defects/D-581.md): no reachable standby and no pinned standby PG image or drill host
  tools (U2.15, M33; images U2.14).
- [D-582](../../defects/D-582.md): the drill's secret/config shape does not match U1.105 (U1.106, M34).
