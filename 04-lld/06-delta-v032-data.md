# LLD W2/W3 delta v0.32: contacts, payable, outbound data + APIs v0.2, 27-11-26
Nila. Additive on W2 37 / INDEX 192 (`05-delta-v027-*`). Sources: `03-hld-delta-v032.md` v0.4, ADR-021, Indrajit G3-delta PASS 19:47, G4-delta R1, Lakshmana 19:47 (option A) + 19:57 (B1) + 19:58 (FR-135). Do not edit 03-hld*/ADRs/gates/decisions. **CR-029** (M00, contracts-v1.2): new files only. No W0/W1 `mod`/`lib.rs` edits; those land in **U2.39** after W1 + U2.37/U2.38. No new module (38 stays). Handoff / F8: `06-delta-v032-txn.md`. Units: layout. Budgets: budgets.

## 1 Contacts + per-party switch (FR-74, FR-132; U2.40)
`party_contact`: nickname 1:N WA numbers; each number is a row with its source msg id. Distinct nicknames stay distinct. Unique `(party_id, number)` (V14): a number MAY be shared; nothing is merged. **No switch on `party_contact`** (G3). The send switch is per **party**: table `party_send_switch(party_id` PK, `send_on` default OFF, `version`) at the F8 `party` slot. Clerk verifies by group confirm; FR-75 save keeps `send_on` **OFF**; ON only manually in Settings; never auto-ON (B2). A flip bumps `version`. Handoff locks `party_send_switch FOR SHARE ORDER BY party_id`.

**C-V14:** a row **with** `party_id` uses that party's `party_send_switch` (and both gates). A reply to a number shared by **>1** party with **no** `party_id` is handed only if **all** mapped parties' switches are ON (and FR-133 OPEN); else `HELD_GATED`. Details + U3.26 case: txn §3.

## 2 Confirmation + payable (FR-73, 130, 131; U2.42, U2.43)
v1 confirmations = **client trades only** (B1). Enqueue only when complete **and both** premium and MCX are booked (Lakshmana 21:06; PRD v0.39). If either is missing: 0 rows, **no** omit-line + FR-2 warn (FR-141 removed). INCOMPLETE or supplier/purchase: 0 rows. All N numbers in one handoff txn (V12). Template: Religo header/sign-off; client-side Buy/Sell; serial, time, product, qty. **No 'Rate Applied' line.** Render `Reference Rate (MCX)` then signed `Premium`, both per booked unit. `excl. GST` ON (default ON, FR-138): `(excl. GST)` after Reference Rate (MCX); OFF: absent. **Client Buy** payable from net (MCX + premium); wording FR-131. **Client Sell:** confirm, no payable line. No supplier confirm in v1.

**Payable (Client Buy only, V8, G13 ruled Lakshmana 20:10 = PRD FR-45/59/130; G18).** `fn payable(bill_paise: i64, tds_ppm: u32) -> Result<i64, PayableError>` (`PayableError = Overflow | InvalidInput`). Input and output are **paise**; output is always a multiple of 100 (whole INR). `i128` intermediate, no floats. Default TDS 0.1% = 1000 ppm. Whole INR, `.50` up (FR-45). Fixed order, all i128: `gross = (b * 103 + 5_000) / 10_000 * 100`; `tds = (b * ppm + 50_000_000) / 100_000_000 * 100`; `payable = gross - tds`. `Err(Overflow)` if a step exceeds i64; `Err(InvalidInput)` if `bill_paise < 0` or `tds_ppm > 1_000_000`. **No assert/panic.** No mid-step round. **No round-off line on the confirmation**; invoice still shows FR-45 round-off (B3). Goldens (U2.42), exact integer script; **all money columns in paise**:

|case|bill_paise|tds_ppm|gross (paise)|tds (paise)|payable (paise)|
|---|---|---|---|---|---|
|serial 111 (= INR 146,546,660)|14654666000|1000|15094306000|14654700|15079651300|
|straddle (gross INR 597.40, tds 0.58)|58000|1000|59700|100|59600|
|max bill|8954730132868714417|1000|9223372036854775800|8954730132868700|9214417306721907100|
|0.05%|14654666000|500|15094306000|7327300|15086978700|

Overflow bound: max bill (tds_ppm=1000) is 8954730132868714417 (gross 9223372036854775800); +1 -> Overflow. Serial 111 payable 15079651300 paise = INR 150,796,513.

Product list (FR-134, B4): Settings, editable by any user (FR-4). Confirmations and trades take the product name from this list.

## 3 Migrations (CR-029; U2.39)
- `contracts/sql/0202_party_contact.sql`: `party_contact(id, party_id` FK, `number`, `nickname`, `source_msg_id`, `at)` — **no switch col** (G3); `UNIQUE (party_id, number)`. `party_send_switch(party_id` PK FK, `send_on` default OFF, `version` int not null default 1).
- `contracts/sql/0203_outbox_gate.sql` (additive; do not edit merged 0012): `outbox` add `party_id` nullable, `gate_version` int nullable, `dest_class` (`lks_group`|`wa_jid`|`email`|`vault`|`internal`) **nullable until handoff**, `held_at` timestamptz. **G4:** producers cannot set `dest_class` (insert as NULL); the handoff **overwrites** it from its own allowlist classification; the V4 CHECK is on that written value: a `CLAIMED` row with `dest_class` not in (`lks_group`,`internal`) has `gate_version NOT NULL`. State CHECK adds `HELD_GATED`|`HELD_EXPIRED` (`CLAIMED` = HANDED + lease). Partial index `(party_id) WHERE state='HELD_GATED'`; `(held_at) WHERE state='HELD_GATED'`. No `attempts++` in `HELD_*` (V10).
- Settings seed + CHECK (0203, tests in **U2.41**): `outbound_gate` default CLOSED + `gate_version` (G7: open/close UPDATE bumps it; handoff/release stamps the current value); `payable_wording`; `product_list`; `lks_jid_allowlist` + **`allowlist_version`** (G5: allowlist write = Settings + FR-2 event + bump; handoff reads `allowlist_version` in the same statement; mismatch -> reload then classify); **`outbox.trading_day_end`** (FR-135; seed default `'00:00'`; CHECK `HH:MM` 00:00-23:59, always IST; expiry job reads this key each run, no hardcoded time). Pace N/min applies only after explicit UI release.

**GatedRow (G1, U2.44, not contracts):** `pub struct GatedRow` lives in `crates/toolaah-outbox` (M21; under `src/handoff/**`). Fields private; no `Deserialize`/`Clone`/`Copy`/`Default`; consumed by value (`deliver(self)`); carries `outbox_id`, `gate_version`, lease deadline. Consumer port traits that take `GatedRow` live in `toolaah-outbox` (`src/handoff/**`); M17/route impls depend on that crate; no handle trait in contracts. `trybuild` compile-fail: mint outside M21, clone, deserialize. CI `rg` lint rejects `GatedRow {`. **No** `contracts/ports/gated_row.rs`. For the Node bridge the type is not available: the guarantee is `GET /v1/wa/outbox` serving only `CLAIMED` rows that have `gate_version` (plus the V4 CHECK).

## 4 APIs (U2.45)
Auth required. Actor on FR-133 / held actions = the authenticated UI/WA sender, not free text (V15). No bulk-release endpoint (option A). **G6:** handoff runs inside `GET /v1/wa/outbox` (pull time) and at M17 deliver time — not a pre-handing worker. The pull returns only `GatedRow` / CLAIMED+`gate_version` items, after that handoff COMMIT, with relative `lease_ms_left` (G2; txn §2).

|method|path|notes|
|---|---|---|
|GET/POST/PATCH/DELETE|`/v1/parties/{id}/contacts`|1:N numbers; unique `(party_id, number)`; no switch here|
|PATCH|`/v1/parties/{id}/send-switch`|{on: bool}; bumps `party_send_switch.version`; never auto-ON|
|GET/PATCH|`/v1/settings/products`|product list (FR-134)|
|GET/PATCH|`/v1/settings/payable-wording`|default RTGS line|
|GET/PATCH|`/v1/settings/lks-allowlist`|JID list; write bumps `allowlist_version` + FR-2 (G5)|
|GET/PATCH|`/v1/settings/outbox.trading_day_end`|FR-135; `HH:MM` IST; default `00:00`|
|GET|`/v1/settings/outbound-gate`|{state OPEN\|CLOSED, gate_version}|
|POST|`/v1/settings/outbound-gate/close`|setting FOR UPDATE; **bumps `gate_version`** (G7); FR-2; head|
|POST|`/v1/settings/outbound-gate/open`|confirm + `approval_text` required; bumps `gate_version`; FR-2 records approval; no user mgmt (T2b/B5)|
|GET|`/v1/outbox/held`|`HELD_GATED` + `HELD_EXPIRED`; no bulk action|
|POST|`/v1/outbox/held/{id}/release`|one row; one FR-2; then NEW/handoff if gates pass (stamps `gate_version`); pace only these; **2011** if still gated|
|POST|`/v1/outbox/held/{id}/drop`|one row; one FR-2; no send|

## 5 Errors (00-error-codes; our 2000s, next after 2010)
|code|name|HTTP|when|
|---|---|---|---|
|2011|GATE_STILL_CLOSED|409|UI release while FR-133 CLOSED or (for a party row) switch OFF|
|2012|APPROVAL_REQUIRED|400|FR-133 open without confirm + approval_text|
|2013|DEST_CLASS_UNKNOWN|500|unknown dest class (fail-closed; no handoff; N4; should not reach API)|

3001 QUORUM_LOST (HTTP 503) at handoff BEGIN and 3006 HELD on COMMIT: nothing handed (reuse). 2001 stays version/If-Match. No new 3000s.
