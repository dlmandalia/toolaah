# ops/model-check-query (U3.30, M14+M21)

Stateright model of the query escalate path: two concurrent taps (UI and WA) with 3001 at BEGIN
and 3006 on COMMIT, the escalate txn (ask CAS, banner, one outbox row), the handoff with a good,
empty or mismatched destination, send, ack and late ack, `/fail` with a seeded-definitive,
seeded-ambiguous or unseeded class, the retry worker up to 3 then HELD, lease expiry and the kind's
sweeper (`.claude/skills/kitchen-model-check`). Sources: `04-lld/09-delta-v048-table.md` §1, §2, §4,
`-txn.md` §4-§5 and §7, `-data.md` §1-§2. Own Cargo workspace (nested `[workspace]`);
`stateright = "=0.31.0"` pinned, `Cargo.lock` committed. Safety only.

## Run

Linux (bash):

```
cargo test --locked --manifest-path ops/model-check-query/Cargo.toml -- --nocapture
cargo run --locked --manifest-path ops/model-check-query/Cargo.toml -- lease-at-enqueue
```

Windows (pwsh):

```
cargo test --locked --manifest-path ops\model-check-query\Cargo.toml -- --nocapture
```

Same runner and test shape as `ops/model-check-invoice`.

## Model

State: the destination (fixed per run: ok, empty, mismatch); the ask (OPEN, ESCALATED); the banner
count; the `query_escalate` rows `{origin, state, attempts, lease, expired, stamped, left_new,
handed, sent, fail class, retried}`; every message that reached Dipen and how; taps begun, pending
and retrying.

Properties (`always`): ONE_ESCALATE (one banner, at most one live row, one escalate key),
NEVER_NEW_DEAD, HANDOFF (never leaves NEW), STAMP_AT_CLAIM (lease and `allowlist_version` only at
NEW -> CLAIMED), SEEDED_RETRY, NO_RESEND, VIA_CLAIM (no bypass, no unlinked id), BANNER (on every
committed escalate, 3006 included), TAPPED. `sometimes`: S_DONE, S_HELD, S_UNKNOWN_NO_DEST.

| Variant | Fails |
|---|---|
| generic-sweeper-requeue | NEVER_NEW_DEAD |
| handoff-fail-leaves-new | HANDOFF |
| lease-at-enqueue | STAMP_AT_CLAIM |
| unseeded-auto-retry | SEEDED_RETRY |
| empty-allowlist-to-dead | NEVER_NEW_DEAD |
| banner-lost-on-3006 | BANNER |
| second-escalate-key | ONE_ESCALATE |
| clerk-resend | NO_RESEND |
| auto-escalate | TAPPED |
| direct-gowa | VIA_CLAIM |
| unlinked-auto-send | VIA_CLAIM |

The lock-order variant (retry worker locks outbox before ask) is for the follow-up lock tests.
