# U2.64 Q-1..Q-4 real-name check

First checked on 2026-12-06 against `origin/main` at `e8a898d` (U2.61 #633, U2.62 #634, CR-064
#610/#630, CR-060 and U2.63 #637 merged). Re-checked in round 3 after the rebase onto `origin/main`
at `c80de38` (CR-063 #644 merged: `0218_extra_short_settlement_q2_net.sql`). Every table, column, index, seam and function name the three modules
use comes from the landed migrations and code below, not from the LLD file names. No semantic
change.

## Q-1..Q-4 (data §1)

| Q | LLD name | Name used | Source |
|---|---|---|---|
| Q-1 | invoice "ISSUED" / "status not ISSUED" | `invoice.issued_at IS NOT NULL` / `IS NULL`, read under the B2 lock as `CurrentInvoice.issued_at` | `contracts/sql/0215_net_ask_event_note.sql` |
| Q-2 | `allocation.do_id` | not used here | `0215_net_ask_event_note.sql` |
| Q-3 | `invoice_line (invoice_id, net_id, amount_p)` | same columns plus `trade_id` NULL and `rate_paise` = `fix_rate_p`, written through CR-064 `write_invoice_line` (`INVOICE_LINE_INSERT`) | `0215_net_ask_event_note.sql`, `crates/toolaah-docs/src/invoice/net_line.rs` |
| Q-4 | note `kind='NET_EXTRA'` / `'NET_SHORT'` | `note.net_kind` (`NET_EXTRA` / `NET_SHORT`); `note.kind` stays `CN` / `DN` | `0215_net_ask_event_note.sql` (`note_net_kind_check`) |

## Tables, columns and indexes

| LLD name | Name used | Source |
|---|---|---|
| `delivery_net (id, status, party_id, do_id, net_e4, petis, w_e4, fix_mcx_p, fix_prem_p, fix_rate_p)` | same | `0214_delivery_net.sql` |
| statuses EF, EB, PD, ST, FU, Z | `AWAIT_FIX`, `EXTRA_BILLED`, `PRICE_DIFF_AWAIT_FIX`, `SETTLED`, `FULFILLED`, `NET_ZERO` | `0214_delivery_net.sql` status CHECK |
| `delivery_net_trade (net_id, trade_id, w_e4)` (`w_t_e4`) | same | `0214_delivery_net.sql` |
| `delivery_net_credit (net_id, credit_e4)` | same | `0214_delivery_net.sql` |
| `delivery_net_invoice (net_id, invoice_chain_root_id)`, PK `net_id` | same; `ON CONFLICT (net_id) DO NOTHING` | `0214_delivery_net.sql` |
| `note.net_id`, `note.linked_inv_no` | same | `0215_net_ask_event_note.sql` |
| note `amount_p` (txn2 §1 B4) | no paise column: `note.amount_rupee` (FR-45 rupee of `amount_p`; see spec Assumptions) | `0200_note.sql` |
| note snapshot | no snapshot column: kept in `note.reason` | `0200_note.sql` |
| `note.settlement_id` NULL | nullable since `0214_note_settlement_nullable.sql` | `0214_note_settlement_nullable.sql` |
| `invoice (id, invoice_no, issuer_id, issued_at, chain_root_id, is_current)` | same; B2 is CR-064 `sql::INVOICE_LOCK_CURRENT_BY_ROOT` | `0206_invoice.sql`, `0215_net_ask_event_note.sql` |
| `doc (id, current_ver)`, `doc_version (doc_id, ver)` | same | `0004_docs_vaults_templates.sql` |
| `ask (id, kind, payload, state, answer, version, updated_at)`, kind `net_fix` | same; stored answer keys `fix_mcx_p`, `fix_prem_p`, `fix_rate_p` (U2.63 `fix_answer_json`) | `0005_ask.sql`, `0215_net_ask_event_note.sql` |
| `ux_note_net_issued` | same (alert list) | `0215_net_ask_event_note.sql` |
| `ux_event_net` | same (alert list) | `0215_net_ask_event_note.sql` |
| `ux_inv_line_net` | same (alert list; also CR-064 `InvoiceError::State` from the net line INSERT) | `0215_net_ask_event_note.sql` |
| 0218 q2 trigger | function `event_extra_short_settlement_guard()` replaced in place; the 0212 trigger and index are unchanged | `0218_extra_short_settlement_q2_net.sql` |
| 0218 net q2 rows | `invoice_line.net_id` or `note (net_id, net_kind = 'NET_EXTRA', status = 'ISSUED')` | `0218_extra_short_settlement_q2_net.sql` |
| `toolaah:invoice_issued` | same (2024) | `0215_net_ask_event_note.sql` |
| lock order | `contracts/sql/lock_order.txt` (CR-061), `toolaah_notes::settle::LOCK_ORDER` | |

## Seams and functions

| LLD / spec name | Real name | Use |
|---|---|---|
| U2.63 bill path seam | `toolaah_delivery::net_ask::NetBill::bill` (returns `NetBillOutcome::{Line, NetExtraNote}`) | `toolaah_docs::net_invoice_link::bill_path` is its body (core-bin wires it) |
| U2.63 settle seam | `toolaah_delivery::net_ask::NetSettle::settle` (steps 2-6; returns `Refused`, `RateIncomplete`, `Settled`) | `toolaah_notes::net_settle_note::NetNotes::settle` is its body; `NetNoteError::Refused` / `RateIncomplete` map to the two outcomes |
| U2.63 member rate check | `toolaah_delivery::net_ask::NetMemberRates` | not implemented here (wiring); the settle body re-checks and returns 2031 |
| CR-064 N2 amount | `toolaah_docs::invoice::net_extra_amount_paise` | called; no second copy |
| CR-064 net line writer | `toolaah_docs::invoice::{write_invoice_line, InvoiceLineStore, NewInvoiceLine, LineAmount::NetExtraE4}` | called for the unissued arm |
| CR-060 N1 stamp | `toolaah_delivery::extra_short::net_settle_stamp::stamp_net_members_closed_short` | production body of `NetSettleStore::stamp_members`; SQL not copied |
| U2.57 sign rule | `toolaah_notes::short_settle_note::{ShortSettleSign, note_kind, direction}` | reused |
| U2.26 issue steps | `NoteStore::{series_lock, series_advance, number_insert}`, `Notes::{seed_next, number_format}`, `fy_label`, `render` | reused; only the note INSERT is new (`NetSettleStore::net_note_insert`) |
| FR-45 rupee rounding | `toolaah_types::Money::round_rupee` | NET_EXTRA amount |

## Where the landed seam splits the steps differently

- txn2 §5 step 7 (ask CAS ANSWERED) is the caller's in the landed U2.63 flow (`net_ask::flow`
  runs `FIX_ASK_ANSWER_CAS_SQL` after `NetSettle::settle`). The settle body here runs steps 2, 2b,
  3, 4, 5, 6 and returns the events; it does not touch `ask`, so the ask is not CAS'd twice. The §5
  order is kept.
- The `NetRow` the U2.63 seams pass has no `party_id` or DO doc id. The settle body takes the
  party as input (`NetSettle.party`); the bill path takes `party_id` and `do_doc_id`
  (`NetBillRequest`). The link txn reads both under its own net lock.
- The linked invoice read (no lock) runs at step 5 even when the amount is 0, because the
  `SHORT_PRICE_DIFF` events carry `inv_no`.

## CR-063 0218 guard (landed)

What `0218` checks on an `extra_short_settlement` event, and how the two event builders meet it.
No key beyond the api §6 list is required, so none is added (req 13).

| 0218 rule | `EXTRA_BILLED` (net_invoice_link) | `SHORT_PRICE_DIFF` (net_settle_note) |
|---|---|---|
| `object_type = 'trade'`, digits-only `object_id` | member trade id | member trade id |
| `rate_paise` a JSON integer > 0 | `fix_rate_p` | `fix_rate_p` |
| `net_id` a JSON number of digits (net EXTRA_BILLED branch, `has_net`) | written unquoted | written unquoted (not checked by 0218 for this kind) |
| no `invoice_id` / `invoice_line_id` | none | none |
| net q2 row exists before the event | bill path B writes the line or the NET_EXTRA note before the one head call | n/a |

Pinned by `net_invoice_link_after_meets_0218_net_q2` and `net_settle_note_after_meets_0218_guard`,
which read the 0218 file at test time. The EXTRA_BILLED keys and order stay those of U2.63's
`net_extra_billed_event`.

The settle-body/ask-CAS split (round 1 review finding 2) is unchanged: CR-063 did not touch
`net_ask/**`, and `net_ask::flow` still runs `FIX_ASK_ANSWER_CAS_SQL` after `NetSettle::settle`
(and after `NetBill::bill`). CR-063's only other code change makes `net_fix` asks exempt from age
expiry (`ASK_EXPIRY_EXCLUDE_CARRY_SETTLE`), which keeps the OPEN ask the caller CASes.
