//! U1.45 M20 "Give me a contact number" ask (03-hld-modules §2 M20; 02-prd-channels FR-75, FR-5, FR-117).
//!
//! FR-75 flow: when a party has no saved WhatsApp number, `open_contact_ask` opens one group ask
//! through `Asks::open` with the text `CONTACT_ASK_TEXT`; if it has one, it returns `SendNow` and opens
//! nothing. `answer_contact_ask` reads one number out of the reply (`parse_contact_number`), answers
//! the ask, then saves the number with `PartyService::add_number`, and returns `ContactSaved`, which
//! means "send now". The answer comes before the save, so no business write happens before the ask
//! is answered (FR-5); any group member may answer and `WriteCtx` records who did.
//!
//! The caller supplies the party's saved numbers, its version and the `AskKind`: `ask.kind` has no
//! contact kind, so the payload carries `"contact":true` (evidence/U1.45/defects.md). Sending the
//! confirmation or file is M22's job, not this module's.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod flow;
mod number;

pub use flow::{
    CONTACT_ASK_TEXT, ContactAsk, ContactAskStart, ContactSaved, answer_contact_ask,
    open_contact_ask,
};
pub use number::{MAX_REPLY_BYTES, parse_contact_number};
