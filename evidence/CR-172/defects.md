# CR-172 defects and findings (U3.02a real-clock run)

Run: `run.log` in this folder, one run of `run.sh` on scratch project `toolaah-cr172`, 2026-12-17,
Linux (WSL2, Ubuntu 24.04), checkout 94cd6198. Real clock only; no fake clock was set or moved.

## Result: FAIL

The live test `code_file::live::at_nfr_1_a_real_clock` failed, as the gate requires, because the
file path did not run. No `summary.json` was written (it is written only when both paths ran).

| Path | Result |
|---|---|
| code | n 200, incomplete 0, wrong_path 0, p50 496 ms, p95 510 ms, p99 519 ms (indicative, n < 1,000), max 634 ms. The code gate passes (p95 <= 6 s, n >= 200, every reply < 60 s). |
| file | `Unsupported(File)`: no samples. |

The stub log after the run has 400 sends: 200 👀 reactions and 200 text replies, one pair per sample.
Load average was 5.29 before the run and 1.95 after (the machine is shared with other factory jobs).

## Defects and gaps

| # | What | Owner |
|---|---|---|
| 1 | **File path cannot run on the test stack.** The bridge's GOWA mapper (`toolaah-wa-bridge/src/webhook_queue/index.ts`, `mapRealPayload`) forwards no `media_ref`, `toolaah-wa-flow` reads none, `Ingest` is fed by nothing from WA, and the stub ships only a text fixture. The driver returns `Unsupported(File)` and never labels code-path messages as file. U3.02a cannot go green until this is wired; it needs a product issue (M24 WA flow, M31 bridge). | M24/M31 product issue (Lakshmana to file) |
| 2 | **The code-path samples measure a refusal reply, not a booking.** The body is golden GC-01d (`path: code`) with the price stepped per sample. On the test stack core claims it with `http_status` 422 and replies "Some details are missing or wrong. Please check and send again." quoting the message. The stack has no Ledger wired (`toolaah-core.log`: "port Ledger not wired in the test stack; placeholder answers 503") and no party seed, so no trade is written. The numbers are the real WA round trip stub -> bridge -> core -> outbox -> bridge -> stub on the code path, without the ledger write. | M36 test stack (Ledger wiring), operator to re-run once wired |
| 3 | **The golden corpus group is not on the stack's allowlist.** `tests/golden/booking/*.json` post to `120363000000000000@g.us`; `tests/site/seed.sql` allowlists only `120363000000000101@g.us` (`fr60_bullion_jid`) and `...102@g.us`. A probe to the corpus group got its claim DONE (200) and no send at all. The driver therefore posts to `120363000000000101@g.us`. | M36 golden corpus / test seed (holdout-writer) |
| 4 | **Other code-path bodies get no reply on the stack.** In probes on the same scratch project (not kept as evidence), "Total 7"/"Total 8" (GC-02e, no open trade) and the S111 booking text got their claim DONE (200) with no 👀 and no reply, with and without the notes seed (`default_issuer`) plus a core restart. | M36 test stack, for information |
| 5 | **t1..t6 are not measured.** No per-message hop stamps exist on the stack, so only t0 (stub webhook) and t7 (stub `received_at` of the reply) are set; per-hop histograms are empty. Per-hop numbers need product work. | M35 product issue |
| 6 | **U3.02a evidence is still open.** `evidence/U3.02a/{linux.log,windows.log,summary.json}` need a real run with n >= 200 on both paths on Linux and Windows, after (1). The `#[ignore]` on `U3_02a_evidence_summary_json_complete` stays. | operator |

## Cleanup

The trap ran `down -v` for `toolaah-cr172` only (exit 0) and `git checkout -- compose.test.yml`;
`git status --porcelain -- compose.test.yml` and `docker compose -p toolaah-cr172 ps -a` were empty.
