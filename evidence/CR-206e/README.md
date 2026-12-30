# CR-206e evidence: switch-back.sh (check `switch_back_keeps_volume`)

Runs on the WSL2 host (Ubuntu 24.04.4 on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`, bash
5.2.21, Docker 29.1.3, Compose 2.40.3). WSL2 counts as the Windows host, per the CR-205/CR-206
precedent. The stack is the CR-206d stand-in `ops/pc-deploy/test-lifecycle/compose.yaml`, copied
into a `mktemp -d` work dir and run as Compose project `toolaah-swback-test` with no host port,
brought up by the real `start.sh --pin` from digest-pinned stand-ins: `postgres:16` as
`toolaah-postgres` and busybox `httpd` (`busybox:1`) as `toolaah-core`. A busybox `sleep`
container named `toolaah-swback-test-sheet`, outside the project, stands in for the sheet
process. The superuser secret is synthetic and generated per run; none is shown.

| Log | Command | What it proves |
|---|---|---|
| `test.log` | `bash ops/pc-deploy/test-switch-back.sh` (WSL2 Ubuntu 24.04 shell) | Linux: exit 0, a `PASS` line for every case below, no `FAIL`, ends `test: all cases passed`. |
| `test-wsl2.log` | `wsl.exe --cd <worktree> bash ops/pc-deploy/test-switch-back.sh` (launched from Windows PowerShell) | The same on the Windows host. |

`docker ps -a --format '{{.Names}}'`, `docker network ls --format '{{.Name}}'` and
`docker volume ls --format '{{.Name}}'` were identical before and after the runs (45 containers,
10 networks, 210 volumes before and after; the `toolaah-test`, `toolaah-rsc-pg`, `rakazo*` and
`bullion*` entries included). After each run `docker ps -a --filter name=toolaah-swback-test -q`
and `docker volume ls -q --filter name=toolaah-swback-test` print nothing.

## Cases in both logs

- `bad_input_refused`: with the stack running, `--bogus` and an `--archive` of `-bad`, `a/b`, an
  empty value or `x y` each exit 2 with a `usage:` line; an unknown `--project` exits 4 with
  `no container of project ...`; an `--archive` naming a volume the test created first exits 4
  with `... already exists`. The project and sheet containers (ids, StartedAt, state), the volume
  list and the state folder are unchanged, and the stack still runs.
- `copy_failure_leaves_original`: after `stop.sh`, with a `docker` wrapper first on PATH that
  fails only the `cp -a` copy run, the script exits 1 with `switch-back: step copy failed;
  database volume toolaah-swback-test_pgdata unchanged; archive volume ... left for inspection`.
  The test's own read-only manifest of the original volume (type, mode, owner, size, mtime, path,
  sha256) is unchanged, the incomplete archive is kept and no `switched-back` file is written.
- `switch_back_keeps_volume`: `start.sh` again, a marker row with a random value, then the script
  exits 0 with the one done line (`... archived as toolaah-swback-test_pgdata_switchback_<UTC
  stamp> (<n> files, <bytes> bytes); ... kept; nothing deleted`). No project container runs;
  exactly one volume is new, the printed archive, with `toolaah.switch-back.source` = the pgdata
  volume, `toolaah.switch-back.at` = the name's stamp and no `com.docker.compose.*` label; every
  earlier volume still exists, the original pgdata included; `switched-back` names the archive;
  the sheet container's id, StartedAt and state are unchanged; a throwaway `postgres:16` started
  on the archive with `--network none` returns the marker value.
- `second_run_noop`: a second run exits 0 with `switch-back: already switched back; archive
  volume <archive>; nothing changed`; containers, volume list and state folder are unchanged.
- `no_volume_removal`: the code lines of `switch-back.sh` have no `down`, `compose rm`,
  `docker rm`, plain `rm`, `volume rm`/`prune`, `system prune`, `--volumes` or ` -v`.
- `others_untouched`: every container (id, name, StartedAt, state), volume and network
  (id, name) outside `toolaah-swback-test*` is the same as before the run.
- `teardown_clean`: after removing the project (`down -v`), the sheet stand-in and the test's
  archive volumes by exact name, no `toolaah-swback-test` container, network or volume is left,
  by label or by name.
