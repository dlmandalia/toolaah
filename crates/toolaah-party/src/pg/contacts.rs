//! `PgContactStore` over `party_contact` (contracts/sql/0202_party_contact.sql). Every statement is
//! filtered by `party_id`, so another party's contact id is invisible.

use sqlx::PgPool;
use toolaah_types::PartyId;

use super::error::map;
use crate::contacts::{Contact, ContactId, ContactInsert, ContactStore, NewContact};
use crate::party_service::StoreFuture;

/// `ON CONFLICT` on `(party_id, number)` returns no row: a duplicate writes nothing.
const INSERT_CONTACT: &str = "INSERT INTO party_contact (party_id, number, nickname, source_msg_id) \
     VALUES ($1, $2, $3, $4) ON CONFLICT (party_id, number) DO NOTHING RETURNING id";

const LIST_CONTACTS: &str = "SELECT id, party_id, number, nickname, source_msg_id \
     FROM party_contact WHERE party_id = $1 ORDER BY id";

const GET_CONTACT: &str = "SELECT id, party_id, number, nickname, source_msg_id \
     FROM party_contact WHERE party_id = $1 AND id = $2";

const UPDATE_NICKNAME: &str =
    "UPDATE party_contact SET nickname = $3 WHERE party_id = $1 AND id = $2";

const DELETE_CONTACT: &str = "DELETE FROM party_contact WHERE party_id = $1 AND id = $2";

type ContactRow = (i64, i64, String, Option<String>, Option<String>);

/// `ContactStore` on Postgres; each method is one statement.
#[derive(Clone, Debug)]
pub struct PgContactStore {
    pool: PgPool,
}

impl PgContactStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgContactStore {
        PgContactStore { pool }
    }
}

impl ContactStore for PgContactStore {
    fn insert_contact<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        body: NewContact,
    ) -> StoreFuture<'async_trait, ContactInsert>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let id: Option<i64> = sqlx::query_scalar(INSERT_CONTACT)
                .bind(party_id.get())
                .bind(body.number)
                .bind(body.nickname)
                .bind(body.source_msg_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
            Ok(match id {
                Some(id) => ContactInsert::Inserted(ContactId::new(id)),
                None => ContactInsert::Duplicate,
            })
        })
    }

    fn list_contacts<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
    ) -> StoreFuture<'async_trait, Vec<Contact>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let rows: Vec<ContactRow> = sqlx::query_as(LIST_CONTACTS)
                .bind(party_id.get())
                .fetch_all(&self.pool)
                .await
                .map_err(map)?;
            Ok(rows.into_iter().map(contact).collect())
        })
    }

    fn get_contact<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        id: ContactId,
    ) -> StoreFuture<'async_trait, Option<Contact>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let row: Option<ContactRow> = sqlx::query_as(GET_CONTACT)
                .bind(party_id.get())
                .bind(id.get())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
            Ok(row.map(contact))
        })
    }

    fn update_nickname<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        id: ContactId,
        nickname: String,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let done = sqlx::query(UPDATE_NICKNAME)
                .bind(party_id.get())
                .bind(id.get())
                .bind(nickname)
                .execute(&self.pool)
                .await
                .map_err(map)?;
            Ok(done.rows_affected() == 1)
        })
    }

    fn delete_contact<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
        id: ContactId,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let done = sqlx::query(DELETE_CONTACT)
                .bind(party_id.get())
                .bind(id.get())
                .execute(&self.pool)
                .await
                .map_err(map)?;
            Ok(done.rows_affected() == 1)
        })
    }
}

/// A row as a `Contact`; a NULL `nickname` or `source_msg_id` reads as `""`.
fn contact((id, party_id, number, nickname, source_msg_id): ContactRow) -> Contact {
    Contact {
        id: ContactId::new(id),
        party_id: PartyId::new(party_id),
        number,
        nickname: nickname.unwrap_or_default(),
        source_msg_id: source_msg_id.unwrap_or_default(),
    }
}
