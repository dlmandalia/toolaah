//! `PgVaultLookup`: the `vault` row as `Delivery` reads it (contracts/sql/0004).

use sqlx::{PgPool, Row};
use toolaah_ports::Error;
use toolaah_types::VaultId;

use super::error::map;
use crate::delivery::{MethodCfg, VaultLookup, VaultRecord};

const VAULT: &str = "SELECT id, active, delivery_method, method_cfg->>'to', method_cfg->>'chat' \
                     FROM vault WHERE id = $1";

/// [`VaultLookup`] over a pool. `delivery_method` is passed on as stored; a missing or JSON
/// `null` `to` / `chat` is `None`.
#[derive(Clone, Debug)]
pub struct PgVaultLookup {
    pool: PgPool,
}

impl PgVaultLookup {
    /// Builds the lookup over `pool`.
    pub fn new(pool: PgPool) -> PgVaultLookup {
        PgVaultLookup { pool }
    }
}

impl VaultLookup for PgVaultLookup {
    async fn vault(&self, id: VaultId) -> Result<Option<VaultRecord>, Error> {
        let Some(row) = sqlx::query(VAULT)
            .bind(id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
        else {
            return Ok(None);
        };
        Ok(Some(VaultRecord {
            id: VaultId::new(row.try_get(0).map_err(map)?),
            active: row.try_get(1).map_err(map)?,
            delivery_method: row.try_get(2).map_err(map)?,
            method_cfg: MethodCfg {
                to: row.try_get(3).map_err(map)?,
                chat: row.try_get(4).map_err(map)?,
            },
        }))
    }
}
