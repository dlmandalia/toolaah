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
