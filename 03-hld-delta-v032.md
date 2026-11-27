# toolaah HLD part: delta v0.32 (FR-73 rework, FR-130..134) (G3-delta) v0.6, 27-11-26
Part of `03-hld.md`. Vishwakarma. PRD v0.32, Lakshmana 18:59+19:00, T3; Indrajit R1 V1-V15. ADR-021. Log `_reviews/vishwakarma-g3-delta-v032.md` (R2, D2, R3, R3b, R3c).

## 1 Additive only
W0 (`contracts-v1`) and W1 are untouched. **CR-029** (M00; `contracts-v1.2`): new files only — contacts SQL, `party_send_switch`, settings keys, outbox kinds, events, ports, paths. **No `mod`/stub/`lib.rs` edits in W1 crates.** Those go in **U2.39** after W1 closes and after U2.37/U2.38. No new module (38 stays). Single writer (ADR-003), Rust, no env, API-first.

**Baseline before this delta** (Lakshmana / Nila): **U2.38** is the M16 DO `-Rn` consumer (FR-99, G8). W2 = **37 active**, issues **192**. The v027 G8 line "consumer unassigned" is superseded here; `03-hld-delta-v027.md` is at cap and was not edited.

## 2 Design
**Contacts (FR-74, FR-73 rework).** `party_contact`: nickname 1:N WA numbers; each number is a row with its source msg id. Distinct nicknames stay distinct (NAKODA vs dalaji). Unique `(party_id, number)` (V14): a number MAY be shared; each party's sends follow its `party_send_switch` (per party, not per number); nothing merged. Clerk verifies numbers by group confirm; FR-75 save keeps `send_on` OFF; ON only manually in Settings; never auto-ON (B2).

**Confirmation (FR-73, FR-130, FR-131).** v1 confirmations are **client trades only** (B1). WHEN a client trade **completes**, enqueue AMS "Order Confirmed" to the client's saved numbers. INCOMPLETE or a **supplier/purchase** trade: 0 rows. All N numbers in **one handoff txn** (V12). Template (read-only) `/workspace/bullion/templates/client-booking-confirmation.md`: Religo header/sign-off; client-side Buy/Sell; serial, time, product, rate, qty. **Client Buy** has the payable line (FR-131 wording, default `RTGS PAYABLE AFTER TDS(<rate>) = <amount>`). **Client Sell:** confirm, **no payable line**. No supplier confirm in v1; purchase formula later (non-blocking).

**Payable (FR-130, FR-59, FR-45, V8).** Calc in paise, `i128` intermediate, no floats. TDS rate is integer **ppm** per trade (default 0.1% = 1000 ppm). Fixed order: `gross = round_half_up_rupee(bill_paise x 103 / 100)`; `tds = round_half_up_rupee(bill_paise x rate_ppm / 1e6)`; `payable = gross - tds` (rupees); assert `payable >= 0`. `.50` up, no mid-step round (FR-45). **Client Buy only** (B1). **No round-off line on the confirmation**; invoice still shows FR-45 round-off (B3). Goldens (U2.42): serial 111 (146,546,660 x 1.03 = 150,943,060; TDS 146,547; payable 150,796,513); a straddle case; max bill (i128); rate 0.05% (500 ppm).

**Product list (FR-134, B4 done).** Settings product list, editable by any user (FR-4). Confirmations and trades take the product name from this list.

**Outbound send gate (FR-132, FR-133, ADR-021, V1-V2, T3).** One choke: the **handoff** `NEW -> HANDED` (CLAIMED + lease). This **is** Lakshmana T3: the check at dispatch after dequeue, right before the consumer call (bridge pull, M17 SMTP, M17 WhatsApp, manual/admin). Not a second later check. Every consumer takes a `GatedRow` minted in toolaah-outbox (private ctor there, not contracts) (V4); the bridge pull and `VaultDelivery` accept only that type. No local replay of party sends (wa-path :67): after restart or lease expiry the bridge **re-fetches** from core and must pass the choke again.

Gate by **destination**, not kind (V1, V5). In-memory allowlist of LKS group JIDs = ungated (no DB read). Every other WA JID (incl. a reply to a party DM), email, or vault method = gated. Internal (render/reallot/sheet_mirror) = no external recipient; unknown class = fail-closed (N4). Then, on a gated dest: **both** FR-133 (global, default CLOSED) and FR-132 (`party_send_switch`, default OFF, suppliers too), except FR-118 DO pack which is FR-133 only (PRD). PRD wins for FR-75 and FR-117 (both gates, T1/V5). Global CLOSED blocks all gated dests even if a party is ON. FR-133 flip = operator Settings write + confirm step + FR-2 event recording Dipen's approval text; no user mgmt (T2b/B5). Actor = authenticated UI/WA sender, not free text (V15). Switch never auto-ON (B2).

Linearization (V2): handoff reads gate + `party_send_switch` `FOR SHARE`; close takes the gate `FOR UPDATE`. A row whose handoff COMMIT finished before the close COMMIT may complete that attempt; nothing handed after the close can. Stamp `gate_version` on the handed row. Lease `claim_until` <= 30 s (N3); never send a party row past it; physical sends after close <= lease. On expiry the row returns to NEW and re-checks; it never resends on the old decision. The `GatedRow` is released to the consumer **only after** the handoff COMMIT returns (ack rule). Handoff 3001 at BEGIN or 3006/UNKNOWN on COMMIT -> nothing handed. Semantics: at-least-once within one handoff (bridge crash after send, before ack, may duplicate); **zero after close**. A later fetch (restart, retry, manual) is a new handoff and sees the close.

DB CHECK: a handed non-allowlisted row must have `gate_version NOT NULL` (V4). Fail-closed (V13): a gate-read DB error or timeout does **no handoff**; the row stays NEW and is retried. `HELD_GATED` only when the read **succeeded** and the gate/switch said closed. `HELD_GATED` does not increment `attempts` and cannot go DEAD (V10). Partial index `(party_id) WHERE state='HELD_GATED'`. **No auto-release (T2a):** gate/switch open leaves held rows held. Send or drop only from the held-list UI, one FR-2 event per action. Pacing applies only to explicitly released rows. Expires end of trading day (FR-135/136).

Lock order (V6, N1-N2): one F8 everywhere (ADR-017 :16 = LLD txn.md §1). Outbox worker holds no outbox lock while locking an earlier table: read unlocked -> `msg_claim FOR SHARE` -> outbox `FOR UPDATE SKIP LOCKED` + recheck (holding, reallot). Handoff then: `party_send_switch` + gate `FOR SHARE` -> event on a transition only -> head. Txn touching party/`party_send_switch` + earlier table: lock trade/ask first (N2). Close: setting `FOR UPDATE` -> event -> head. `lock_timeout` 1 s.

**Budgets (V7, p99, warm):** classify (in-memory allowlist) < 10 µs; gated handoff = one statement gate+switch `FOR SHARE` <= 2 ms inside the claim/handoff txn; held/released event under head <= 5 ms + COMMIT 50 (transitions only); outbox wake t5->t6 stays <= 50 ms; t6->release p99 <= 55 ms gated (N5); ungated group replies add no DB read (NFR-1 unchanged); gate-close txn p99 <= 100 ms incl. waiting for in-flight handoffs. U3.26 includes a U3.24-style fan-out bench (N numbers). All of this is post-COMMIT outbox, not on the NFR-2 save path.

### 2.1 Outbox state x event (party-destined; V3)
Invariant: no party send whose handoff COMMIT is after the close COMMIT. At-least-once within one handoff; zero after close.
|event|NEW|HANDED lease live|HANDED expired|SENT/DONE|HELD_GATED|DEAD|send?|
|---|---|---|---|---|---|---|---|
|gate close|next handoff sees close -> HELD|may finish if within `claim_until` (<=30 s); never send past lease|back to NEW, re-check|already sent, not retracted|stays held|stays|n after close|
|gate open|may handoff new rows|n/a|re-check|n/a|stays held (no auto-release)|n|held: n until UI release|
|switch OFF|no handoff for that party|same as close for this txn (all N already decided)|back to NEW, re-check|already sent|stays held|stays|n for that party|
|switch ON|may handoff new rows|n/a|re-check|n/a|stays held (no auto-release)|n|held: n until UI release|
|gate-read err/timeout|no handoff; stays NEW (not HELD)|n/a|n/a|n/a|n/a|n/a|n|
|3001 at BEGIN|0 writes; retry|n/a|n/a|n/a|n/a|n/a|n|
|3006 on handoff COMMIT|nothing handed; retry same key|n/a|n/a|n/a|n/a|n/a|n|
|core crash|worker resumes NEW|lease expiry -> NEW, re-check|re-check|ack idempotent|held; no attempts++|stays|per row|
|bridge restart|n/a|re-fetch; no local replay; new GatedRow must pass choke|re-fetch as NEW|dup/ack rules|n/a|n/a|only after new handoff|
|lease expiry/takeover|n/a|return NEW, re-check; never use old gate_version|same|n/a|n/a|n/a|only after new handoff|
|retry/backoff|retry handoff|n/a|re-check|n/a|no attempts++; not DEAD|stays|per handoff|
|UI release (held list)|n/a|n/a|n/a|n/a|one FR-2 event; then NEW/handoff; pace only these|n|y if gates pass|
|UI drop (held list)|n/a|n/a|n/a|n/a|one FR-2 event; drop, no send|n|n|
|trading-day end|n/a|n/a|n/a|n/a|→EXPIRED+FR-2 (FR-135); never auto-sent|stays|n|

Model-check (U3.26 + G4): this table; broken variants that must fail: cached gate read; kind-class; local replay; auto-release on open (T2a); expire-then-auto-send; bulk-send on open.

```mermaid
sequenceDiagram
  participant T as trade M09
  participant N as notify M22
  participant O as outbox M21 handoff
  participant C as bridge or M17
  T->>N: trade complete
  N->>O: enqueue confirm all numbers
  O->>O: dequeue then destination gate
  alt allowlist group
    O->>C: ungated after COMMIT
  else gated and open
    O->>C: GatedRow after COMMIT
  else gated and closed
    O->>O: HELD_GATED
  end
```

## 3 Modules and waves
Existing modules only. Units start after U2.38.
|unit|owner|content|FR|
|---|---|---|---|
|U2.39|W2 integrator v0.32|after W1 + U2.37/U2.38: stubs in M04,M05,M08,M09,M17,M21,M22,M25,M32; CR-029; `GatedRow`; no W1 `lib.rs`|T4|
|U2.40|M05|`party_contact` 1:N + source msg id; unique `(party_id, number)`; `party_send_switch` default OFF|74,132|
|U2.41|M04|global gate default CLOSED; payable wording; product list; allowlist of LKS group JIDs|131,133,134|
|U2.42|M08|payable calc (i128, ppm, fixed order); goldens 111 + straddle + max + 0.05%|130,59,45|
|U2.43|M22+M09|AMS confirm on **client** complete only; Client Buy payable / Client Sell none; INCOMPLETE or supplier = 0; one txn for all N|73,130,131|
|U2.44|M21|handoff choke (T3), allowlist, `GatedRow`, `gate_version`, lease <=30 s, N4 class, `HELD_GATED` stays held on open, EXPIRED EOD, F8 N1/N2 lint|132,133|
|U2.45|M25+M32|routes + UI: contacts, switches, products, wording, FR-133 confirm + approval text, held list (send/drop; one-by-one resend)|74,131-134|
|U3.25|M36|e2e FR-73,74,75,130..134 hidden tests|73,130-134|
|U3.26|M21|§2.1 matrix + V9 races (close vs handoff, restart after close, SMTP pack CLOSED, party DM, read err, 3001/3006, lease re-check, switch OFF mid fan-out) + fan-out bench; broken variants (cached read, kind-class, local replay, unknown class, send past lease, outbox-then-claim) must fail|132,133|

W2 +7 units (U2.39-45) on the 37-active baseline -> **44 active** (U2.23 still held). W3 +2 (U3.25-26). Issues 192+9 = **201**. Ids proposed; Nila assigns in `tasks.md`.

**G7 (v0.32 add-on):** t5->t6 p99 <= 50 ms; t6->release p99 <= 55 ms (gated); measures t5->t7; ungated claim commit = W0; gate-close p99 <= 100 ms / 20 handoffs; N1 lock test; NFR-1/2 unchanged; U3.26 + model-check. Plus C1-C6 / G-VPS / v0.27.

## 4 Coverage (no new NFR; 21/21 stays)
FR-73,75,117: M22,M21,M09,M05 (both gates). FR-74: M05. FR-118: M21,M17 (FR-133 only; still a gated dest). FR-130,131: M08,M22,M04. FR-132: M05,M21. FR-133: M04,M21. FR-134: M04,M09,M22,M32. NFR 1, 2, 16, 17, 18, 23 in `03-hld-nfr.md`.

## 5 Remaining opens
**Business (Hanuman / Dipen):** No opens. B1-B5, T2b, V14 closed as in §§1-2. HELD_GATED expires end of trading day (Hanuman 19:47, A, ADR-021); never auto-sent; no bulk-send; clerk resend one-by-one via the normal path (both gates, new outbox row).

**Technical (Lakshmana / Indrajit):** (1) T1/V5: FR-75/117 both gates. (2) T2a no auto-release; ADR-021 Accepted (T2b). (3) Handed-before-close may finish only within lease (N3); later fetches re-handoff.

## 6 LLD items (Nila)
CR-029: `0202_party_contact.sql` unique `(party_id, number)`; settings (gate + `gate_version`, wording, product list, `party_send_switch`, LKS JID allowlist; paced N/min only after explicit UI release). Held-list send/drop (FR-2 each). FR-133 confirm + approval text. Outbox states + lease + `gate_version`; DB CHECK; `HELD_GATED` index; `GatedRow` in toolaah-outbox (not contracts); events on transition only; ports accept only that. F8 + N1-N2 (ADR-017). N3-N5, V14, expiry A (ADR-021). Payable goldens (Client Buy only). U2.39; INDEX 201. Budgets §2. No auto-release. No local party replay.
