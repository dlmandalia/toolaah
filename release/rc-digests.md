# NOT A RELEASE CANDIDATE

U3.00 W3 integrator, 2026-12-12. Record of the image references at commit
`ff8a1d705e6f18922b489e8f9715e0714d566bd3` (`origin/main`, merge of PR #780),
file `deploy/compose.yaml`. Rule: release candidate = first green W3 run on
Linux + Windows with image digests published (NFR-20; `03-hld-waves.md` line
44, `04-lld/03-w3.md` §1 item 4). Neither half holds at this commit.

Missing, each with an owner:
- A green W3 run on Linux for this commit: `waves/W3/close.md` item 2 is
  `[ ]`. CI jobs on `ff8a1d70` were not started (GitHub billing / spending
  limit, runs 48923760697 and 48923760712); `evidence/xos-linux/summary.json`
  (U3.08, commit `ff67a23a`) has `"pass": false` with 31 failed tests. owner:
  operator (GitHub billing), then U3.08 for a green `evidence/xos-linux/` run.
- A green W3 run on Windows for this commit: no Windows Rust result
  (close.md item 2); `evidence/xos-win/summary.json` (U3.09, commit
  `f55d12d5`) has `"pass": false`, Windows `tests_run: 0`. owner: operator
  (Windows toolchain, pwsh, self-hosted runner), then U3.09.
- Real image digests: all six `image:` references below are the all-zero
  placeholder. owner: U2.14 (`deploy/compose.yaml` owner per
  `04-lld/02-shared-files.md` line 18; a W3 change goes through a defect unit
  with this file in `Files:`), via the merger after images are built and
  published.
- Published digests that U3.08 and U3.09 agree on ("same digests as U3.08",
  `04-lld/03-w3.md` §3): `evidence/xos-win/summary.json` `image_digests` is
  empty. owner: U3.09.

## Images (`grep -n 'image:' deploy/compose.yaml` at `ff8a1d70`)

| line | service | image reference (copied exactly) | real digest pin? |
|---|---|---|---|
| 25 | `toolaah-postgres` (line 24) | `toolaah-postgres@sha256:0000000000000000000000000000000000000000000000000000000000000000` | no: all-zero placeholder |
| 54 | `toolaah-core` (line 53) | `toolaah-core@sha256:0000000000000000000000000000000000000000000000000000000000000000` | no: all-zero placeholder |
| 84 | `toolaah-ai-adapter` (line 83) | `toolaah-ai-adapter@sha256:0000000000000000000000000000000000000000000000000000000000000000` | no: all-zero placeholder |
| 107 | `toolaah-qwen` (line 106) | `toolaah-qwen@sha256:0000000000000000000000000000000000000000000000000000000000000000` | no: all-zero placeholder |
| 126 | `toolaah-backup` (line 125) | `toolaah-postgres@sha256:0000000000000000000000000000000000000000000000000000000000000000` | no: all-zero placeholder |
| 147 | `toolaah-wa-bridge` (line 146) | `toolaah-wa-bridge@sha256:0000000000000000000000000000000000000000000000000000000000000000` | no: all-zero placeholder |

The service name is the key on the line above each `image:` line.

## Digest notes

- Not pinned for NFR-20: all six. Each reference has the form
  `<name>@sha256:` followed by 64 zeros, a placeholder, not a published image
  digest. No reference is tag-only and none lacks a digest; there is no real
  pin to record.
- `evidence/xos-linux/summary.json` (U3.08, commit
  `ff67a23a9ebee069000c9d5b69c98d50a58c5e82`) `image_digests`:
  `gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5`,
  `node:26.13.1-trixie-slim@sha256:abe7e5a82b61a8ef67b315b85497c9e65173387ccf2f4a029248184b8e020be5`,
  `rust:1.100.0-trixie@sha256:e84068000361bf3d4a5ba2b7647f62893528b1eb9f847d7a23b493f5ce8ea254`. These are base images, none of
  the six `toolaah-*` images above, so they neither match nor contradict
  `deploy/compose.yaml`.
- `evidence/xos-win/summary.json` (U3.09): `image_digests` is `[]`. No match
  with U3.08 is possible.
- `evidence/g7-c1/summary.json` (U3.11): `toolaah-core@sha256:aaaa…aaaa` and
  `toolaah-postgres@sha256:aaaa…aaaa` (64 × `a`), from a fakes run
  (`evidence/g7-c1/notes.md` line 5). Fixture values, not digests; they do not
  match the compose placeholders.
- `evidence/g7-c3/summary.json` (U3.13): `toolaah-core:test@sha256:0000…0000`,
  the same all-zero placeholder with a `:test` tag, from a fakes run. Not a
  digest.
- Every other W3 `summary.json` at `ff8a1d70` (`evidence/U3.04`-`U3.07`,
  `U3.22`, `drill-promote`, `g7-c2a`-`g7-c2d`, `g7-c4`, `g7-c5`,
  `restore-drill`) has `image_digests: []`.
- `evidence/xos-win/fixtures/*/linux.log` hold `sha256:aaaa…`/`sha256:bbbb…`
  lines; they are test fixtures for `evidence/xos-win/check_summary.py`, not
  evidence.

No digest here was invented, pulled or recomputed; every value above is
copied from the named file at `ff8a1d70`. `git diff --name-only 8366a31b
ff8a1d70 -- deploy/ evidence/` lists only `evidence/CR-118/defects.md` and
`evidence/CR-118/linux.log`, so no value above changed with PR #780.
