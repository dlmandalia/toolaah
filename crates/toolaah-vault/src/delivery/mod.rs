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
//! | the sender's error is `vault.email` not_enabled | `VALIDATION` | `vault.email`           |
//!
//! `INTERNAL` keeps the cause's code and detail in `detail`; the outbox retries it
//! (04-lld/01-budgets-core M17). The one exception is a sender error that
//! [`crate::senders::is_email_not_enabled`] matches (1001 `VALIDATION`, field `vault.email` /
//! `not_enabled`, from core-bin's `DisabledMail`): it is returned unchanged, code, detail and
//! fields, not as `INTERNAL`.
//!
//! The vault lookup and the three senders are injected through [`VaultLookup`] and
//! [`PackSender`]. The three senders (email, the wa-bridge outbox and the group post) are
//! [`crate::senders::VaultSender`]. The real SMTP `MailTransport` (30 s timeout,
//! 04-lld/01-budgets-core M17) and the `core-bin` wiring (U2.00q) are follow-ups.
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

use crate::senders::is_email_not_enabled;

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
            .map_err(|e| {
                if is_email_not_enabled(&e) {
                    e
                } else {
                    internal("vault send failed", &e)
                }
            })?;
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::senders::{EmailSender, Mail, MailTransport};

    /// One active email vault.
    struct EmailVault;

    impl VaultLookup for EmailVault {
        async fn vault(&self, id: VaultId) -> Result<Option<VaultRecord>, Error> {
            Ok(Some(VaultRecord {
                id,
                active: true,
                delivery_method: Some("email".to_owned()),
                method_cfg: MethodCfg {
                    to: Some("vault@example.com".to_owned()),
                    chat: None,
                },
            }))
        }
    }

    /// A transport that answers `self.0` every time.
    struct Answer(Error);

    impl MailTransport for Answer {
        async fn send(&self, _mail: Mail) -> Result<(), Error> {
            Err(self.0.clone())
        }
    }

    fn with_field(
        code: ErrorCode,
        detail: &'static str,
        path: &'static str,
        rule: &'static str,
    ) -> Error {
        let mut e = Error::new(code, detail);
        e.fields.push(FieldErr::new(path, rule));
        e
    }

    async fn deliver(transport: Error) -> (Result<(), Error>, Error) {
        let sender = EmailSender::new(Answer(transport.clone()));
        let sent = sender
            .send(SendRequest {
                vault_id: VaultId::new(1),
                target: "vault@example.com".to_owned(),
                docs: vec![DocVersionId::new(1)],
            })
            .await;
        let delivery = Delivery::new(
            EmailVault,
            sender,
            EmailSender::new(Answer(transport.clone())),
            EmailSender::new(Answer(transport)),
        );
        let err = delivery
            .deliver(VaultPack::new(VaultId::new(1), vec![DocVersionId::new(1)]))
            .await
            .unwrap_err();
        (sent, err)
    }

    /// CR-212: the `vault.email` not-enabled error passes through `EmailSender` and `Delivery`
    /// unchanged; any other sender error is still `vault mail: failed` and then `INTERNAL`.
    #[tokio::test]
    async fn email_not_enabled_passes_through_and_other_errors_stay_internal() {
        let off = with_field(
            ErrorCode::Validation,
            "not enabled: vault email delivery (no approved mail crate)",
            "vault.email",
            "not_enabled",
        );
        let (sent, err) = deliver(off.clone()).await;
        assert_eq!(sent.unwrap_err(), off, "EmailSender keeps it");
        assert_eq!(err, off, "Delivery keeps it");

        for other in [
            Error::new(ErrorCode::Internal, "smtp down: secret@host"),
            with_field(ErrorCode::Validation, "bad", "vault.email", "required"),
            with_field(ErrorCode::Validation, "bad", "vault.other", "not_enabled"),
            with_field(ErrorCode::Busy, "busy", "vault.email", "not_enabled"),
        ] {
            let (sent, err) = deliver(other.clone()).await;
            let sent = sent.unwrap_err();
            assert_eq!(sent.code, other.code, "{other:?}");
            assert_eq!(sent.detail, "vault mail: failed", "{other:?}");
            assert!(sent.fields.is_empty(), "{other:?}");
            assert_eq!(err.code, ErrorCode::Internal, "{other:?}");
            assert!(err.detail.starts_with("vault send failed: "), "{err:?}");
            assert!(!err.detail.contains("secret"), "{err:?}");
        }
    }
}
