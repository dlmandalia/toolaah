//! U2.33 M20 pack-list gate: the pack-list ask opens only when M16 emitted a packing-list part
//! (02-prd-channels FR-124; 03-hld-delta-v027 §2 SC-15; 04-lld/05-delta-v027-layout.md §1).
//!
//! The only input about the sale is the parts M16 emitted. With `DocKind::PackingList` among them
//! the gate opens one ask through `Asks::open`; without it the gate calls nothing and writes nothing
//! (FUTURE and HOLD sales). `AskKind` has no pack-list kind, so the ask uses `AskKind::File`
//! (evidence/U2.33/defects.md D2). The caller builds `chat_jid` and `payload`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use toolaah_ports::{AskKind, AskOpen, AskRef, Asks, DocKind, Error};

/// Opens the pack-list ask once when `emitted` has a packing-list part; otherwise `Ok(None)`, 0 calls.
pub async fn open_if_emitted(
    asks: &dyn Asks,
    emitted: &[DocKind],
    chat_jid: impl Into<String>,
    payload: impl Into<String>,
) -> Result<Option<AskRef>, Error> {
    if !emitted.contains(&DocKind::PackingList) {
        return Ok(None);
    }
    let ask = AskOpen::new(AskKind::File, chat_jid, payload);
    asks.open(ask).await.map(Some)
}
