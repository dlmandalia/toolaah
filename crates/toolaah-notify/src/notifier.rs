//! CR-135 (M22): `Notifier`, the `toolaah_ports::Notify` impl (contracts/ports/src/service.rs;
//! evidence/U2.08/defects.md D3).
//!
//! Pure: each method passes straight through to the existing builder in `confirm` or `file_send`,
//! with no state and no outbox, DB, clock, network or file call. It only returns the text; the
//! caller (M24) enqueues it to the outbox (04-lld/01-budgets-core row M22).
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use toolaah_ports::{DocVersion, Error, ErrorCode, Notify, Trade};

use crate::{confirm, file_send};

/// The M22 `Notify` port over the fixed text builders (03-hld-modules §2 M22).
#[derive(Clone, Copy, Debug, Default)]
pub struct Notifier;

impl Notify for Notifier {
    fn confirmation(&self, trade: &Trade) -> Result<String, Error> {
        confirm::confirmation(trade)
    }

    fn group_note(&self, code: ErrorCode) -> Result<String, Error> {
        confirm::group_note(code)
    }

    fn file_send(&self, doc: &DocVersion) -> Result<String, Error> {
        file_send::file_caption(doc)
    }
}
