//! `PgPartyStore` over `party`, `party_role` and `party_gst_co`, and the party reads and
//! conditional version bump the other `pg` stores share.

use sqlx::{PgConnection, PgPool};
use toolaah_ports::{Error, Party, PartyCreate, PartyRole};
use toolaah_types::{LegalEntityId, PartyId, Version};

use super::error::{internal, map};
use crate::party_service::{CondWrite, PartyRecord, PartyStore, StoreFuture};

/// The party with its roles in `party_role.id` order and its `party_gst_co` links in `id` order,
/// in one statement.
const SELECT_PARTY: &str = "SELECT p.id, p.code, p.display_name, p.legal_entity_id, \
     p.tds_rate_bp, p.version, \
     ARRAY(SELECT r.role FROM party_role r WHERE r.party_id = p.id ORDER BY r.id) AS roles, \
     ARRAY(SELECT g.legal_entity_id FROM party_gst_co g WHERE g.party_id = p.id ORDER BY g.id) \
       AS gst_cos \
     FROM party p WHERE p.id = $1";

const LEGAL_ENTITY_EXISTS: &str = "SELECT EXISTS (SELECT 1 FROM legal_entity WHERE id = $1)";

const CODE_IN_USE: &str = "SELECT EXISTS (SELECT 1 FROM party WHERE code = $1)";

const CODE_IN_USE_EXCEPT: &str = "SELECT EXISTS (SELECT 1 FROM party WHERE code = $1 AND id <> $2)";

const INSERT_PARTY: &str = "INSERT INTO party (code, display_name, legal_entity_id, tds_rate_bp) \
     VALUES ($1, $2, $3, $4) RETURNING id";

/// `tds_rate_bp` left to its column default.
const INSERT_PARTY_DEFAULT_TDS: &str = "INSERT INTO party (code, display_name, legal_entity_id) \
     VALUES ($1, $2, $3) RETURNING id";

const INSERT_ROLE: &str = "INSERT INTO party_role (party_id, role) VALUES ($1, $2)";

const DELETE_ROLES: &str = "DELETE FROM party_role WHERE party_id = $1";

/// Conditional field write; a NULL `$6` keeps the stored `tds_rate_bp`.
const UPDATE_PARTY: &str = "UPDATE party SET code = $3, display_name = $4, legal_entity_id = $5, \
     tds_rate_bp = COALESCE($6, tds_rate_bp), version = $7, updated_at = now() \
     WHERE id = $1 AND version = $2";

/// Conditional version bump; takes the party row lock before any child-row write.
const BUMP_VERSION: &str =
    "UPDATE party SET version = $3, updated_at = now() WHERE id = $1 AND version = $2";

const INSERT_GST_CO: &str = "INSERT INTO party_gst_co (party_id, legal_entity_id) VALUES ($1, $2)";

type PartyRow = (i64, String, String, i64, i32, i32, Vec<String>, Vec<i64>);

/// `PartyStore` on Postgres; each multi-statement write is one READ COMMITTED transaction.
#[derive(Clone, Debug)]
pub struct PgPartyStore {
    pool: PgPool,
}

impl PgPartyStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgPartyStore {
        PgPartyStore { pool }
    }

    async fn update(&self, expected: Version, party: Party) -> Result<CondWrite, Error> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        let done = sqlx::query(UPDATE_PARTY)
            .bind(party.id.get())
            .bind(expected.get())
            .bind(&party.code)
            .bind(&party.display_name)
            .bind(party.legal_entity_id.get())
            .bind(party.tds_rate_bp)
            .bind(party.version.get())
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        if done.rows_affected() == 0 {
            return Ok(CondWrite::Stale);
        }
        sqlx::query(DELETE_ROLES)
            .bind(party.id.get())
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        insert_roles(&mut tx, party.id, &party.roles).await?;
        tx.commit().await.map_err(map)?;
        Ok(CondWrite::Applied)
    }
}

impl PartyStore for PgPartyStore {
    fn get_party<'life0, 'async_trait>(
        &'life0 self,
        id: PartyId,
    ) -> StoreFuture<'async_trait, Option<PartyRecord>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await.map_err(map)?;
            fetch_party(&mut conn, id).await
        })
    }

    fn legal_entity_exists<'life0, 'async_trait>(
        &'life0 self,
        id: LegalEntityId,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            sqlx::query_scalar(LEGAL_ENTITY_EXISTS)
                .bind(id.get())
                .fetch_one(&self.pool)
                .await
                .map_err(map)
        })
    }

    fn code_in_use<'life0, 'async_trait>(
        &'life0 self,
        code: String,
        exclude: Option<PartyId>,
    ) -> StoreFuture<'async_trait, bool>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let query = match exclude {
                None => sqlx::query_scalar(CODE_IN_USE).bind(code),
                Some(id) => sqlx::query_scalar(CODE_IN_USE_EXCEPT)
                    .bind(code)
                    .bind(id.get()),
            };
            query.fetch_one(&self.pool).await.map_err(map)
        })
    }

    fn insert_party<'life0, 'async_trait>(
        &'life0 self,
        body: PartyCreate,
    ) -> StoreFuture<'async_trait, PartyId>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut tx = self.pool.begin().await.map_err(map)?;
            let query = match body.tds_rate_bp {
                Some(bp) => sqlx::query_scalar(INSERT_PARTY)
                    .bind(&body.code)
                    .bind(&body.display_name)
                    .bind(body.legal_entity_id.get())
                    .bind(bp),
                None => sqlx::query_scalar(INSERT_PARTY_DEFAULT_TDS)
                    .bind(&body.code)
                    .bind(&body.display_name)
                    .bind(body.legal_entity_id.get()),
            };
            let id: i64 = query.fetch_one(&mut *tx).await.map_err(map)?;
            let id = PartyId::new(id);
            insert_roles(&mut tx, id, &body.roles).await?;
            tx.commit().await.map_err(map)?;
            Ok(id)
        })
    }

    fn update_party<'life0, 'async_trait>(
        &'life0 self,
        expected: Version,
        party: Party,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.update(expected, party))
    }

    fn insert_gst_co<'life0, 'async_trait>(
        &'life0 self,
        id: PartyId,
        expected: Version,
        next: Version,
        legal_entity_id: LegalEntityId,
    ) -> StoreFuture<'async_trait, CondWrite>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let mut tx = self.pool.begin().await.map_err(map)?;
            if !bump_version(&mut tx, id, expected, next).await? {
                return Ok(CondWrite::Stale);
            }
            sqlx::query(INSERT_GST_CO)
                .bind(id.get())
                .bind(legal_entity_id.get())
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            tx.commit().await.map_err(map)?;
            Ok(CondWrite::Applied)
        })
    }
}

/// Party `id` with its roles and `party_gst_co` links; `None` if unknown.
pub(super) async fn fetch_party(
    conn: &mut PgConnection,
    id: PartyId,
) -> Result<Option<PartyRecord>, Error> {
    let row: Option<PartyRow> = sqlx::query_as(SELECT_PARTY)
        .bind(id.get())
        .fetch_optional(conn)
        .await
        .map_err(map)?;
    let Some((id, code, display_name, le, tds, version, roles, gst_cos)) = row else {
        return Ok(None);
    };
    let mut party = Party::new(
        PartyId::new(id),
        Version::new(version),
        PartyCreate::new(code, display_name, LegalEntityId::new(le)),
    );
    party.tds_rate_bp = Some(tds);
    party.roles = roles
        .iter()
        .map(|r| role_from_text(r))
        .collect::<Result<_, _>>()?;
    Ok(Some(PartyRecord {
        party,
        gst_cos: gst_cos.into_iter().map(LegalEntityId::new).collect(),
    }))
}

/// Sets `party.version` from `expected` to `next`; `false` (zero rows written) if not at `expected`.
pub(super) async fn bump_version(
    conn: &mut PgConnection,
    id: PartyId,
    expected: Version,
    next: Version,
) -> Result<bool, Error> {
    let done = sqlx::query(BUMP_VERSION)
        .bind(id.get())
        .bind(expected.get())
        .bind(next.get())
        .execute(conn)
        .await
        .map_err(map)?;
    Ok(done.rows_affected() == 1)
}

/// `expected.next()`; overflow is a bug or corrupt data, so `INTERNAL` (as `PartyCore`).
pub(super) fn next_version(expected: Version) -> Result<Version, Error> {
    expected
        .next()
        .map_err(|_| internal("party version overflow"))
}

/// Inserts `roles` for `id` in the order given.
async fn insert_roles(
    conn: &mut PgConnection,
    id: PartyId,
    roles: &[PartyRole],
) -> Result<(), Error> {
    for role in roles {
        sqlx::query(INSERT_ROLE)
            .bind(id.get())
            .bind(role_text(*role)?)
            .execute(&mut *conn)
            .await
            .map_err(map)?;
    }
    Ok(())
}

/// `party_role.role` of a role (sql/0002 CHECK).
fn role_text(role: PartyRole) -> Result<&'static str, Error> {
    match role {
        PartyRole::Client => Ok("client"),
        PartyRole::Supplier => Ok("supplier"),
        _ => Err(internal("party role has no stored form")),
    }
}

fn role_from_text(text: &str) -> Result<PartyRole, Error> {
    match text {
        "client" => Ok(PartyRole::Client),
        "supplier" => Ok(PartyRole::Supplier),
        _ => Err(internal("stored party role is unknown")),
    }
}
