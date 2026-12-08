#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::arithmetic_side_effects)]
//! U1.34 M16 DO code checks: the order, block cases and mixed-issuer reject that replace the human
//! checker before a DO goes out (03-hld-modules §2 M16; 02-prd FR-89, FR-90, FR-91).
//!
//! The checks read only and never write. `DoChecks::checks` matches `DoService::checks`: it
//! validates the request, asks the read-only `DoFactsLookup` seam once, then runs `evaluate`. The
//! same `evaluate` also runs inside pack (CR-094): `DoIssuer::pack` reads the facts in the pack txn
//! after the trade lock, sets the collectors with [`set_request_collectors`] and blocks with the
//! same error, so `checks` is a lock-free preview of what pack enforces.
//! The checks run as one fixed array, in this order; the first failure returns `BLOCKED_DO`
//! (2006) with one field naming the check:
//!
//! | # | rule | FR | blocks when | field path |
//! |---|------|----|-------------|------------|
//! | 1 | `mixed_issuer` | 91 | trades do not all share one issuer | `trade_ids[<i>]` |
//! | 2 | `mixed_counterparty` | 91 | trades do not all share one counterparty | `trade_ids[<i>]` |
//! | 3 | `mixed_logistics` | 91 | trades do not all share one logistics firm | `trade_ids[<i>]` |
//! | 4 | `price_unfixed` | 90 | any trade's price is not fixed | `trade_ids[<i>]` |
//! | 5 | `no_allotment` | 89 | no allotment, or it has no bars | `trade_ids` |
//! | 6 | `invoice_unlinked` | 89/90 | no linked invoice, or its number is blank | `invoice_no` |
//! | 7 | `invoice_bars_mismatch` | 89/90 | invoice bars are not the allotted bars | `invoice.bars` |
//! | 8 | `invoice_totals_mismatch` | 90 | invoice weight total differs | `invoice.totals` |
//! | 9 | `collector_mismatch` | 90 | no authority letter, no presented collector, or their names or last 4 differ | `collector` |
//!
//! `<i>` indexes the request's `trade_ids`. No check compares rates or amounts, so a multi-rate DO
//! passes and an amount difference never blocks.
//!
//! When every check passes, `Ok(Some(_))` carries the non-blocking `invoice_amount_mismatch`
//! warning (CR-087) if the invoice net and the allotted amount differ by more than 100 paise
//! (`INVOICE_AMOUNT_WARN_PAISE`; exactly 100 does not warn). The allotted amount is, per trade,
//! `(allotted weight_e4 x (premium_paise + mcx_paise) + 5000) / 10000` (half-up to paise, as the
//! invoice's `net_extra_amount_paise`), summed over the trades. If any trade lacks a rate the
//! amount is `None` and `Ok(Some(_))` carries the non-blocking `rate_missing` warning instead, with
//! no allotted amount (CR-107); no rate is invented and no partial sum is used.
//! An empty or repeated trade id is `VALIDATION`, an unknown trade `NOT_FOUND`, a malformed lookup
//! result `INTERNAL`; a lookup error is returned unchanged.
//!
//! Collector (CR-086, ADR-026): both sides come from the request, never from the lookup or from
//! history. `DoChecks::checks` sets `expected_collector` to the body's `authority_letter` and
//! `presented_collector` to its `collector`, discarding whatever the lookup returned. Rule 9 passes
//! only when both are present, the names are equal after normalising (trim, collapse each run of
//! Unicode whitespace to one space, `str::to_lowercase`; exact otherwise, no fuzzy match) and the
//! last 4 are equal. A presented collector with no letter is blocked: an ID alone is not authority.
//!
//! Aadhaar: the collector is held only as `AadhaarLast4` (4 digits, never more, defined in
//! `toolaah_ports`), and no error, detail or field ever carries collector digits.
//!
//! Budget: 04-lld/01-budgets-core.md row M16 (5/30/80 ms, 8 MB, check list fixed array).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod facts;
mod rules;
mod run;

pub use facts::{Allotment, DoFacts, LinkedInvoice, LogisticsFirmId, Totals, TradeFacts};
pub use rules::{
    COLLECTOR_MISMATCH, INVOICE_AMOUNT_MISMATCH, INVOICE_AMOUNT_WARN_PAISE, INVOICE_BARS_MISMATCH,
    INVOICE_TOTALS_MISMATCH, INVOICE_UNLINKED, MIXED_COUNTERPARTY, MIXED_ISSUER, MIXED_LOGISTICS,
    NO_ALLOTMENT, PRICE_UNFIXED, RATE_MISSING, evaluate,
};
pub use run::{DoChecks, DoFactsLookup, set_request_collectors};
pub use toolaah_ports::AadhaarLast4;
