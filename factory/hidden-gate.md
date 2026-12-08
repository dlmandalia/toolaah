# hidden-gate (CR-096)

`factory/bin/hidden-gate <worktree> <job-id>` runs the private `toolaah-holdout` tests against a
product worktree and prints only `hidden-gate: <id> / <FR> / PASS|FAIL` lines plus a summary. It
fails closed: no source, a bad config, a wrong key mode, a missing runner or `requires`, a failing
run or missing JUnit all exit 1. `N/A` is only the summary line `no holdout tests for <job-id>`;
the rest of the holdout set still runs and decides the result.

## Host config
Untracked file `$HOME/.config/toolaah/hidden-gate.conf`, `key=value` lines (`#` comments and blank
lines are ignored):

```
key_file=<path to the read-only deploy key>
local_dir=<path to the local private holdout directory>
```

Set at least one. The helper never prints either value.

## Deploy key
- Use the existing read-only deploy key on `dlmandalia/toolaah-holdout`; do not mint a second one.
- Keep the key file outside any git checkout and run `chmod 600 <key file>`. Any other mode is red,
  with no fallback to `local_dir`.
- With a valid key the helper shallow-clones `main` into a scratch dir under
  `$HOME/.toolaah-factory/hidden-gate/` and deletes it when it exits.

## Local-dir fallback
When `key_file` is unset or the clone fails, the helper uses `local_dir` if it is a directory with
`manifest/`. It only reads it: nothing is committed, pushed or written there by the helper. If
neither source is usable, the gate is red.

## Run by hand
From the main checkout:

```bash
factory/bin/hidden-gate <worktree> <job-id>
```

JUnit goes to a new temp dir under `$TMPDIR` (printed as `hidden-gate: junit=<dir>`; it must sit
outside the worktree). Runner output is discarded.

Unit tests (synthetic fixtures only, no key or network): `python3 evidence/CR-096/test_hidden_gate.py -v`.

## Wiring into factory/checks.sh (human-land)
`factory/checks.sh` is a protected path, so a person adds this after the existing steps and before
`echo "toolaah checks passed"`:

```bash
if [[ ! -x "$FACTORY_ROOT/bin/hidden-gate" ]]; then echo "hidden-gate: helper missing" >&2; exit 1; fi
"$FACTORY_ROOT/bin/hidden-gate" "$PWD" "${FACTORY_JOB_ID:-shared}"
```

## Other entry points
- CR-097's `tools/test-all.sh` must call this same helper, not a copy.
- A `.github/workflows/hidden-gate.yml`, if present, is documentation only and is not the merge bar
  (ADR-023). `factory/checks.sh` is the CI of record.
