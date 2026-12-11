# U3.13 notes: the live C3 run is an operator follow-up

- **No live stack at build time.** Nothing answered on `127.0.0.1:8080` and no
  VPS standby was reachable (`linux.log`). The committed `summary.json` is
  from a fakes run (`"source": "fakes"`, `"pass": false`); its
  `image_digests` entry is the fake docker's placeholder, not a real image.
  It was produced with the test fixture config and the fakes copied into a
  temp dir (as `test.sh` `setup` does, scenario `patch_sleep=0.2`), then
  `bash ops/bench/c3/run.sh --config <tmp>/bench.conf --out evidence/g7-c3`.
- **Live run (operator).** Copy `ops/bench/c3/bench.conf.example` to
  `ops/bench/c3/bench.conf` (do not commit it), fill in the stack's ids, body
  files, the bridge bearer file, a read-only `pg_dsn`, and an
  `outage_cmd`/`restore_cmd` pair that cuts and restores the VPS link on this
  host. Then run `bash ops/bench/c3/run.sh` on Linux and through
  `wsl -d Ubuntu -- bash -lc "..."` from pwsh, and commit the live
  `summary.json` and logs here. Every live gate failure becomes
  `defects/D-550.md` onward (`04-lld/03-w3.md` §2, `found_by: U3.13`).
- **Windows shell.** This host has Windows PowerShell 5.1 (`powershell.exe`)
  and no pwsh 7, so `windows.log` was started from `powershell.exe` through
  `wsl -d Ubuntu`, as in `evidence/U1.105/windows.log`.
- **Assumptions the live run should confirm.** `metric_latency` stamps are
  epoch ms (the re-allot rows are picked by `t_alloc_commit IS NOT NULL` and
  `t_commit` inside phase B, since the table has no created-at column and the
  LLD names no re-allot `path` value). The outbox part of the late-DONE check
  counts rows with ids between the pre-outage marker and the first ready after
  recovery; a live run with other outbox traffic may need that window looked at.
