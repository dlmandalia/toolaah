# LLD W2/W3 delta v0.32: outbound handoff txn, F8, state machine v0.2, 27-11-26
Nila. Sources as `06-delta-v032-data.md`. **C-N1** W0 text is fixed (ledger §4, claim-state). **G11:** U0.13 is **filed, not merged** (`0020_outbox_holding_lock.sql` + `lock_order.txt`; U0.5 PR #136 is not this CR) and **blocks U1.46, U2.02, U2.44**. U1.46 and U2.02 are filed, not merged, already `depends_on` U0.13; no defect (none merged with the inverted path). Status detail: layout.

## 1 Lock order (F8, ADR-017 :16, N1-N2)
One F8 everywhere: `msg_claim -> trade -> receipt -> bar -> allocation -> excess_entry -> doc -> doc_version -> series -> settlement -> note -> note_number -> ask -> outbox -> party -> setting -> ledger_head`. Same-table rows `ORDER BY id`. `lock_timeout` 1 s on outbox/sweeper/handoff. **N1:** an outbox worker holds **no** outbox row lock while locking an earlier table. Holding / reallot / any pickup that continues in the same txn: read the outbox row **unlocked** -> `msg_claim FOR SHARE` (when a claim is involved) -> outbox `FOR UPDATE SKIP LOCKED` + recheck still NEW. **N2 / G3:** a txn that touches `party` / `party_send_switch` and an earlier table locks trade/ask first, party later. Handoff locks `party_send_switch FOR SHARE ORDER BY party_id`. Lint: U2.44. Broken variant "outbox-then-claim" must fail (U3.26).


## 2 Handoff choke (T3, ADR-021)
The choke **is** the handoff `NEW -> CLAIMED` (HANDED + lease). **G6:** it runs inside `GET /v1/wa/outbox` (pull time) and at M17 deliver time — not a pre-handing worker (avoids 30 s lease burn and NEW<->CLAIMED churn). Every consumer takes a `GatedRow` (minted in M21 only, G1), **released only after** the handoff COMMIT returns (ack rule). No local replay of party sends (wa-path :67): after restart or lease expiry the bridge **re-fetches** and must pass the choke again. Bridge guarantee (G1): the pull endpoint serves only CLAIMED rows with `gate_version`.

Gate by **destination**, not kind (V1, V5). In-memory allowlist of LKS group JIDs = ungated, keyed by `allowlist_version` (G5: handoff reads the version in the same statement; mismatch -> reload then classify). Every other WA JID (incl. a reply to a party DM), email, or vault method = gated. Internal (`render`/`reallot`/`sheet_mirror`) = no external recipient; **unknown class = fail-closed**, no handoff (N4). **G4:** the handoff writes `dest_class` from this classification (overwrites any producer value). Then, on a gated dest: **both** FR-133 (global, default CLOSED) and FR-132 (`party_send_switch`, default OFF, suppliers too), except FR-118 DO pack which is FR-133 only (PRD). Global CLOSED blocks all gated dests even if a party is ON. Switch never auto-ON (B2).

Linearization (V2): handoff reads gate + `party_send_switch` `FOR SHARE`; close takes the gate `FOR UPDATE` and **bumps `gate_version`** (G7; open does the same). A row whose handoff COMMIT finished before the close COMMIT may complete that attempt; nothing handed after the close can. Stamp `gate_version` on the handed row. Party-row lease `claim_until` <= 30 s (N3). **G2:** the pull/deliver response carries relative `lease_ms_left` = DB `claim_until - now()` at release (no absolute time on the wire, F9). The bridge sets a monotonic deadline at receipt minus a 2 s margin (poll transit + GOWA) and **drops, not sends**, after it; M17 uses in-process `Instant` the same way. On expiry the row returns to NEW and re-checks; it never resends on the old decision. Handoff 3001 at BEGIN or 3006/UNKNOWN on COMMIT -> nothing handed. At-least-once within one handoff; **zero after close**. Fail-closed (V13): a gate-read DB error or timeout does **no handoff**; the row stays NEW and is retried. `HELD_GATED` only when the read **succeeded** and the gate/switch said closed.

**Handoff txn (F8, gated dest, at pull or M17 deliver):** (1) read due row unlocked; (2) `msg_claim FOR SHARE` if present (N1); (3) outbox `FOR UPDATE SKIP LOCKED` + recheck NEW; (4) read `allowlist_version`; reload if mismatch (G5); classify; write `dest_class` (G4); unknown -> no handoff (stay NEW); ungated LKS / internal -> CLAIMED, no gate read; (5) gated: `party_send_switch` + gate `FOR SHARE` (one statement; C-V14 if no / multi party_id); closed or not-all-ON -> `HELD_GATED` (no attempts++, event, then head); open -> stamp `gate_version`, CLAIMED, `claim_until` <= now+30s, return `lease_ms_left`; (6) event only on a transition; (7) `ledger_head` last; (8) COMMIT; (9) **then** release `GatedRow` by value. All N confirm numbers of one trade in this one txn (V12).

**Close/open txn:** setting `FOR UPDATE` + bump `gate_version` (G7) -> event -> head. **Expire txn (G17):** each run reads `outbox.trading_day_end` (default `00:00` IST). Day end = first `trading_day_end` strictly after `held_at` (Clock, never DB now()). Expire when Clock.now >= that -> `HELD_EXPIRED` + FR-2, no send. Held 23:55-00:00 with default 00:00 expires at 00:00 (by design); a key change applies next run.

## 3 C-V14 shared number
A gated row **with** `party_id` uses that party's `party_send_switch`. A reply to a DM from a number mapped to **>1** party with **no** `party_id` is handed only if **all** mapped parties' switches are ON (and the global gate is OPEN); else `HELD_GATED`. U3.26 case: shared number, one party OFF -> DM reply held.

## 4 State x event (party-destined) + HELD_GATED option A
Invariant: no party send whose handoff COMMIT is after the close COMMIT. At-least-once within one handoff; zero after close. **HELD_GATED = option A** (Lakshmana 19:47, relayed Hanuman; closes stale-held): expire at `outbox.trading_day_end` (FR-135, default `00:00` IST); **never auto-send**; log the expiry; manual **one-by-one** resend or drop; **no bulk send on gate open**. `HELD_GATED`/`HELD_EXPIRED` do not increment `attempts` and cannot go DEAD (V10).

|event|NEW|CLAIMED lease live|CLAIMED expired|SENT/DONE|HELD_GATED|HELD_EXPIRED|DEAD|send?|
|---|---|---|---|---|---|---|---|---|
|gate close|next handoff -> HELD|may finish if within `lease_ms_left` (G2, 2 s margin); never send past lease|back to NEW, re-check|already sent, not retracted|stays held|stays|stays|n after close|
|gate open|may handoff new rows|n/a|re-check|n/a|stays held (**no auto-release, no bulk**)|stays; no auto-send|n|held/expired: n until UI one-by-one|
|switch OFF|no handoff for that party|same as close for this txn (all N already decided)|back to NEW, re-check|already sent|stays held|stays|stays|n for that party|
|switch ON|may handoff new rows|n/a|re-check|n/a|stays held (no auto-release)|stays|n|held: n until UI one-by-one|
|gate-read err/timeout|no handoff; stays NEW (not HELD)|n/a|n/a|n/a|n/a|n/a|n/a|n|
|3001 at BEGIN|0 writes; retry|n/a|n/a|n/a|n/a|n/a|n/a|n|
|3006 on handoff COMMIT|nothing handed; retry same key|n/a|n/a|n/a|n/a|n/a|n/a|n|
|core crash|worker resumes NEW|lease expiry -> NEW, re-check|re-check|ack idempotent|held; no attempts++|stays|stays|per row|
|bridge restart|n/a|re-fetch; no local replay; new GatedRow must pass choke|re-fetch as NEW|dup/ack rules|n/a|n/a|n/a|only after new handoff|
|lease expiry/takeover|n/a|return NEW, re-check; never use old `gate_version`|same|n/a|n/a|n/a|n/a|only after new handoff|
|retry/backoff|retry handoff|n/a|re-check|n/a|no attempts++; not DEAD|same|stays|per handoff|
|trading-day end (G17)|n/a|n/a|n/a|n/a|first end after `held_at` -> `HELD_EXPIRED`; log; no send|stays|n|n|
|UI release (one id)|n/a|n/a|n/a|n/a|one FR-2; then NEW/handoff; pace only these|same one-by-one resend|n|y if gates pass|
|UI drop (one id)|n/a|n/a|n/a|n/a|one FR-2; drop, no send|same|n|n|

Model-check (**U3.26** sole owner for this delta): this table + C-V14 + option A + G2/G4/G9. Broken variants that **must fail**: cached gate read; kind-class; local replay; auto-release or bulk send on open; unknown class allowed; send past lease; outbox-then-claim; **mislabeled `dest_class` still gated** (G4); mint/`Deserialize`/`Clone` of `GatedRow` outside M21 (G1, trybuild). Named cases: **300 ms skew + slow poll -> no send past lease** (G16); **held 23:59:59, end 00:00, release race at 00:00 -> CAS one winner** (G17). Attach both outputs.
