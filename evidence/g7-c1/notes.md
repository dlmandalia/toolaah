# U3.11 notes: G7 C1 live run is an operator follow-up

- **No live stack at build time:** no toolaah core with a VPS standby
  (`db.sync_mode = vps`) was reachable from the build host (nothing answered on
  `127.0.0.1:8080`). `summary.json` here comes from a fakes run
  (`"source": "fakes"`, `"pass": false`); its numbers show the bench logic, not
  the product. `linux.log` and `windows.log` show `test.sh` (all PASS) and the
  `run.sh` attempts on both OSes.
- **Operator follow-up:** on the target stack, copy
  `ops/bench/c1/bench.conf.example` to `ops/bench/c1/bench.conf` and fill it in:
  - `save_path` and `save_body_file`: a trade on that stack and a `TradePatch` body.
  - `upload_file`: a real 10 MB Path B allotment sheet. The generated random
    file is not a valid xlsx, so the server is expected to reject it.
  - `pg_dsn`: a read-only role on the primary that can read
    `pg_stat_replication`, `outbox` and `msg_claim`.
  - `outage_cmd` / `restore_cmd`: cut and restore the primary to VPS link on
    that host only.
  - `images`: the deployed image names.

  Then run `bash ops/bench/c1/run.sh` (Linux) and the pwsh `wsl` command from
  `ops/bench/c1/README.md` (Windows), keep the stdout as `linux.log` /
  `windows.log`, and commit the live `summary.json`.
- **Defects:** each failing check in the live run becomes `defects/D-530.md`,
  `D-531.md`, ... in the `04-lld/03-w3.md` §2 format (`found_by: U3.11`). None
  were filed in this round because no live run took place.
- **`ops/bench/common` (U2.18)** is on `main` now, but its `bench_rss` tool
  runs its own G7 mix and has no outage, recovery or commit-wait hooks, so
  this bench does not call it.
