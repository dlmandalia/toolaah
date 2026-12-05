# ops/model-check-invoice (U3.30, M14+M21)

Stateright model of the invoice bind and adjust transactions: ingest, first-CURRENT (SAVEPOINT
success and the 23505 arm with its FR-156 prompt), confirm with a bind token (UI or WA), and a
second confirm, with up to two transactions between BEGIN and COMMIT at once
(`.claude/skills/kitchen-model-check`). Sources: `04-lld/09-delta-v048-table.md` §1, §3, §4,
`-txn.md` §1-§3 and §6, `-data.md` §1-§2. Own Cargo workspace (nested `[workspace]`, so the root
workspace ignores it); `stateright = "=0.31.0"` pinned, `Cargo.lock` committed. Safety only.

## Run

Linux (bash):

```
cargo test --locked --manifest-path ops/model-check-invoice/Cargo.toml -- --nocapture
cargo run --locked --manifest-path ops/model-check-invoice/Cargo.toml -- first-current-race
```

Windows (pwsh):

```
cargo test --locked --manifest-path ops\model-check-invoice\Cargo.toml -- --nocapture
```

`cargo test` runs the correct model to completion (no counterexample, every `sometimes` example
reached) and one test per broken variant, each asserting that the checker finds a counterexample
for a property it names; `--nocapture` prints the path. The runner exits 0 when every property
holds, 1 with the counterexample printed when one fails, 2 on bad usage.

## Model

State: up to 3 invoices `{party set, key booking|DO|neither, status, is_current, chain_root,
supersedes}`; `invoice_bind_prompt` pairs (the token is the index); `invoice_adjust` pairs; one DN
on the booking chain `{ISSUED|ADJUSTED, adjusted_in}`; posted ledger amounts; the committed binds
with the pair their token named; pending transactions with what they read at BEGIN.

Properties (`always`): ONE_CURRENT (one CURRENT per live key and per `chain_root_id`), KEYS (no
CURRENT with neither key or a null party), DRIFT (`is_current = status CURRENT`), ONE_ADJUST,
DN_POINTER (never rewritten), POSTED (posted amounts never rewritten), FR155 (no supersede without a
confirm whose token names the pair), TOKEN (a token mismatch does 0 CAS). `sometimes`:
S_LOSER_PROMPT, S_SECOND_SUPERSEDE.

| Variant | Fails |
|---|---|
| first-current-race | ONE_CURRENT |
| neither-key-current | KEYS |
| confirm-no-lock | ONE_CURRENT or ONE_ADJUST |
| new-current-first | ONE_CURRENT |
| is-current-drift | DRIFT |
| dup-adjust | ONE_ADJUST |
| dn-pointer-rewrite | DN_POINTER |
| auto-bind | FR155 |
| token-mismatch-binds | TOKEN |
| amount-rewrite | POSTED |

The lock-order variants (CAS then lock the other invoice, WA confirm without `msg_claim`) are for
the follow-up lock tests, not this model.
