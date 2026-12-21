# LLD W0: DB schema, domain tables (M00, unit U0.4) v0.2, 27-11-26
Nila. Sources: ADR-002/003/004/005/007/010/016, `03-hld.md` §5, `03-hld-channels.md` §4, review `_reviews/indrajit-g3-hld.md` (R1), G4 F5/F14, G3 R2b + Lakshmana 27 Nov. Ledger/infra tables: `00-contracts-db-ledger.md`. PostgreSQL 16, files `contracts/sql/NNNN_*.sql`.

## 1 Conventions
- Money `bigint` paise; qty `bigint` at 1e-4 base unit + `commodity_id`; events carry `unit_code` snapshot (ADR-007). No `float`/`numeric` for money/qty.
- Every writable row: `id bigint generated always as identity`, `version int not null default 1`, `created_at timestamptz`, `updated_at timestamptz`. No DELETE grant to `toolaah_app` on any table, except `party_contact` (0230), because contacts are hard-deleted by `DELETE /v1/parties/{id}/contacts` (`06-delta-v032-data.md`); corrections = reversing event + new version (ADR-003, FR-67).
- Status columns that come from views are never stored (ADR-004).

## 2 Reference
|table|key columns|notes|
|---|---|---|
|unit|unit_code pk, to_gram bigint (1e-4 g)|ADR-007|
|commodity|code uq, name, base_unit fk unit, display_dp, package_name, package_qty, weight_tolerance, spot_const_a, spot_const_b, active|silver kg/4 dp/30 kg/0.001 kg (ADR-007); SPOT constants versioned (ADR-010)|
|legal_entity|name, gstin|excess per legal co (FR-86)|
|party|code uq, display_name, legal_entity_id, tds_rate_bp default 10|ADR-010 S4|
|party_role|party_id, role client\|supplier, uq(party_id, role)|ADR-010|
|party_alias|party_id, alias_norm uq|FR-74, FR-105|
|party_number|party_id, wa_number uq|FR-74|
|party_gst_co|party_id, legal_entity_id|ask on new GST (FR-5)|

## 3 Trades, stock, allocation
- **trade**: side buy\|sell, trade_type, pricing_type FIXED_MCX\|UNFIXED_MCX_LATER\|OUTRIGHT\|SPOT_USD, counterparty_id, commodity_id, qty, qty_packages?, premium_paise?, mcx_paise?, gst_incl_price_paise?, spot_usd_oz_e4?, spot_prem_usd_oz_e4?, fx_usd_inr_e4?, duty_inr_per_unit_paise?, tax_profile jsonb (snapshot), promised_date, price_state OPEN_UNPRICED\|OPEN_PRICED, serial int, ref text uq, void bool, source wa\|ui, src_msg_id?, trade_day date, **dup_key bytea**, **dup_ord smallint default 0**.
  - `uq(commodity_id, side, serial)`; serial from locked `series` row (FR-47 style, ADR-003).
  - **`create unique index trade_dup_key_uq on trade(dup_key, dup_ord) where source='wa' and not void`** (R1 blocker 3). `dup_key = sha256(party_id, commodity_id, qty, premium_paise, trade_day)` computed in M09 (`toolaah-types::dup_key`, golden fixture). 23505 -> `DUPLICATE_HELD` + ask (NFR-25). Group answer "new trade" -> retry with `dup_ord = max+1`.
  - ASSUME: `_e4` fixed-point (1e-4) for USD/FX inputs; FR-58 fixture (53.17+0.55, FX 94.53) fits 4 dp.
- **receipt**: trade_id (buy), received_at, packing_list_asset sha256?
- **bar**: commodity_id, lot, seq, bar_no?, weight bigint, receipt_id, uq(lot, seq), `distinct_of` (same-distinct, FR-103).
- **allocation**: bar_id, trade_id, state PREVIEW\|COMMITTED\|BILLED\|RELEASED\|RECEIVED\|REVERSED, pinned bool, supersedes_alloc_id?, delivery_date.
  - `create unique index allocation_bar_live_uq on allocation(bar_id) where state <> 'REVERSED'` (NFR-16, NFR-24, ADR-017).
- **excess_entry**: legal_entity_id, commodity_id, qty_delta (4 dp base), alloc_id, reverses_id? (FR-86, FR-87).
- **view trade_delivery_v**: allocated_peti, delivered_peti (RELEASED/RECEIVED), delivered_qty, pending = qty - delivered, unallocated, status OPEN\|PART_DELIVERED\|DELIVERED (ADR-004/010, FR-17).

## 4 Documents, vaults, templates (ADR-016 + R1 major 2)
- **asset** (content-addressed, F5; ADR-016, G3 R2b): `asset(sha256 pk, size int check <= 10485760, chunks int, mime, state UPLOADING|COMPLETE)` + `asset_chunk(sha256, seq, bytes <= 65536, pk(sha256, seq))`. Written **before** the ledger txn, one txn per chunk (<= 64 KB), **paced**: >= 50 ms between chunk commits (64 KB to the one VPS standby at 20 Mbps ~ 26 ms WAL; 50 ms = 2x margin), then a final txn verifies sha256 and sets COMPLETE. Doc/event rows reference only a COMPLETE sha. No `ledger_head`, no copy into a second row. GC: nightly delete of UPLOADING (> 24 h) and unreferenced assets (grace 24 h; ASSUME). Bench gate (ADR-016): UI save p99 during a 10 MB upload <= 300 ms; else chunks 32 KB or wider gap.
- **doc**: kind DO\|PROFORMA\|ALLOTMENT\|PACKING_LIST\|AUTHORITY_LETTER, issuer_id?, vault_id?, number text?, delivery_date?, current_ver.
- **doc_version**: doc_id, ver, asset_sha256 fk, state DRAFT\|ISSUED\|SUPERSEDED\|SENT, template_ver, snapshot jsonb (rates, formula, tax), supersedes_ver; uq(doc_id, ver). vN never updated after ISSUED (FR-26).
- **series**: issuer_id, kind, fy text, next_no; row-locked in-txn (FR-47, FR-99 numbers never reused). Allotment file ver per date via uq(doc kind ALLOTMENT, delivery_date, ver) (FR-123).
- **vault**(name, delivery_method email\|whatsapp\|manual, method_cfg jsonb, active); **issuer**(legal_co, gstin, fy_series); **template**(kind, vault_id?, issuer_id?, ver, body_typst?, xlsx_layout?, asset_shas bytea[]); append-only (FR-119, FR-121, FR-122).

## 5 Asks
- **ask**: q_no text uq (`Q-nnn`), kind (alias, merge, gst, unit, ambiguous, do, file, dup), chat_jid, payload jsonb, state OPEN\|ANSWERED\|EXPIRED, answer jsonb?, answered_by (WA sender), claim_key? (FR-5, FR-75). Own txn; 0 business writes before answer.

## 6 Indexes for reads (R1 minor: name them)
`event(object_type, object_id, seq)`, `trade(counterparty_id, trade_day)`, `trade(commodity_id, side, price_state) where not void`, `allocation(trade_id, state)`, `allocation(delivery_date)`, `doc_version(doc_id, ver desc)`, `msg_claim(lease_until) where state='IN_PROGRESS'`, `outbox(due_at) where state in ('NEW','CLAIMED')`. Sized in G4 bench at 5-yr data (events 2 KB x 5,000/day, HLD deploy §4).
