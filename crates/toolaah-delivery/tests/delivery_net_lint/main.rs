//! U2.65 F8 `delivery_net` lock lint incl. R-3 (04-lld/12-delta-v061-txn.md §1-§2; txn §3 and
//! txn2 §1-§5 for the fixture plans; ADR-017; ADR-024 R9).
//!
//! Std-only. The slot order is read from `contracts/sql/lock_order.txt` at run time; no copy is
//! kept here. Each txn plan is prefix + one arm + suffix (sibling arms are never joined) and every
//! linearised path is checked for the order, single, trade-before-net, m11a and m11b rules. The
//! plans are fixtures modelled step by step on the LLD; the handover, fix, link, pick and settle
//! code is linted where it lands (U2.62-U2.64). m11c scans the production source for ask expiry
//! statements.

mod fail;
mod fixtures;
mod lint;
mod m11c;
mod pass;
mod plan;
