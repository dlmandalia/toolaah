//! U2.47 M22 held alerts (04-lld/08-delta-v042-txn.md §4; -data.md §1 `booking_alert`; FR-144,
//! FR-147; G7-8): the non-WA alert of a booking post that is HELD_UNPOSTED, SEND_UNKNOWN or still
//! unhanded after 60 s. `raise` is insert-once on `(booking_post_id, kind)`: a repeat changes nothing.
//! `retire` sets `retired_at` on the open alerts of a row (clerk drop). Storage goes through the
//! `HeldAlertStore` seam; `MemHeldAlertStore` is its in-memory impl, and the Postgres impl lives with
//! the wave integrator. Every `Err` leaves the store unchanged.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use toolaah_ports::{Error, UtcTime};

/// `booking_alert.kind` (-data.md §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeldAlertKind {
    /// HELD_UNPOSTED.
    Held,
    /// SEND_UNKNOWN.
    SendUnknown,
    /// Outbox row still NEW 60 s after it was created.
    Unhanded60s,
}

impl HeldAlertKind {
    /// The SQL value.
    pub const fn as_str(self) -> &'static str {
        match self {
            HeldAlertKind::Held => "held",
            HeldAlertKind::SendUnknown => "send_unknown",
            HeldAlertKind::Unhanded60s => "unhanded_60s",
        }
    }
}

/// One `booking_alert` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldAlert {
    /// `booking_post.id`.
    pub booking_post_id: i64,
    /// `kind`.
    pub kind: HeldAlertKind,
    /// When it was raised.
    pub at: UtcTime,
    /// When the clerk's drop retired it.
    pub retired_at: Option<UtcTime>,
}

/// What `raise` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raise {
    /// A new alert row.
    Raised,
    /// `(booking_post_id, kind)` already existed; nothing changed.
    AlreadyRaised,
}

/// Storage of `booking_alert` (`PRIMARY KEY (booking_post_id, kind)`).
pub trait HeldAlertStore {
    /// Inserts `alert` unless its `(booking_post_id, kind)` exists (`ON CONFLICT DO NOTHING`);
    /// `true` if it was inserted.
    fn insert_once(&mut self, alert: HeldAlert) -> Result<bool, Error>;
    /// Sets `retired_at = at` on every open alert of `booking_post_id`; returns how many.
    fn retire(&mut self, booking_post_id: i64, at: UtcTime) -> Result<u32, Error>;
}

/// Raises `kind` for `booking_post_id` once.
pub fn raise<S: HeldAlertStore + ?Sized>(
    store: &mut S,
    booking_post_id: i64,
    kind: HeldAlertKind,
    at: UtcTime,
) -> Result<Raise, Error> {
    let alert = HeldAlert {
        booking_post_id,
        kind,
        at,
        retired_at: None,
    };
    Ok(if store.insert_once(alert)? {
        Raise::Raised
    } else {
        Raise::AlreadyRaised
    })
}

/// Retires the open alerts of `booking_post_id` at `at`.
pub fn retire<S: HeldAlertStore + ?Sized>(
    store: &mut S,
    booking_post_id: i64,
    at: UtcTime,
) -> Result<u32, Error> {
    store.retire(booking_post_id, at)
}

/// In-memory `HeldAlertStore`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemHeldAlertStore {
    /// Rows in insert order.
    pub alerts: Vec<HeldAlert>,
}

impl HeldAlertStore for MemHeldAlertStore {
    fn insert_once(&mut self, alert: HeldAlert) -> Result<bool, Error> {
        let exists = self
            .alerts
            .iter()
            .any(|a| a.booking_post_id == alert.booking_post_id && a.kind == alert.kind);
        if !exists {
            self.alerts.push(alert);
        }
        Ok(!exists)
    }

    fn retire(&mut self, booking_post_id: i64, at: UtcTime) -> Result<u32, Error> {
        let mut n = 0;
        for a in self
            .alerts
            .iter_mut()
            .filter(|a| a.booking_post_id == booking_post_id && a.retired_at.is_none())
        {
            a.retired_at = Some(at);
            n += 1;
        }
        Ok(n)
    }
}
