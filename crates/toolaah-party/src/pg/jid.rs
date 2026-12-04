//! `PgJidReader`: the `jid_lookup` reads on a borrowed connection, normally the caller's READ ONLY
//! REPEATABLE READ transaction. It never begins, commits or rolls back.

use sqlx::PgConnection;
use toolaah_ports::Error;
use toolaah_types::PartyId;

use super::error::map;
use crate::jid_lookup::{DEST_CLASS_SQL, JidReader, PARTY_IDS_FOR_NUMBER_SQL};

/// `JidReader` over `conn` (a `&mut Transaction` derefs to it).
pub struct PgJidReader<'c> {
    conn: &'c mut PgConnection,
}

impl<'c> PgJidReader<'c> {
    /// Reader on `conn`.
    pub fn new(conn: &'c mut PgConnection) -> PgJidReader<'c> {
        PgJidReader { conn }
    }
}

impl JidReader for PgJidReader<'_> {
    async fn party_ids_for_number(&mut self, number: &str) -> Result<Vec<PartyId>, Error> {
        let ids: Vec<i64> = sqlx::query_scalar(PARTY_IDS_FOR_NUMBER_SQL)
            .bind(number)
            .fetch_all(&mut *self.conn)
            .await
            .map_err(map)?;
        Ok(ids.into_iter().map(PartyId::new).collect())
    }

    async fn dest_class(&mut self, chat_jid: &str) -> Result<Option<String>, Error> {
        sqlx::query_scalar(DEST_CLASS_SQL)
            .bind(chat_jid)
            .fetch_optional(&mut *self.conn)
            .await
            .map_err(map)
    }
}
