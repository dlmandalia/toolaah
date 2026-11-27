# LLD W2/W3 delta v0.32: budgets (M21 handoff, gate, payable) v0.2, 27-11-26
Nila. p99 caps from `03-hld-delta-v032.md` §2 / ADR-021 :18 (V7, N5). p50 / p99.9 **ASSUME** unless noted. All figures are post-COMMIT outbox, **not** on the NFR-2 save path. NFR-1/2 unchanged. Ungated group replies add no DB read. U3.26 measures; G7 sign-off is withheld until the C-N1 / U0.13 lock test passes.

## 1 Handoff steps (gated, p99, warm)
Outbox uses the pool class of 2 shared with sweeper/holding/expiry (G8). A reserved outbox conn keeps acquire on the t6->release path.

|step|p99|source|
|---|---|---|
|pool acquire (reserved outbox conn, G8)|2 ms|G8; ASSUME|
|classify dest (in-memory allowlist; reload on `allowlist_version` mismatch, G5)|< 10 µs|V7|
|unlocked read + `msg_claim FOR SHARE` + outbox SKIP LOCKED + recheck (N1)|1 ms|N1|
|gate + `party_send_switch FOR SHARE` (one statement; C-V14 all-ON if needed)|<= 2 ms|V7|
|event under head (transitions only)|<= 5 ms|V7|
|COMMIT wait|<= 50 ms|G-VPS|
|t6 -> `GatedRow` release (gated; includes acquire + COMMIT hop)|<= 55 ms|N5, G8|

Open path (acquire + work + COMMIT): 2+1+2+50 = 55 <= 55. Transition head hold: 5+50 = 55 <= 60. t5->t6 wake stays <= 50 ms (`01-budgets-core.md` M21). Ungated claim commit = W0 (no gate read). U3.26 fan-out bench (N numbers, U3.24-style).

## 2 Path rows
|path|scope|p50|p99|p99.9|mem|notes|
|---|---|---|---|---|---|---|
|classify|in-memory allowlist + version check|2 µs|10 µs|20 µs|allowlist Arc, < 1 MB|ASSUME p50/p99.9; p99 V7|
|M21 gated handoff|txn excl. queue; acquire + FOR SHARE + CLAIMED or HELD|20 ms|<= 55 ms release|80 ms|in M21 8 MB|p99 = t6->release N5/G8; p50/p99.9 ASSUME; U3.26|
|M21 ungated handoff|LKS group / internal; no gate read|same as W0 claim|same as W0|same as W0|in M21 8 MB|NFR-1 unchanged; G7 compares to W0|
|M04 gate close/open|setting FOR UPDATE + bump `gate_version` + event + head|40 ms|100 ms|200 ms|4 MB|p99 cap includes 20 in-flight handoffs; p50/p99.9 ASSUME; U3.26|
|M21 UI release/drop|one row, one FR-2, then handoff or drop|20 ms|80 ms|150 ms|4 MB|pace N/min after release only; U2.45 / U3.26|
|M21 expire (option A)|`HELD_GATED` -> `HELD_EXPIRED` at `outbox.trading_day_end` (FR-135; Clock, G9)|5 ms|20 ms **excl. COMMIT**|50 ms excl. COMMIT|in sweeper|ASSUME work only (G8); COMMIT 50 is separate; log + event; never sends; U3.26|
|M08 payable|i128, ppm, G10 signature, Client Buy|0.05 ms|0.2 ms|1 ms|0.1 MB|pure; goldens U2.42; not on NFR-2|
|M22 client confirm enqueue|all N numbers, one txn after complete|same as M21 enqueue|same|same|in M22 4 MB|V12; U2.43; not a second gate|

M21 existing enqueue / wake t5-t6 row in `01-budgets-core.md` is unchanged (2 / 50 / 100 ms). `HELD_GATED` does not burn attempts.

## 3 G7 (U3.26)
t5->t6 p99 <= 50 ms; t6->release p99 <= 55 ms (gated, incl. 2 ms acquire); measure t5->t7; ungated claim commit = W0; gate-close p99 <= 100 ms / 20 handoffs; N1 lock test (outbox-then-claim must fail); G1 trybuild; G2 skew case; C-V14 + option A + FR-135 Clock cases. Plus C1-C6 / G-VPS / v0.27. Fan-out: N numbers, p99 of the one handoff txn.

Memory: no new process RSS class; M21 stays 8 MB; allowlist + `GatedRow` in the existing arena; core 665 MB unchanged.
