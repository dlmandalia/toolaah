//! `PgVaultStore`: list, get and insert on `vault` (contracts/sql/0004).

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{DeliveryMethod, Error, ErrorCode};
use toolaah_types::{VaultId, Version};

use super::error::map;
use crate::vaults::{NewVault, Vault};

const LIST: &str = "SELECT id, version, name, active, delivery_method, method_cfg::text FROM vault";
const GET: &str = "SELECT id, version, name, active, delivery_method, method_cfg::text \
                   FROM vault WHERE id = $1";
const INSERT: &str = "INSERT INTO vault (name, active) VALUES ($1, $2) \
                      RETURNING id, version, name, active, delivery_method, method_cfg::text";

/// `vault` rows over a pool: the `VaultStore` operations as `async` methods; it does not
/// implement the sync `VaultStore` (see the module doc).
#[derive(Clone, Debug)]
pub struct PgVaultStore {
    pool: PgPool,
}

impl PgVaultStore {
    /// Builds the store over `pool`.
    pub fn new(pool: PgPool) -> PgVaultStore {
        PgVaultStore { pool }
    }

    /// Every vault, active and inactive, in any order.
    pub async fn list(&self) -> Result<Vec<Vault>, Error> {
        sqlx::query(LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?
            .iter()
            .map(vault)
            .collect()
    }

    /// One vault, or `None` when the id is unknown.
    pub async fn get(&self, id: VaultId) -> Result<Option<Vault>, Error> {
        sqlx::query(GET)
            .bind(id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
            .as_ref()
            .map(vault)
            .transpose()
    }

    /// Adds a vault with `name` as given and returns the stored row.
    pub async fn insert(&self, new: NewVault) -> Result<Vault, Error> {
        let row = sqlx::query(INSERT)
            .bind(new.name)
            .bind(new.active)
            .fetch_one(&self.pool)
            .await
            .map_err(map)?;
        vault(&row)
    }
}

/// A `vault` row in the column order of [`LIST`].
fn vault(row: &PgRow) -> Result<Vault, Error> {
    let method: Option<String> = row.try_get(4).map_err(map)?;
    Ok(Vault {
        id: VaultId::new(row.try_get(0).map_err(map)?),
        version: Version::new(row.try_get(1).map_err(map)?),
        name: row.try_get(2).map_err(map)?,
        active: row.try_get(3).map_err(map)?,
        delivery_method: method.as_deref().map(delivery_method).transpose()?,
        method_cfg: row.try_get(5).map_err(map)?,
    })
}

/// sql/0004 `vault.delivery_method` text; anything else breaks the CHECK, so it is `INTERNAL`.
fn delivery_method(text: &str) -> Result<DeliveryMethod, Error> {
    match text {
        "email" => Ok(DeliveryMethod::Email),
        "whatsapp" => Ok(DeliveryMethod::Whatsapp),
        "manual" => Ok(DeliveryMethod::Manual),
        _ => Err(Error::new(
            ErrorCode::Internal,
            "vault db: unknown delivery method",
        )),
    }
}
