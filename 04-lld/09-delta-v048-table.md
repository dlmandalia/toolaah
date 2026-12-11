# LLD W2/W3 delta v0.48: state × event, broken variants, G7 v0.3, 29-11-26
Nila. Siblings: `09-delta-v048-{data,api,txn,budgets,layout}.md`. **Authoritative tables = `03-hld-delta-v048b.md` v0.3** (LLD does not weaken a cell). Encoding + U3.30 must-fail list + G7 below. Rulings: gates.md 08:29 / 08:35 / 08:50 / 08:53. Indrajit G4 R1 M1–M10; G4 R2-1..R2-3.

## 1 Invariants (v048b §1)
`CHECK (is_current=(status='CURRENT'))`. R3-1: `CHECK (NOT is_current OR (party_id IS NOT NULL AND (booking_id IS NOT NULL OR do_id IS NOT NULL)))`. `CHECK (supersedes_id IS DISTINCT FROM id)`. Live uniques: `(party_id,booking_id)` and `(party_id,do_id)` WHERE `is_current` AND the matching id IS NOT NULL (id spaces un-coalesced). `UNIQUE(chain_root_id) WHERE is_current`. `UNIQUE(supersedes_id)`. `UNIQUE(issuer_id,invoice_no,fy)`. `invoice_bind_prompt UNIQUE(old,new)`. DN pointer immutable. `invoice_adjust UNIQUE(old,new)` append-only. `dest_jid(jid PK, class, allowlist_version)`; INSERT version=1. Banner unique on `ask_id`; T9 requires a banner at COMMIT for every `query_escalate` (M1). One live `query_escalate` outbox per `ask_id`. Kind never DEAD, expiry → UNKNOWN never NEW. Lease and `allowlist_version` stamped at NEW→CLAIMED, not enqueue (M3).

## 2 Escalate state × event (v048b §2; ask + outbox + banner)
|event|OPEN ask, no outbox|ESCALATED + NEW/CLAIMED|UNKNOWN/HELD + banner|DONE|
|---|---|---|---|---|
|UI / WA tap|CAS ESCALATED + banner + 1 outbox (idem=`ask.id`); lease/version NULL until CLAIM|NFR-17 200; no second live row / banner|NFR-17 200; **no clerk resend**|NFR-17 200|
|handoff empty / mismatch dest|—|one txn: lock NEW (state stays NEW) → `dest_jid FOR SHARE` → **one UPDATE** CLAIM+stamp, then CLAIMED→UNKNOWN; banner stays; **never leave NEW** (R2-1)|stay|stay|
|handoff dest OK|—|lock NEW → `dest_jid FOR SHARE` → **one UPDATE** NEW→CLAIMED with version + `claim_until=clock_timestamp()+10s` (R2-1, M3)|n/a|n/a|
|pre-send fail, attempts < 3|—|auto-retry only if class in `gowa_presend_class` + definitive (M4); no retry under a held lease|n/a|n/a|
|pre-send fail, attempts = 3|—|HELD; banner stays|stay|stay|
|lease expiry / timeout / 5xx|—|terminal UNKNOWN; never NEW, never DEAD (lease only on CLAIMED)|stay|stay|
|late ack|—|DONE, does not send again|DONE, does not send|stay|
|generic sweeper / re-fetch|disabled for this kind|**must not** requeue to NEW|no|no|
|3001 at BEGIN|0 writes; retry same key (must insert banner)|—|—|—|
|3006 on COMMIT|retry same key; banner present (T9 wrote it)|first result|first result|first result|

Auto-escalate is not a column (forbidden). Retry worker locks `ask FOR UPDATE` then outbox.

## 3 Invoice bind + adjust (v048b §3)
|event|RECEIVED, no CURRENT on live key|RECEIVED, a CURRENT exists on the key|CURRENT|SUPERSEDED|
|---|---|---|---|---|
|ingest|INSERT RECEIVED; no CAS|same (second row stays RECEIVED)|n/a|n/a|
|first-CURRENT|CAS RECEIVED→CURRENT, `chain_root_id=id`; 23505 loser stays RECEIVED + FR-156, 409|refuse (409 / unique)|no-op / 409|n/a|
|FR-156 prompt|INSERT `invoice_bind_prompt` `UNIQUE(old,new)`, **FOR SHARE, no CAS**|same|n/a|n/a|
|confirm (token names this pair)|n/a (needs an old CURRENT)|lock both `FOR UPDATE ORDER BY id`, **check token**, then CAS (0 rows→409) before note/adjust (R2-3); adjust; DNs ISSUED→ADJUSTED once; sheet-mirror outbox if sheet already posted (`idem_key` unique, R2-2)|same as old|already SUPERSEDED → 409|
|confirm, token mismatch / stale|409 2023, **0 CAS** (token checked after invoice locks, before any CAS) (R2-3)|same|same|same|
|second confirm same (old,new)|NFR-17 first result; one adjust|same|same|same|

Identify DNs by stored ref. Posted amounts never rewritten. Neither-key CURRENT is a CHECK reject (2020), not an app 409. FR-155: no confirm → 0 supersede.

## 4 Broken variants — U3.30 must **fail** (v048b §4 + R2-1 + R3-1 + M10)
generic lease expiry re-queues `query_escalate` to NEW · two concurrent first-CURRENT on the same live key leave two CURRENT (or two roots) · two concurrent confirms same old / same new leave two CURRENT or two adjusts · new-CURRENT-first leaving two CURRENT · `is_current` vs status drift · dest_jid same JID in two classes · CAS then lock the other invoice · retry worker locks outbox before ask · dup adjust two rows · DN `adjusted_in_invoice_id` rewritten on a second supersede · banner rolled back / missing on 3006 retry · **raw-SQL `query_escalate` COMMIT with no banner** (M1, R26) · **handoff fail leaves NEW** (M2) · **lease starts at enqueue / UNKNOWN with no send because the 10 s burned in the wait** (M3) · **`/fail` with an unseeded class succeeds / auto-retries** (M4) · **raw-SQL write to `gowa_presend_class`** (R27) · WA confirm without `msg_claim` · auto-bind from FR-156 prompt · auto-escalate · rewrite of posted ledger/sheet/settlement/DN amount · empty allowlist retried to DEAD · direct GOWA bypass · unlinked outbox id posts / auto-sends · confirm names a different pair than the bind token and still binds · second escalate key on the same `ask_id` · clerk resend from HELD/UNKNOWN · raw-SQL CURRENT with neither key or null `party_id` (CHECK must reject, not an app 409) · two neither-key CURRENT (R3-1 race).

Correct paths pass; each variant above fails the model / raw-SQL / race suite (U3.30 ×100 where noted).

## 5 G7 conditions (Indrajit closeout 2 + G4 R1 M10; U3.29/U3.30)
1. U3.30 on v048b v0.3 (R2-1, R3-1, §4 list incl. M10); correct pass, broken fail.
2. Fault: escalate 3001/3006 (banner present on retry — T9 durable); confirm 3001/3006; lease expiry → UNKNOWN, never NEW; ack loss does not auto-send a second Dipen msg.
3. Bind-race ×100: same old, same new, confirm vs ingest, confirm vs 3006, two first-CURRENT same party+booking and same party+DO, **two first-CURRENT with neither key (must not yield two CURRENT)**. Exactly one CURRENT; loser stays RECEIVED + FR-156.
4. Escalate: two taps → 1 banner, 1 FR-2, 1 outbox; WA down / empty dest class → banner present, 0 auto-send after UNKNOWN (handoff CLAIM then UNKNOWN, never leaves NEW); no clerk resend from HELD/UNKNOWN; generic sweeper never requeues `query_escalate` to NEW.
5. Raw-SQL as `toolaah_app`: data.md §3 (R1–R30), incl. R26 banner-required, R27 `gowa_presend_class` write denied, R28/R29, **R30 second sheet-mirror row** (R2-2).
6. Lock tests: every txn in txn.md §1-§7; both invoice rows `ORDER BY id`, token check, then CAS (0 CAS on 2023) (R2-3); `invoice_bind_prompt` slot; WA confirm starts at `msg_claim`; **handoff = lock NEW → dest_jid FOR SHARE → one UPDATE CLAIM+stamp** (R2-1); retry worker ask-then-outbox; `invoice` / `invoice_adjust` / `banner` slots; no net I/O lint. Linearized prefix+arm+suffix incl. SAVEPOINT / 23505 arms. Lease starts at CLAIMED (M3).
7. Benches at G-VPS: budgets.md, **inclusive of COMMIT**. Cap **150 is the p99 fail line** (p99.9 is indicative, not a gate). Burst 20+20.
8. S111 82/83: 82 SUPERSEDED, 83 CURRENT, DN 'adjusted in invoice 83', one adjust, posted rows unchanged; FR-156 prompt without confirm = 0 supersede (FR-155); 0 private Dipen msgs (FR-150).
9. Carries: C1-C6, G-VPS, C-N1, C-V14, N5, v0.42 booking_post (ADR-027 uncontradicted).
10. Exit: Dipen's own confirm of FR-151..156 at the G5 demo (banner guaranteed, WA best-effort; derived SC-18), including auto-retry dormant until `gowa_presend_class` is filled (M4). Not a G4 exit.
