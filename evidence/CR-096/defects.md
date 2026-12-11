# CR-096 defects and status

## What was built
- `factory/bin/hidden-gate <worktree> <job-id>` (new, stdlib Python 3). It reads
  `$HOME/.config/toolaah/hidden-gate.conf` (`key_file`, `local_dir`), shallow-clones
  `toolaah-holdout` main with a mode-0600 deploy key into a scratch dir under
  `$HOME/.toolaah-factory/hidden-gate/` (deleted on exit), or falls back to `local_dir`. It runs
  every manifest `runner` with `TOOLAAH_PRODUCT_DIR=<worktree>`, discards runner output, writes
  JUnit under `$TMPDIR` and prints only `id / FR / PASS|FAIL` plus the summary. It fails closed.
- `factory/hidden-gate.md`: operator note with the `factory/checks.sh` wiring snippet.
- `evidence/CR-096/test_hidden_gate.py`: 21 stdlib unit tests on synthetic fixtures, including a
  `source=repo` clone from a local bare repo (git `insteadOf`), so no network or real key is used.
- `run.sh`, `linux.log`, `windows.log` (WSL2 started from PowerShell).

## Defects
None.

## Human-land (not on this branch)
a. Add the two-line snippet from `factory/hidden-gate.md` to `factory/checks.sh` (protected path).
b. Write the real `$HOME/.config/toolaah/hidden-gate.conf` on the factory host and record one green
   run against the real holdout. Builders have no holdout access (ADR-009), so that run is not in
   this evidence.
