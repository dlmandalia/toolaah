# U4.01a defects

Defects found while building U4.01a, and the check that now holds each one.

## D1: `stop` and `uninstall` skipped every service that has a compose profile

- Found by: the first green attempt of `ops/package/tests/test.sh`. `backup_rollback_roundtrip`
  failed `not running after stop` and `status non-zero when stopped (got 0)`;
  `uninstall_keeps_data_volume` failed `no container left`.
- Cause: `docker compose -f <file> stop` and `... down` act only on services of the active
  profiles. `start` passes `--profile <role>`, but `stop` and `down` passed none, so a service
  with `profiles: [primary]` (every service in `deploy/compose.yaml` has a profile) kept running
  and was not removed.
- Fix: `stop` and `uninstall` pass `--profile '*'` with the compose file (all profiles). When the
  compose file is already gone (`uninstall --purge-data` after a plain `uninstall`), `down` runs
  without `-f` and compose finds the project by its labels.
- Check: `backup_rollback_roundtrip` (`not running after stop`, `status non-zero when stopped`)
  and `uninstall_keeps_data_volume` (`no container left`, `volume removed`).

## D2: the test's volume probe could create the volume it was looking for

- Found by: an interrupted early run left an unlabelled volume `toolaah-pkgtest-<random>-un_pgdata`.
- Cause: `marker_is` read the marker with `docker run -v <project>_pgdata:/d:ro`, and
  `docker run -v` creates a named volume that does not exist. That volume has no compose label,
  so the label-based leftover check could not see it.
- Fix: `marker_is` first checks `docker volume inspect` and only then runs the probe container
  (named `<project>-probe`, `--rm`).
- Check: `uninstall_keeps_data_volume` (`marker kept`, then `volume removed` after
  `--purge-data`) and the criterion 2 commands in `linux.log` (`docker volume ls | grep pkgtest`
  prints nothing).

## D3: the `.ps1` wrappers let the Linux shell re-parse their folder and arguments

- Found by: the round 1 security review. On the build host
  `wsl.exe -d Ubuntu -- echo 'X$HOME' ';' echo second` printed `X/home/dipen` and then `second`.
- Cause: all seven wrappers ran `wsl -d Ubuntu -- bash $script <cmd> @args`. With `--`, wsl.exe
  hands the command line to the default Linux shell, so `$`, `;`, `$(...)`, backticks and spaces
  in `$PSScriptRoot` or in an option value were expanded, split or run before `install.sh` saw
  them (spec requirement 6). A folder named `toolaah ps1 (1) $HOME;x` became
  `.../toolaah ps1 (1) /home/dipen;x/install.sh` and the call failed with exit 127.
- Fix: the wrappers run `wsl -d Ubuntu -e bash $script <cmd> @args`; `-e` (`--exec`) starts bash
  directly, with no shell between. The `--project` refusal now names the value it refused, so a
  test can see what arrived.
- Check: `install_ps1_dry_run_no_admin` asserts each wrapper's call line is
  `wsl -d Ubuntu -e bash $script <cmd> @args`, that no wrapper calls `wsl ... -- `, and, through
  `powershell.exe`, runs a copy of `status.ps1` from a folder named `toolaah ps1 (1) $HOME;x` with
  `--project 'toolaah$x;echo INJECTED'`: exit 2, the refusal shows the value literally, and no
  `INJECTED` line is printed. The red run is the round 2 section of `red.log`.
- Not changed here: `ops/promote.ps1` has the same `wsl -- bash` call; it is outside the owned
  paths and needs its own follow-up.
