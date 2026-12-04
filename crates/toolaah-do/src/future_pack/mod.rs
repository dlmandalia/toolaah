//! U2.33 M16 future pack: no packing-list part while a sale is not DUE (02-prd-channels FR-124;
//! 03-hld-delta-v027 §2 SC-15; 04-lld/05-delta-v027-layout.md §1).
//!
//! The caller supplies the sale's `DueState` (M09 `due_state`); this module never computes it. A DUE
//! sale gets the FR-118 document parts: DO, packing list, authority letter. A FUTURE or HOLD sale gets
//! no pack at all, so there is no packing-list part, and that omission is never a missing part, so it
//! can never raise 2006 `BLOCKED_DO`. M20 opens the pack-list ask only when these parts include
//! `DocKind::PackingList`. Collector ID is not a `DocKind` and is not modelled here.

use toolaah_ports::DocKind;

/// Sale due state supplied by the caller; mirrors U2.30 `due_state` (evidence/U2.33/defects.md D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DueState {
    /// Delivery day has come: the pack is assembled.
    Due,
    /// Delivery day is later than today: no pack.
    Future,
    /// No promised date: no pack.
    Hold,
}

/// Document parts M16 emits for a sale: the FR-118 parts when DUE, none otherwise (FR-124).
pub fn pack_parts(due: DueState) -> Vec<DocKind> {
    match due {
        DueState::Due => vec![DocKind::Do, DocKind::PackingList, DocKind::AuthorityLetter],
        DueState::Future | DueState::Hold => Vec::new(),
    }
}

/// Parts of `pack_parts(due)` absent from `present`, in pack order; always empty when not DUE.
pub fn missing_parts(due: DueState, present: &[DocKind]) -> Vec<DocKind> {
    pack_parts(due)
        .into_iter()
        .filter(|part| !present.contains(part))
        .collect()
}
