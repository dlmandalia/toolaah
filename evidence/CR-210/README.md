# CR-210 evidence: PC-only clean-state end-to-end run

Issue #975; NFR-8, NFR-15. The driver is `ops/pc-e2e/run.sh`; see `ops/pc-e2e/README.md` for what
each step proves, the isolation rules and the exit codes.

## Result

One real, full run of `bash ops/pc-e2e/run.sh` on the WSL2 host (Linux 6.6 WSL2, Ubuntu 24.04),
from a clean tree at `1b959e9d`, on 2026-12-31. It exits 1. Step `boot` fails because
`toolaah-postgres` cannot initialise a fresh volume: `initdb` refuses to run as root, and
`start.sh` exits 1. The later steps are `not_run`, and teardown leaves 0 containers and 0
volumes. The causes are in dependencies and are listed in `defects.md`, along with three more
defects that sit behind them.

```bash
python3 -I -c "import json;print({k:v['result'] for k,v in json.load(open('evidence/CR-210/summary.json'))['steps'].items()})"
# {'preflight': 'pass', 'boot': 'fail', 'ui': 'not_run', 'import': 'not_run', 'wa_shadow': 'not_run',
#  'wa_outbound': 'not_run', 'backup_restore': 'not_run', 'restart': 'not_run', 'teardown': 'pass'}
```

## Files

| Log | Command | What it proves |
|---|---|---|
| `run.log` | `bash ops/pc-e2e/run.sh` (all stdout and stderr) | the full run. It holds the commit and its clean-tree flag, the OS, and the other stacks' `docker ps --format '{{.Names}}'` lists before and after, which are equal (`summary.json` `other_containers.same: true`). Each step log is copied into it. The run exits 1 |
| `steps/01-preflight.log` | preflight inside `run.sh` | all 12 dependency paths and the tools are present, `toolaah-pce2e` has 0 containers and 0 volumes, subnet `172.31.101.0/24` and `127.0.0.1:18080` are free |
| `steps/02-boot.log` | `init-site.sh --dir`, `build-images.sh`, `start.sh --pin --project toolaah-pce2e --state-dir` | `init-site.sh` and `build-images.sh` exit 0, with the three pins. `start.sh` exits 1 (`toolaah-postgres ... is unhealthy`). The state of each service and its last log lines are included. Core's state is `created`, so its exit code is not 4 (it never ran) |
| `steps/03-teardown.log` | `docker rm -f -v`, `docker volume rm`, `docker network rm` on the `toolaah-pce2e` label | 0 containers and 0 volumes left |
| `containers/toolaah-postgres.log` | `docker logs`, before teardown | `initdb: error: cannot be run as root` and `toolaah-pg-init: initdb failed` on every restart |
| `containers/toolaah-wa-bridge.log` | `docker logs`, before teardown | `toolaah-wa-bridge: start failed: storage EACCES` on every restart |
| `containers/toolaah-core.log` | `docker logs`, before teardown | empty: core was created but never started |
| `summary.json` | written by `ops/pc-e2e/summary.py` from the `EXIT` trap | the step results with the `boot` reason, `core_exit: "created"`, each service state, the teardown counts, the other-stacks check and the secret grep |
| `defects.md` | | each failing step's observed and expected result, and the owning issue or path |
| `test.log` | `bash ops/pc-e2e/test.sh` on Linux | the four self-test cases PASS: a missing dependency (each of the 12 in turn) exits 3, names the path, starts no container and writes `preflight: fail`; project and port overrides exit 2 with nothing written; the `summary.json` shape; deny-listed names only in the guard and comments, and no confirm-prod flag |
| `test-windows.log` | `wsl.exe -d Ubuntu -- bash -lc "... bash ops/pc-e2e/test.sh"`, launched through the Windows `wsl.exe` | the same four PASS. WSL2 counts as the Windows host (`CLAUDE.md`) |

No `import/` reports are here, because the run stopped before step `import`.

## Secrets

The run made 6 secrets: the five from `init-site.sh` and the synthetic `smtp_password`. Before it
removed the work dir, the driver ran `grep -rlF -f <secret file>` once per secret file over every
file in `evidence/CR-210/`, so each value was a fixed-string pattern read from its own file and
never on a command line. The literal `{}` placeholder `sheets_sa.json` is not a secret and is
skipped. `summary.json` `secret_grep` records 6 secrets and 0 hits. `summary.json` is written
after that grep and holds only counts, states and paths.
