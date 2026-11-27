//! U1.39 FR-122: the Settings list of n vaults, each with its own versioned DO template and
//! delivery method; a DO uses its vault entry (02-prd-channels FR-122, AT-FR-122-a).
//!
//! `VaultStore` is local because `toolaah-ports` has no M17 list port and no `Vault` type
//! (03-hld-modules §2 M17 lists only `VaultDelivery` and `TemplateStore`). A later CR via M00
//! may move it into `contracts/ports`. The DO template comes from the `TemplateStore` port.
//!
//! Errors: a blank name, an inactive vault, or a template not tied to that vault or not a DO is
//! `VALIDATION`; an unknown vault is `NOT_FOUND`; any `VaultStore` failure is `INTERNAL`; a
//! `TemplateStore` error is passed on unchanged. No error path writes.
//!
//! The Postgres `VaultStore` and the `/vaults` routes are W2 wiring.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
#![allow(clippy::result_large_err)]

use toolaah_ports::{DeliveryMethod, DocKind, Error, ErrorCode, FieldErr, Template, TemplateStore};
use toolaah_types::{IssuerId, VaultId, Version};

/// A vault row (sql/0004 `vault`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vault {
    /// `id` (sql/0004 `vault`).
    pub id: VaultId,
    /// `version` (sql/0004 `vault`).
    pub version: Version,
    /// `name` (sql/0004 `vault`).
    pub name: String,
    /// `active` (sql/0004 `vault`).
    pub active: bool,
    /// `delivery_method`; `None` when not set (sql/0004 `vault`).
    pub delivery_method: Option<DeliveryMethod>,
    /// `method_cfg` as JSON text (sql/0004 `vault`).
    pub method_cfg: String,
}

/// A vault to add (paths/vaults.yaml `POST /vaults`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewVault {
    /// Trimmed, non-blank name.
    pub name: String,
    /// Whether the vault starts active.
    pub active: bool,
}

/// Vault storage seam; `insert` is the only write.
pub trait VaultStore: Send + Sync {
    /// Every vault, in any order.
    fn list(&self) -> Result<Vec<Vault>, Error>;
    /// One vault, or `None` when the id is unknown.
    fn get(&self, id: VaultId) -> Result<Option<Vault>, Error>;
    /// Adds a vault and returns the stored row.
    fn insert(&self, new: NewVault) -> Result<Vault, Error>;
}

/// A vault's DO entry; its method is `vault.delivery_method`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultEntry {
    /// The vault.
    pub vault: Vault,
    /// The vault's own active DO template.
    pub template: Template,
}

/// Vault list, add and DO entry over a `VaultStore` and a `TemplateStore`.
pub struct Vaults<S: VaultStore, T: TemplateStore> {
    store: S,
    templates: T,
}

impl<S: VaultStore, T: TemplateStore> Vaults<S, T> {
    /// Builds the service from a vault store and a template store.
    pub fn new(store: S, templates: T) -> Self {
        Vaults { store, templates }
    }

    /// Every vault, active and inactive, by ascending id.
    pub fn list(&self) -> Result<Vec<Vault>, Error> {
        let mut vaults = self.store.list().map_err(internal)?;
        vaults.sort_by_key(|v| v.id.get());
        Ok(vaults)
    }

    /// Adds a vault with the trimmed `name`; a blank name is `VALIDATION`.
    pub fn add(&self, name: &str, active: bool) -> Result<Vault, Error> {
        let name = name.trim();
        if name.is_empty() {
            let mut err = Error::new(ErrorCode::Validation, "vault name is blank");
            err.fields.push(FieldErr::new("name", "required"));
            return Err(err);
        }
        self.store
            .insert(NewVault {
                name: name.to_owned(),
                active,
            })
            .map_err(internal)
    }

    /// The vault and its own active DO template; never a default or another vault's template.
    pub fn do_entry(
        &self,
        vault_id: VaultId,
        issuer_id: Option<IssuerId>,
    ) -> Result<VaultEntry, Error> {
        let vault = self
            .store
            .get(vault_id)
            .map_err(internal)?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "vault not found"))?;
        if !vault.active {
            return Err(Error::new(ErrorCode::Validation, "vault is inactive"));
        }
        let template = self
            .templates
            .active(DocKind::Do, Some(vault_id), issuer_id)?;
        if template.vault_id != Some(vault_id) || template.kind != DocKind::Do {
            return Err(Error::new(
                ErrorCode::Validation,
                "vault has no DO template of its own",
            ));
        }
        Ok(VaultEntry { vault, template })
    }
}

fn internal(err: Error) -> Error {
    Error::new(ErrorCode::Internal, format!("vault store: {}", err.detail))
}
