//! `PgNumberStore` over `party` and `party_number` (contracts/sql/0002_party.sql) for FR-74
//! `add_number`.

use sqlx::PgPool;
use toolaah_ports::{Error, Party};
use toolaah_types::{PartyId, Version};

use super::error::{internal, map, stale};
use super::party::{bump_version, fetch_party, next_version};
use crate::numbers_alias::NumberStore;

const NUMBER_OWNER: &str = "SELECT party_id FROM party_number WHERE wa_number = $1";

const INSERT_NUMBER: &str = "INSERT INTO party_number (party_id, wa_number) VALUES ($1, $2)";

/// `NumberStore` on Postgres; `insert_number` is one READ COMMITTED transaction.
#[derive(Clone, Debug)]
pub struct PgNumberStore {
    pool: PgPool,
}

impl PgNumberStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgNumberStore {
        PgNumberStore { pool }
    }
}

impl NumberStore for PgNumberStore {
    async fn get_party(&self, id: PartyId) -> Result<Option<Party>, Error> {
        let mut conn = self.pool.acquire().await.map_err(map)?;
        Ok(fetch_party(&mut conn, id).await?.map(|rec| rec.party))
    }

    async fn number_owner(&self, wa_number: &str) -> Result<Option<PartyId>, Error> {
        let owner: Option<i64> = sqlx::query_scalar(NUMBER_OWNER)
            .bind(wa_number)
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?;
        Ok(owner.map(PartyId::new))
    }

    /// The version bump first (party row lock), then the `party_number` row; `VERSION_STALE` with
    /// zero writes if `id` is not at `expected`.
    async fn insert_number(
        &self,
        id: PartyId,
        expected: Version,
        wa_number: &str,
    ) -> Result<Party, Error> {
        let next = next_version(expected)?;
        let mut tx = self.pool.begin().await.map_err(map)?;
        if !bump_version(&mut tx, id, expected, next).await? {
            return Err(stale());
        }
        sqlx::query(INSERT_NUMBER)
            .bind(id.get())
            .bind(wa_number)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        let rec = fetch_party(&mut tx, id)
            .await?
            .ok_or_else(|| internal("party row missing after its update"))?;
        tx.commit().await.map_err(map)?;
        Ok(rec.party)
    }
}
