//! Store seam for `SendSwitchCore`: reads and conditional writes over `party_send_switch`
//! (04-lld/06-delta-v032-data §1, §3; 02-prd-channels FR-132). `send_on` defaults to OFF (B2) and
//! there is no contact-level switch (G3). The Postgres impl belongs to the wave integrator.

use toolaah_types::{PartyId, Version};

use crate::party_service::{CondWrite, StoreFuture};

/// A `party_send_switch` row. No `Default` impl: build one with `default_for` (OFF).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendSwitch {
    /// The party the switch belongs to (primary key).
    pub party_id: PartyId,
    /// Whether outbound sends to the party are allowed.
    pub send_on: bool,
    /// Row version; each flip bumps it.
    pub version: Version,
}

impl SendSwitch {
    /// The value of a party with no row: OFF at `Version::INITIAL`.
    pub const fn default_for(party_id: PartyId) -> SendSwitch {
        SendSwitch {
            party_id,
            send_on: false,
            version: Version::INITIAL,
        }
    }
}

/// Storage the send-switch core reads and writes through.
///
/// The methods are written out in the form `#[async_trait]` expands to (`async-trait` is a
/// dev-dependency of this crate only), so an implementor writes `#[async_trait] impl
/// SendSwitchStore` with plain `async fn`s.
pub trait SendSwitchStore: Send + Sync {
    /// The switch of `party_id`; `None` if it has no row.
    fn get_switch<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
    ) -> StoreFuture<'async_trait, Option<SendSwitch>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Inserts `switch`; `Stale` if the party already has a row.
    fn insert_switch<'life0, 'async_trait>(
        &'life0 self,
        switch: SendSwitch,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Writes `switch` if the stored version is `expected`; `Stale` otherwise.
    fn update_switch<'life0, 'async_trait>(
        &'life0 self,
        expected: Version,
        switch: SendSwitch,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}
