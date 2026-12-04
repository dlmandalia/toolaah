//! `PgSendSwitchStore` over `party_send_switch` (contracts/sql/0202_party_contact.sql). A read never
//! inserts; the OFF default for a party with no row comes from the core (`SendSwitch::default_for`).

use sqlx::PgPool;
use toolaah_types::{PartyId, Version};

use super::error::map;
use crate::party_service::{CondWrite, StoreFuture};
use crate::send_switch::{SendSwitch, SendSwitchStore};

const GET_SWITCH: &str = "SELECT send_on, version FROM party_send_switch WHERE party_id = $1";

const INSERT_SWITCH: &str = "INSERT INTO party_send_switch (party_id, send_on, version) \
     VALUES ($1, $2, $3) ON CONFLICT (party_id) DO NOTHING";

const UPDATE_SWITCH: &str = "UPDATE party_send_switch SET send_on = $3, version = $4 \
     WHERE party_id = $1 AND version = $2";

/// `SendSwitchStore` on Postgres; each method is one statement.
#[derive(Clone, Debug)]
pub struct PgSendSwitchStore {
    pool: PgPool,
}

impl PgSendSwitchStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgSendSwitchStore {
        PgSendSwitchStore { pool }
    }
}

impl SendSwitchStore for PgSendSwitchStore {
    fn get_switch<'life0, 'async_trait>(
        &'life0 self,
        party_id: PartyId,
    ) -> StoreFuture<'async_trait, Option<SendSwitch>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let row: Option<(bool, i32)> = sqlx::query_as(GET_SWITCH)
                .bind(party_id.get())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
            Ok(row.map(|(send_on, version)| SendSwitch {
                party_id,
                send_on,
                version: Version::new(version),
            }))
        })
    }

    fn insert_switch<'life0, 'async_trait>(
        &'life0 self,
        switch: SendSwitch,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let done = sqlx::query(INSERT_SWITCH)
                .bind(switch.party_id.get())
                .bind(switch.send_on)
                .bind(switch.version.get())
                .execute(&self.pool)
                .await
                .map_err(map)?;
            Ok(cond(done.rows_affected()))
        })
    }

    fn update_switch<'life0, 'async_trait>(
        &'life0 self,
        expected: Version,
        switch: SendSwitch,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let done = sqlx::query(UPDATE_SWITCH)
                .bind(switch.party_id.get())
                .bind(expected.get())
                .bind(switch.send_on)
                .bind(switch.version.get())
                .execute(&self.pool)
                .await
                .map_err(map)?;
            Ok(cond(done.rows_affected()))
        })
    }
}

/// One row written is `Applied`, none is `Stale`.
fn cond(rows: u64) -> CondWrite {
    if rows == 1 {
        CondWrite::Applied
    } else {
        CondWrite::Stale
    }
}
