# CR-080 defects

Defects fixed by CR-080 (follow-up to CR-077 / U4.01a), and the check that now holds each one.

## D1: plain `uninstall` split newline-named entries and removed `secrets/`

- Found by: CR-077 review (issue #658).
- Cause: `cmd_uninstall` listed entries with `find ... -printf '%f\n'` and read them with
  `read -r`. An entry named `x<newline>secrets` passed `! -name secrets`, then split into `x`
  and `secrets`, so `rm -rf` removed the kept `secrets/` dir and left the odd entry.
- Fix: `find ... -printf '%f\0'` read with `while IFS= read -r -d '' e`, so each entry is one
  `rm -rf -- "${dir:?}/$e"`.
- Check: `uninstall_keeps_data_volume` (`uninstall --dry-run keeps x\nsecrets` and the other
  two odd names, `uninstall removed ...`, `secrets/ kept`, `backups/ kept`,
  `only secrets/ and backups/ left`). Red in `red.log`, green in `linux.log` and `windows.log`.

## D2: the `--project` refusal printed raw control characters

- Found by: CR-077 review (issue #658).
- Cause: `die 2 "refused: --project must match ... ($project)"` printed the raw value, so ESC,
  BEL, CR and LF reached the terminal (screen clears, fake lines, a third stderr line).
- Fix: the shown copy is `printf '%s' "$project" | LC_ALL=C tr -d '[:cntrl:]'`; the regex still
  checks the raw value and printable values (`toolaah$x;echo INJECTED`) show unchanged.
- Check: `refuses_unsafe_install_dir` (per value: exit 2, no control byte on stderr, 2 lines,
  `FAIL line shows (<cleaned>)`, nothing created) and `install_ps1_dry_run_no_admin` (literal
  `$x` / `;`). Red in `red.log`, green in `linux.log` and `windows.log`.

## Follow-ups noticed (not fixed, out of scope)

- `act "remove $dir/$e"` prints a newline-named entry across two lines (see criterion 3 in
  `linux.log`). The `--install-dir` refusals, the `need_installed` hint and preflight messages
  also print user-supplied values without stripping control characters.
