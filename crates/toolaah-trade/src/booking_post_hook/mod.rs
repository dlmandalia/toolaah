//! U2.47 M09 booking_post hook (04-lld/08-delta-v042-txn.md §2; FR-142): the seam M09 save calls on
//! confirm, inside the save's own txn, to record the booking_post intent (one `SENDING` row and its
//! first outbox row; no trade). It is implemented by the outbox side (`toolaah-outbox`
//! `booking_post::txn::intent`) through the wave integrator; wiring it into `create/**` is out of
//! scope here. A duplicate `idem_key` returns the first result (NFR-17).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (Cow + SmallVec<[FieldErr; 4]>, >= 256 bytes),
// so result_large_err fires on every function here; it is allowed in this module only.
#![allow(clippy::result_large_err)]

use async_trait::async_trait;
use toolaah_ports::{Error, IstDate, Tx};

/// A confirmed booking to post to the LKS group (txn §2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookingIntent {
    /// NFR-17 key: f(msg_claim key | confirm id).
    pub idem_key: String,
    /// `dup_key` of the booking (W8).
    pub dup_key: Vec<u8>,
    /// The LKS group JID.
    pub chat_jid: String,
    /// The group message, valid JSON.
    pub payload: String,
    /// Trade day frozen at confirm (IST).
    pub trade_day: IstDate,
}

/// The booking_post row the intent created or replayed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookingPostRef {
    /// `booking_post.id`.
    pub booking_post_id: i64,
    /// `booking_post.state`, e.g. `SENDING`.
    pub state: String,
}

/// Called by M09 save on confirm, in the caller's txn; implemented by the outbox side through the
/// wave integrator. Object-safe: callers hold it as `dyn BookingPostHook`.
#[async_trait]
pub trait BookingPostHook: Send + Sync {
    /// Records the intent in `tx`; an `Err` leaves `tx` with no booking_post writes.
    async fn on_confirm(
        &self,
        tx: &mut Box<dyn Tx>,
        intent: BookingIntent,
    ) -> Result<BookingPostRef, Error>;
}
