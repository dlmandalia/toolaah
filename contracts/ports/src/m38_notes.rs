//! M38 ports: CN/DN notes and qty-cut settle (03-hld-modules §2, ADR-020).

/// CN/DN issue, `-Rn` edit, and cancel-burn.
pub trait NoteService: Send + Sync {}

/// Quantity-cut settle.
pub trait SettleService: Send + Sync {}
