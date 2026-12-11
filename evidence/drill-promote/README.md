# U3.10 promote drill (VPS target) + unclean restart

**Result: `pass: false`, blocked route** (spec Requirement 10). The live drill was not run.

## What was run, where, in what order

On the PC (primary site; WSL2 Ubuntu 24.04 and Windows PowerShell 5.1), at checkout `b6091998`:

1. `check_summary.py` against the empty evidence dir (red) and `--self-test` (`red.log`).
2. Prerequisite probes: `deploy/compose.yaml`, `ops/restart-check.*`, `tools/test-all.*` are on main;
   the VPS does not resolve on the tailnet, Tailscale on the PC is not running, there is no
   `gvps.json`, no `toolaah` compose project runs and every compose image is a placeholder digest
   (`linux.log` §1).
3. `ops/promote.sh --help` and a declined run with the drill config `promote.conf` (exit 4, site.toml
   unchanged) (`linux.log` §2); the same through `ops/promote.ps1` (`windows.log`).
4. `ops/restart-check.sh` and `ops/restart-check.ps1` as shipped: usage, then the drill conninfo
   (fails: no psql on the host, no primary) (`linux.log` §5, `windows.log`).
5. `bash ops/promote/test.sh` (U1.104 fakes, not the drill): all PASS on both sides.
6. `check_summary.py` against `summary.json`: FAIL, as the blocked route requires.

Not run: the promote with `PROMOTE` on the VPS (AT-NFR-10-a), the RPO probe (AT-NFR-8-a) and the
unclean primary restart. There is no reachable standby and no running primary. Both nodes were left as
they were (`final state:` in `linux.log`). No RPO probe script is committed, because there was no
primary to write to or standby to read from.

## Gate results

| gate | result |
|---|---|
| RTO <= 1800 s (AT-NFR-10-a) | not measured (`rto_*_s: null`) |
| 0 acked txns lost (AT-NFR-8-a) | not measured (`acked_txns_*: null`) |
| fenced primary refuses writes until LSN check | not measured (`restart_*: null`) |
| `U3_10_evidence_summary_json_complete` | FAIL (null numbers, no image digests) |

## Re-run the check

```
python3 evidence/drill-promote/check_summary.py evidence/drill-promote
python3 evidence/drill-promote/check_summary.py --self-test
```

## Defects

- [D-520](../../defects/D-520.md): no reachable VPS sync standby (U2.15, M33).
- [D-521](../../defects/D-521.md): the PC primary stack cannot run: placeholder image digests, no
  stack, no psql (U2.14, M33; U1.100).
- [D-522](../../defects/D-522.md): `ops/restart-check.ps1` misreports a missing psql (U2.14, M33).

Changes to `ops/promote.*`: [changes.md](changes.md).
