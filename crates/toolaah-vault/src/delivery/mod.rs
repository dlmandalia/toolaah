//! U1.37 M17 vault delivery: the logic behind `VaultDelivery::deliver(pack) -> receipt`
//! (03-hld-modules §2 M17; 03-hld-channels §4; 02-prd FR-92, FR-122).
//!
//! Routing: each pack goes to its vault by that vault's own `delivery_method`, read from the
//! vault row on every call. Exactly one sender is called, the one for that method, with the
//! whole pack in its order. There is no vault portal login (FR-92): nothing here takes or keeps
//! portal credentials.
//!
//! `vault.method_cfg` (contracts/sql/0004) holds the method's target. The real store parses it
//! into [`MethodCfg`]:
//! - `email`: `{"to": "<address>"}`
//! - `whatsapp` and `manual`: `{"chat": "<chat id>"}`
//!
//! Errors, checked in this order, all before any send:
//!
//! | Case                                            | Code         | `fields[].path`         |
//! |-------------------------------------------------|--------------|-------------------------|
//! | pack has no docs (no lookup made)               | `VALIDATION` | `docs`                  |
//! | lookup fails                                    | `INTERNAL`   |                         |
//! | no such vault                                   | `NOT_FOUND`  |                         |
//! | vault inactive                                  | `VALIDATION` | `vault.active`          |
//! | method NULL or not an exact v1 value            | `VALIDATION` | `vault.delivery_method` |
//! | `email` with absent or blank `to`               | `VALIDATION` | `vault.method_cfg.to`   |
//! | `whatsapp`/`manual` with absent or blank `chat` | `VALIDATION` | `vault.method_cfg.chat` |
//! | the sender fails (after its one call)           | `INTERNAL`   |                         |
//!
//! `INTERNAL` keeps the cause's code and detail in `detail`; the outbox retries it
//! (04-lld/01-budgets-core M17).
//!
//! The vault lookup and the three senders are injected through [`VaultLookup`] and
//! [`PackSender`]. The integrator (W2, U2.06) wires the lookup to Postgres `vault` and the
//! senders to SMTP (30 s timeout, 04-lld/01-budgets-core M17), the wa-bridge outbox and the
//! group post, and writes the one-line `impl VaultDelivery` that calls [`Delivery::deliver`].
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;

use toolaah_ports::{DeliveryMethod, Error, ErrorCode, FieldErr, VaultPack, VaultReceipt};
use toolaah_types::{DocVersionId, VaultId};

/// A `vault` row as delivery needs it (contracts/sql/0004).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultRecord {
    /// `vault.id`.
    pub id: VaultId,
    /// `vault.active`.
    pub active: bool,
    /// `vault.delivery_method` as stored, so NULL and unknown text reach [`Delivery`] unchanged.
    pub delivery_method: Option<String>,
    /// `vault.method_cfg`, parsed.
    pub method_cfg: MethodCfg,
}

/// `vault.method_cfg`: the target of the vault's method.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MethodCfg {
    /// Recipient address for `email`.
    pub to: Option<String>,
    /// Chat id for `whatsapp` and `manual`.
    pub chat: Option<String>,
}

/// One send of a pack to a vault's target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendRequest {
    /// Target vault; with `docs` it lets a sender recognise a repeat.
    pub vault_id: VaultId,
    /// `method_cfg.to` for email, `method_cfg.chat` for whatsapp and manual.
    pub target: String,
    /// The pack's doc versions, in pack order.
    pub docs: Vec<DocVersionId>,
}

/// Reads vault rows.
pub trait VaultLookup: Send + Sync {
    /// The vault `id`; `Ok(None)` if there is no such vault.
    fn vault(&self, id: VaultId)
    -> impl Future<Output = Result<Option<VaultRecord>, Error>> + Send;
}

/// Sends a pack by one delivery method.
pub trait PackSender: Send + Sync {
    /// Sends `req` once.
    fn send(&self, req: SendRequest) -> impl Future<Output = Result<(), Error>> + Send;
}

/// Routes a pack to its vault's own method. Stateless: a repeat call behaves like the first.
#[derive(Debug)]
pub struct Delivery<L, S> {
    lookup: L,
    email: S,
    whatsapp: S,
    manual: S,
}

impl<L: VaultLookup, S: PackSender> Delivery<L, S> {
    /// Builds a delivery from the vault lookup and one sender per method.
    pub fn new(lookup: L, email: S, whatsapp: S, manual: S) -> Delivery<L, S> {
        Delivery {
            lookup,
            email,
            whatsapp,
            manual,
        }
    }

    /// `VaultDelivery::deliver`: sends `pack` by its vault's method and returns the method used.
    pub async fn deliver(&self, pack: VaultPack) -> Result<VaultReceipt, Error> {
        if pack.docs.is_empty() {
            return Err(validation("docs", "required", "pack has no docs"));
        }
        let vault = self
            .lookup
            .vault(pack.vault_id)
            .await
            .map_err(|e| internal("vault lookup failed", &e))?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "vault not found"))?;
        if !vault.active {
            return Err(validation("vault.active", "active", "vault is inactive"));
        }
        let (method, sender, target, path) = match vault.delivery_method.as_deref() {
            Some("email") => (
                DeliveryMethod::Email,
                &self.email,
                vault.method_cfg.to,
                "vault.method_cfg.to",
            ),
            Some("whatsapp") => (
                DeliveryMethod::Whatsapp,
                &self.whatsapp,
                vault.method_cfg.chat,
                "vault.method_cfg.chat",
            ),
            Some("manual") => (
                DeliveryMethod::Manual,
                &self.manual,
                vault.method_cfg.chat,
                "vault.method_cfg.chat",
            ),
            Some(_) => {
                return Err(validation(
                    "vault.delivery_method",
                    "one_of",
                    "unknown delivery method",
                ));
            }
            None => {
                return Err(validation(
                    "vault.delivery_method",
                    "required",
                    "delivery method not set",
                ));
            }
        };
        let target = match target {
            Some(t) if !t.trim().is_empty() => t,
            _ => return Err(validation(path, "required", "delivery target not set")),
        };
        sender
            .send(SendRequest {
                vault_id: pack.vault_id,
                target,
                docs: pack.docs,
            })
            .await
            .map_err(|e| internal("vault send failed", &e))?;
        Ok(VaultReceipt::new(method))
    }
}

/// `VALIDATION` with one field error.
fn validation(path: &'static str, rule: &'static str, detail: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.push(FieldErr::new(path, rule));
    err
}

/// `INTERNAL` carrying the cause's code and detail; the outbox retries it.
fn internal(what: &str, cause: &Error) -> Error {
    Error::new(ErrorCode::Internal, format!("{what}: {cause}"))
}
