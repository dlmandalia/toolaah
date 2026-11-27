//! Store seam for `PartyCore`: reads and conditional writes over `party`, `party_role` and
//! `party_gst_co` (contracts/sql/0002_party.sql). The Postgres impl belongs to the wave integrator.

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, Party, PartyCreate};
use toolaah_types::{LegalEntityId, PartyId, Version};

/// Boxed `Send` future, the shape `async_trait` gives each method.
pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// A party row with its roles (in `party`) and its `party_gst_co` legal entity ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyRecord {
    /// The party; `legal_entity_id` is its own GST company.
    pub party: Party,
    /// Linked GST companies from `party_gst_co`, in insert order.
    pub gst_cos: Vec<LegalEntityId>,
}

/// Result of a write conditional on an expected version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondWrite {
    /// The row was at the expected version and is written.
    Applied,
    /// The row was not at the expected version; nothing is written.
    Stale,
}

/// Storage the M05 core reads and writes through.
///
/// The methods are written out in the form `#[async_trait]` expands to (`async-trait` is a
/// dev-dependency of this crate only), so an implementor writes `#[async_trait] impl PartyStore`
/// with plain `async fn`s.
pub trait PartyStore: Send + Sync {
    /// The party with its roles and `party_gst_co` links; `None` if `id` is unknown.
    fn get_party<'life0, 'async_trait>(
        &'life0 self,
        id: PartyId,
    ) -> StoreFuture<'async_trait, Option<PartyRecord>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Whether legal entity `id` exists.
    fn legal_entity_exists<'life0, 'async_trait>(
        &'life0 self,
        id: LegalEntityId,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Whether a party other than `exclude` has `code`.
    fn code_in_use<'life0, 'async_trait>(
        &'life0 self,
        code: String,
        exclude: Option<PartyId>,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Inserts a party at `Version::INITIAL` with its roles; returns the new id.
    fn insert_party<'life0, 'async_trait>(
        &'life0 self,
        body: PartyCreate,
    ) -> StoreFuture<'async_trait, PartyId>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Writes `party`'s fields, roles and version if the stored version is `expected`.
    fn update_party<'life0, 'async_trait>(
        &'life0 self,
        expected: Version,
        party: Party,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Adds one `party_gst_co` link and sets the version to `next`, if the stored version is `expected`.
    fn insert_gst_co<'life0, 'async_trait>(
        &'life0 self,
        id: PartyId,
        expected: Version,
        next: Version,
        legal_entity_id: LegalEntityId,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}
