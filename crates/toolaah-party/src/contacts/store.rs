//! Store seam for `ContactsCore`: reads and writes over `party_contact`
//! (04-lld/06-delta-v032-data §1, §3; 02-prd-channels FR-74). G3: no method reads or writes a send
//! switch. The `at` column is the store's (DB default). The Postgres impl belongs to the wave
//! integrator.

use toolaah_types::PartyId;

use crate::party_service::StoreFuture;

/// Id of a `party_contact` row. Local until a contracts CR moves it to `toolaah-types`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContactId(i64);

impl ContactId {
    /// Wraps a raw `bigint` id.
    pub const fn new(id: i64) -> ContactId {
        ContactId(id)
    }

    /// Returns the raw `bigint` id.
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// A number to add to a party (FR-74).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewContact {
    /// WA number; `ContactsCore::add` stores and compares it in FR-74 `normalize_number` form.
    pub number: String,
    /// Nickname the party uses on this number.
    pub nickname: String,
    /// WA message id the number was learned from.
    pub source_msg_id: String,
}

/// A stored `party_contact` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    /// Row id.
    pub id: ContactId,
    /// Owning party.
    pub party_id: PartyId,
    /// WA number; unique per party, may be shared across parties.
    pub number: String,
    /// Nickname the party uses on this number.
    pub nickname: String,
    /// WA message id the number was learned from.
    pub source_msg_id: String,
}

/// Result of an insert under `UNIQUE (party_id, number)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactInsert {
    /// The row is written with this id.
    Inserted(ContactId),
    /// `(party_id, number)` already exists; nothing is written.
    Duplicate,
}

/// Storage the contacts core reads and writes through.
///
/// The methods are written out in the form `#[async_trait]` expands to (`async-trait` is a
/// dev-dependency of this crate only), so an implementor writes `#[async_trait] impl ContactStore`
/// with plain `async fn`s.
pub trait ContactStore: Send + Sync {
    /// Inserts one contact for `party_id`; `Duplicate` if `(party_id, number)` exists.
    fn insert_contact<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        body: NewContact,
    ) -> StoreFuture<'async_trait, ContactInsert>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// The contacts of `party_id`, in insert order.
    fn list_contacts<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
    ) -> StoreFuture<'async_trait, Vec<Contact>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Contact `id` of `party_id`; `None` if unknown or another party's.
    fn get_contact<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        id: ContactId,
    ) -> StoreFuture<'async_trait, Option<Contact>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Sets the nickname of contact `id` of `party_id`; whether a row was found.
    fn update_nickname<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        id: ContactId,
        nickname: String,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Deletes contact `id` of `party_id`; whether a row was found.
    fn delete_contact<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        id: ContactId,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}
