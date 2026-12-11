//! `PgPartyService`: `toolaah_ports::PartyService` on Postgres. `create`, `edit` and `add_gst_co`
//! go to `PartyCore`, `add_number` to `numbers_alias::add_number`; `add_alias` has no core or store
//! seam (evidence/U2.00a/defects.md (c)), so its `party_alias` write is here, in the order of
//! `add_number`.

use sqlx::PgPool;
use toolaah_ports::{Error, Party, PartyCreate, PartyPatch, PartyService, WriteCtx};
use toolaah_types::{LegalEntityId, PartyId, Version};

use super::error::{internal, map, not_found, stale, validation};
use super::numbers::PgNumberStore;
use super::party::{PgPartyStore, bump_version, fetch_party, next_version};
use crate::numbers_alias::{NumberStore, add_number, normalize_alias};
use crate::party_service::{PartyCore, StoreFuture};

const ALIAS_OWNER: &str = "SELECT party_id FROM party_alias WHERE alias_norm = $1";

const INSERT_ALIAS: &str = "INSERT INTO party_alias (party_id, alias_norm) VALUES ($1, $2)";

/// The M05 `PartyService` over `PartyCore<PgPartyStore>`, `PgNumberStore` and the pool.
#[derive(Debug)]
pub struct PgPartyService {
    core: PartyCore<PgPartyStore>,
    numbers: PgNumberStore,
    pool: PgPool,
}

impl PgPartyService {
    /// Service over `pool`.
    pub fn new(pool: PgPool) -> PgPartyService {
        PgPartyService {
            core: PartyCore::new(PgPartyStore::new(pool.clone())),
            numbers: PgNumberStore::new(pool.clone()),
            pool,
        }
    }

    /// Order: alias not blank, party known, `expected` current, alias not on another party; already
    /// on this party returns it unchanged with no write. Every `Err` writes nothing.
    async fn alias(&self, id: PartyId, expected: Version, alias: String) -> Result<Party, Error> {
        let norm = normalize_alias(&alias);
        if norm.is_empty() {
            return Err(validation("alias is blank", "alias", "blank"));
        }
        let party = self.numbers.get_party(id).await?.ok_or_else(not_found)?;
        if party.version != expected {
            return Err(stale());
        }
        let owner: Option<i64> = sqlx::query_scalar(ALIAS_OWNER)
            .bind(&norm)
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?;
        match owner.map(PartyId::new) {
            Some(owner) if owner == id => Ok(party),
            Some(_) => Err(validation(
                "alias belongs to another party",
                "alias",
                "unique",
            )),
            None => self.insert_alias(id, expected, &norm).await,
        }
    }

    /// The version bump first (party row lock), then the `party_alias` row, in one transaction.
    async fn insert_alias(
        &self,
        id: PartyId,
        expected: Version,
        norm: &str,
    ) -> Result<Party, Error> {
        let next = next_version(expected)?;
        let mut tx = self.pool.begin().await.map_err(map)?;
        if !bump_version(&mut tx, id, expected, next).await? {
            return Err(stale());
        }
        sqlx::query(INSERT_ALIAS)
            .bind(id.get())
            .bind(norm)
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

impl Clone for PgPartyService {
    fn clone(&self) -> PgPartyService {
        PgPartyService::new(self.pool.clone())
    }
}

impl PartyService for PgPartyService {
    fn create<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        body: PartyCreate,
    ) -> StoreFuture<'async_trait, Party>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.core.create(ctx, body))
    }

    fn edit<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: PartyId,
        expected: Version,
        patch: PartyPatch,
    ) -> StoreFuture<'async_trait, Party>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.core.edit(ctx, id, expected, patch))
    }

    fn add_alias<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 WriteCtx,
        id: PartyId,
        expected: Version,
        alias: String,
    ) -> StoreFuture<'async_trait, Party>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.alias(id, expected, alias))
    }

    fn add_number<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: PartyId,
        expected: Version,
        wa_number: String,
    ) -> StoreFuture<'async_trait, Party>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(add_number(&self.numbers, ctx, id, expected, wa_number))
    }

    fn add_gst_co<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: PartyId,
        expected: Version,
        legal_entity_id: LegalEntityId,
    ) -> StoreFuture<'async_trait, Party>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.core.add_gst_co(ctx, id, expected, legal_entity_id))
    }
}
