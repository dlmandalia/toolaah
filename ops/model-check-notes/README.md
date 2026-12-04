# ops/model-check-notes (U3.23, M38)

Stateright models of the v0.27 settle / notes races (`.claude/skills/kitchen-model-check`). Sources:
`04-lld/05-delta-v027-txn.md` §1, §2, §4, §6 and `04-lld/05-delta-v027-layout.md` §2. Own Cargo
workspace (nested `[workspace]`, so the root workspace and `factory/checks.sh` do not build it);
`stateright = "=0.31.0"` pinned, `Cargo.lock` committed, no dependency on `crates/**` or
`contracts/**`. The race tests on the real code are `crates/toolaah-notes/tests/race/`.

## Models, properties and cases

All properties are `always`. Locks are row locks held to COMMIT; writes become visible at COMMIT.

| Model | Case | Design source | Properties | Broken variants (must fail) |
|---|---|---|---|---|
| `c2` | G1 C-2 order | txn §4 (fence -> Q `series` -> CAS old ask OPEN->EXPIRED, 0 rows 2010 -> insert), §1 order | old ask never OPEN once a new ask exists; at most one new ask per old ask; series locked before ask; no lock-wait deadlock | `old-open` (no EXPIRED CAS), `ask-before-series` (CAS/lock the old ask before the series: deadlock against a concurrent `series -> ask` txn, and an order violation) |
| `handover` | G2 handover-vs-cut | layout §2 M18 (`trade FOR SHARE`, `allocation FOR UPDATE`, recheck version + delivered, 2005), txn §2 steps 2-4 (settle `trade FOR UPDATE`, cut refused below delivered, 2005) | committed delivered never above the trade qty; handover never writes trade | `no-recheck` (handover skips the version / delivered recheck) |
| `edit` | G11 two edits on one vN; G11-R single edit | txn §2 edit (note `FOR UPDATE` + If-Match 2001, `status='ISSUED'` recheck 2001, UPDATE vN -> SUPERSEDED first, then INSERT ISSUED `-Rn` + `note_number`); notes §5 partial `UNIQUE (settlement_id) WHERE status='ISSUED'` (not deferrable) | never two ISSUED revisions for one settlement; exactly one edit commits and every other ends 2001; no edit hits 23505 | `no-recheck-no-unique` (two ISSUED revisions found, two editors), `insert-first` (a single edit hits 23505) |

The `edit` model runs two configurations: `one-editor` (G11-R) and `two-editors` (G11). Each editor
reads vN unlocked first; its If-Match is the version it read.

## Bounds

| Model | Actors | Rows | Correct run, unique states |
|---|---|---|---|
| `c2` | 2 C-2 workers (own live claim each) + 1 `series -> ask` txn | 1 Q series, 1 old ask | 68 |
| `handover` | 1 settle + 1 handover | 1 trade (qty 2, cut 1, handover 2), 1 allocation lock | 23 |
| `edit` | 1 editor; 2 editors | 1 settlement, 1 note vN | 8; 38 |

The full correct run explores 137 states and finishes in well under a second (budget: 5 minutes).

## Run

Linux / WSL:

```
cargo test --manifest-path ops/model-check-notes/Cargo.toml --locked
cargo run --release --manifest-path ops/model-check-notes/Cargo.toml --locked
cargo run --release --manifest-path ops/model-check-notes/Cargo.toml --locked -- c2 --broken old-open
cargo run --release --manifest-path ops/model-check-notes/Cargo.toml --locked -- c2 --broken ask-before-series
cargo run --release --manifest-path ops/model-check-notes/Cargo.toml --locked -- handover --broken no-recheck
cargo run --release --manifest-path ops/model-check-notes/Cargo.toml --locked -- edit --broken no-recheck-no-unique
cargo run --release --manifest-path ops/model-check-notes/Cargo.toml --locked -- edit --broken insert-first
```

Windows PowerShell: the same commands with `ops\model-check-notes\Cargo.toml`, e.g.
`cargo run --release --manifest-path ops\model-check-notes\Cargo.toml --locked -- c2 --broken old-open`.

The runner takes a model name (`c2`, `handover`, `edit`) and an optional `--broken <variant>`. With
no arguments it runs every correct model. It exits 0 and prints the explored state counts when all
properties hold, 1 with the counterexample path and final state when one fails, 2 on bad usage.

## A correct-model FAIL

A FAIL of a correct model is a design defect. Report it as a D-61x item in
`evidence/U3.23/defects.md` with the counterexample; do not patch the model or weaken a property to
make it pass.
