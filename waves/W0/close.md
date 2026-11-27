# W0 wave close

U0.0 W0 integrator, 2026-11-27. Checklist from `.claude/agents/merger.md`
"Wave-close checklist", same order and wording. `[x]` = met, with evidence.
`[ ]` = not met, with `missing:` and `owner:`. `[N/A]` = does not apply to W0,
with reason and source.

All commands below ran on 2026-11-27 (16:00 to 16:30 UTC) against
`origin/main` = `7dbe2862bf81447caea4d1106094babfda6bb916` (`7dbe286`, merge of
PR #228), in `C:\toolaah-wt\092-u0-0-w0-integrator` (WSL
`/mnt/c/toolaah-wt/092-u0-0-w0-integrator`). The last W0 merge is `8e37eeb`
(U0.12, PR #213); `fe93d91` (CR-001, #227) and `7dbe286` (U0.13, #228) came
after it. Merge order: `waves/W0/queue.md`.

## Checklist

- [x] Every wave issue merged or `factory:needs-human` with the decision recorded (Dipen via Hanuman for money/tax/scope/go-live; Lakshmana rule for technical).
  - All 12 merged, none needs-human: `git log --first-parent --merges origin/main` shows PRs #128 #127 #129 #130 #133 #134 #136 #135 #137 #192 #194 #213 (rows 1 to 12 of `waves/W0/queue.md`). No issue merged before its `depends_on`.
  - `gh issue view` #3 to #12 (U0.1 to U0.10), #131 (U0.11), #193 (U0.12): all `CLOSED`. `gh issue list --label factory:needs-human --state open`: `[]`.
- [ ] `main` green: full gate + hidden-gate on the merge commit; Linux + Windows.
  - Linux: `bash factory/checks.sh` at `7dbe286` -> exit 0, PASS. `cargo check --workspace --locked` finished in 4m 38s; `cargo test --workspace --locked` finished in 7m 04s, 66 test-result lines, 12 passed, 0 failed. No `toolaah-ui/package.json` on main, so the npm steps were skipped. Tail:
    ```
       Doc-tests toolaah_wa_parse
    running 0 tests
    test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
    toolaah checks passed
    ```
  - CI on push of `7dbe286`: `ci` run 46031416459 `rust (ubuntu-latest)` success, `rust (windows-latest)` success; `factory-checks` run 46031416413 success.
  - Windows host: `powershell.exe` from WSL, `Set-Location C:\toolaah-wt\092-u0-0-w0-integrator; python3 build-start\check_owned_paths.py` -> `PASS` (Python 3.15.2, Windows NT 10.0.26300.0). `cargo check --workspace --locked` could not run natively: `cargo` and `rustup` are not installed on the Windows host (`CommandNotFoundException`; same finding as `evidence/U0.9/windows.log`). The `rust (windows-latest)` CI leg above is the Windows Rust proof.
  - missing: `.github/workflows/hidden-gate.yml` does not exist (`.github/workflows/` holds only `ci.yml`, `factory-checks.yml`, `ui-fidelity.yml`), so hidden-gate green on main cannot be shown; `hidden-gate` is also not a required check on `main` (the branch-protection API returns HTTP 403 on this plan, so required checks could not be read). owner: U0.9 (workflow, per `build-start/NOTES.md`), then operator (required check, per `build-start/NOTES.md`).
  - missing: `tools/test-all.sh` and `tools/test-all.ps1`, named in issue #2 and in the merger's Windows gate, do not exist (`tools/` holds only `codegen/` and `ui-fidelity/`). owner: Lakshmana (`tools/`, `04-lld/02-shared-files.md` section 1).
- [x] `check_owned_paths.py` PASS; no open send-backs.
  - `python3 build-start/check_owned_paths.py` at `7dbe286` (Linux):
    ```
    issues=176 per_wave={0: 12, 1: 111, 2: 24, 3: 29} globs=598 crates=30 seeds=22 declared_handovers=5
    PASS
    ```
  - Same output and `PASS` on Windows (above). Send-backs: `gh pr list --state open --label factory:needs-info` -> `[]`.
- [N/A] Indrajit benches for the wave signed (00-bench-hooks; W1 per-module budgets, W2 alloc 100-bar + RSS < 1 GB, W3 G7 C1-C5).
  - N/A for W0: the checklist text names benches only for W1, W2 and W3, and `04-lld/00-bench-hooks.md` lists no W0 bench. W0 ships contracts and stubs only.
- [ ] Evidence dirs present (`evidence/<id>/linux.log`, `windows.log`, `summary.json`).
  - Present at `7dbe286`: `evidence/U0.2`, `U0.3`, `U0.5` to `U0.12`, each with `linux.log` and `windows.log`.
  - missing: `evidence/U0.1/` and `evidence/U0.4/` do not exist. owner: U0.1 and U0.4 (`evidence/<task>/` = that task, `04-lld/02-shared-files.md` section 1).
  - missing: no `evidence/U0.*/summary.json` exists (`ls evidence/*/summary.json` -> none). owner: each unit U0.1 to U0.12 for its own dir (`04-lld/02-shared-files.md` section 1).
- [x] Worktrees of merged issues removed (`git -C C:\toolaah worktree remove C:\toolaah-wt\<id>`).
  - `git worktree list` at `7dbe286`: 117 entries, none for a W0 job (`001-u0-1` to `011-u0-10`, `052-u0-12`); `git worktree list | grep -E 'toolaah-wt/(00[1-9]|01[01]|052)-'` -> no match. The remaining worktrees are W1 jobs, factory branches and this job.
- [ ] Then raise concurrency in `factory/config.json`: W0 3 -> W1 10 (25 after first 10 green) -> W2 25 -> W3 50 (cap = worktree count). Never raise mid-wave on red.
  - missing: wave not closed. `factory/config.json` at `7dbe286` already says `"concurrency": 20` (raised 2026-11-27 under ADR-011, before the wave closed). This PR does not change it. owner: merger/operator.
- [x] Integrator PR (U<n>.0 / U<n>.00) merged; next wave may start.
  - U0.0 PR #229 merged 2026-11-27 22:16:42 IST. CR-002 PR #246 completes the wiring U0.0's owned_paths missed (Lakshmana ruling 27-11 23:20 IST).

## W0 exit criteria (`03-hld-waves.md` line 26)

- [ ] `contracts-v1` tag.
  - missing: no tag exists (`git tag -l` and `git ls-remote --tags origin` are empty). This PR does not create it. It should point at `7dbe2862bf81447caea4d1106094babfda6bb916` (`7dbe286`, the `origin/main` sha the gate ran against). owner: merger/operator pushes it.
- [x] `cargo check` green on stubs.
  - `cargo check --workspace --locked` inside `bash factory/checks.sh` at `7dbe286` -> PASS (above).
- [x] `npm run build` green on stubs.
  - CR-002 PR #246 adds compile-clean `toolaah-ui` and `toolaah-wa-bridge` skeletons. Linux (2026-11-28): `npm test` and `npm run build` green in both packages. Windows native npm/cargo proof is CI on this PR (`rust (windows-latest)` / workflow npm steps).
- [x] CODEOWNERS lock on `contracts/`, workspace files and CI.
  - CR-002 PR #246 adds `.github/CODEOWNERS` per LLD (`04-lld/02-shared-files.md`, factory-pack, W0 exit): `@dlmandalia` on `contracts/`, `Cargo.toml`/`Cargo.lock`, `.github/`, `.claude/`, `CLAUDE.md`, `spec/`, `tools/`, `fidelity.config.json`, `tests/`, `factory/`, and the UI/WA package-lock files.

## Status

W0 CLOSED (Lakshmana ruling 27-11 23:20 IST; CR-002 PR #246, 2026-11-28 IST)

Evidence:
- U0.13 N1 lock order: PR #228 merged 2026-11-27 21:41:05 IST
- U0.0 wave-close record: PR #229 merged 2026-11-27 22:16:42 IST
- CR-002 W0 wiring: PR #246 (this PR) — `contracts/{ports,types,clock}` are workspace members; crate manifests depend on `toolaah-ports` / `toolaah-types`; `toolaah-ui` and `toolaah-wa-bridge` skeletons are compile-clean; `CODEOWNERS` is in place. Linux proof 2026-11-28 00:04:45 IST: `cargo check --workspace`, `cargo test --workspace --locked`, `cargo clippy --workspace --locked -- -D warnings`, and npm test/build for both skeletons, all green.

Residual follow-ups (do not reopen W0):
- `main` green: no `hidden-gate.yml` and `hidden-gate` not required (U0.9, then operator); no `tools/test-all.sh` / `tools/test-all.ps1` (Lakshmana).
- Evidence dirs: `evidence/U0.1/` and `evidence/U0.4/` missing (U0.1, U0.4); no `summary.json` in any `evidence/U0.*/` (each unit).
- Concurrency already raised under ADR-011; this CR does not change `factory/config.json` (merger/operator).
- `contracts-v1` tag not pushed (merger/operator).
