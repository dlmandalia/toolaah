//! CR-071 M17 pack senders: the three [`PackSender`]s behind [`Delivery`](crate::delivery::Delivery)
//! (03-hld-channels §4; 02-prd FR-92). One type, [`VaultSender`], fills the `email`, `whatsapp`
//! and `manual` slots of `Delivery::new` and `PgVaultDelivery::new`.
//!
//! - `email`: [`EmailSender`] calls a [`MailTransport`] once with the pack. No real transport
//!   exists yet: prod wires core-bin's `DisabledMail` (CR-212), which sends nothing; the SMTP
//!   transport and its settings keys are a follow-up (evidence/CR-071/defects.md).
//! - `whatsapp` and `manual`: [`OutboxSender`] opens its own transaction with [`Db::tx`], enqueues
//!   exactly one `wa_file` outbox row with [`Outbox::enqueue`] and commits. Manual is the post of
//!   the pack to the vault's chat in the LKS group. On any error the transaction is dropped
//!   uncommitted, so it rolls back and no row is written.
//!
//! The `wa_file` payload is one JSON object per pack:
//!
//! ```json
//! {"chat_jid": "<req.target>", "reply_to": null, "method": "whatsapp" | "manual",
//!  "vault_id": <i64>, "doc_version_ids": [<i64>, ...]}
//! ```
//!
//! `chat_jid` and `reply_to` follow the other `wa_*` rows; `doc_version_ids` is in pack order.
//!
//! The senders do no gate check: the outbound gate is the M21 handoff of the `vault_deliver` row,
//! done by the caller before `deliver`.
//!
//! Errors keep the cause's code with a fixed detail, `"vault outbox: failed"` or
//! `"vault mail: failed"`, because `Delivery` copies the detail into its `INTERNAL` error: no
//! target, payload or cause text leaves a sender. Nothing is retried here; the outbox retries
//! the `INTERNAL` (04-lld/01-budgets-core M17). `Debug` prints only the method.
//!
//! One exception (CR-212, ADR-051 ruling 5): a transport error that is 1001 `VALIDATION` with a
//! field `vault.email` / `not_enabled` ([`is_email_not_enabled`]) is returned by [`EmailSender`]
//! unchanged, code, detail and fields, and `Delivery` passes it on unchanged too. Its detail is a
//! fixed text with no target or cause in it, and it is not retryable.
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

use std::fmt;
use std::future::Future;
use std::sync::Arc;

use toolaah_ports::{Db, Error, ErrorCode, Outbox, OutboxKind};
use toolaah_types::{DocVersionId, VaultId};

use crate::delivery::{PackSender, SendRequest};

/// One mail of a pack to a vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail {
    /// Recipient address, `method_cfg.to`.
    pub to: String,
    /// Target vault.
    pub vault_id: VaultId,
    /// The pack's doc versions, in pack order; the transport fetches and attaches the files.
    pub docs: Vec<DocVersionId>,
}

/// Whether `e` is the vault email not-enabled error: code `VALIDATION` with a field `vault.email`
/// / `not_enabled` (CR-212). [`EmailSender`] and `Delivery` return it unchanged.
pub fn is_email_not_enabled(e: &Error) -> bool {
    e.code == ErrorCode::Validation
        && e.fields
            .iter()
            .any(|f| f.path == "vault.email" && f.rule == "not_enabled")
}

/// Sends one mail.
pub trait MailTransport: Send + Sync {
    /// Sends `mail` once.
    fn send(&self, mail: Mail) -> impl Future<Output = Result<(), Error>> + Send;
}

/// Email sender: one [`MailTransport`] call per send.
pub struct EmailSender<M> {
    transport: M,
}

impl<M: MailTransport> EmailSender<M> {
    /// Builds an email sender over `transport`.
    pub fn new(transport: M) -> EmailSender<M> {
        EmailSender { transport }
    }
}

impl<M> fmt::Debug for EmailSender<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EmailSender")
    }
}

impl<M: MailTransport> PackSender for EmailSender<M> {
    async fn send(&self, req: SendRequest) -> Result<(), Error> {
        self.transport
            .send(Mail {
                to: req.target,
                vault_id: req.vault_id,
                docs: req.docs,
            })
            .await
            .map_err(|e| {
                if is_email_not_enabled(&e) {
                    e
                } else {
                    Error::new(e.code, "vault mail: failed")
                }
            })
    }
}

/// Method an [`OutboxSender`] writes into its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutboxMethod {
    /// `whatsapp`: the pack to the vault's WhatsApp chat.
    Whatsapp,
    /// `manual`: the pack posted to the vault's chat in the LKS group.
    Manual,
}

impl OutboxMethod {
    /// The `method` value in the payload.
    pub fn as_str(self) -> &'static str {
        match self {
            OutboxMethod::Whatsapp => "whatsapp",
            OutboxMethod::Manual => "manual",
        }
    }
}

/// WhatsApp or manual sender: one `wa_file` outbox row per send, in its own transaction.
pub struct OutboxSender {
    db: Arc<dyn Db>,
    outbox: Arc<dyn Outbox>,
    method: OutboxMethod,
}

impl OutboxSender {
    /// Builds a sender that writes `method` rows through `db` and `outbox`.
    pub fn new(db: Arc<dyn Db>, outbox: Arc<dyn Outbox>, method: OutboxMethod) -> OutboxSender {
        OutboxSender { db, outbox, method }
    }

    /// The row's payload; see the module doc.
    fn payload(&self, req: &SendRequest) -> String {
        serde_json::json!({
            "chat_jid": req.target,
            "reply_to": null,
            "method": self.method.as_str(),
            "vault_id": req.vault_id.get(),
            "doc_version_ids": req.docs.iter().map(|d| d.get()).collect::<Vec<i64>>(),
        })
        .to_string()
    }

    async fn enqueue(&self, payload: String) -> Result<(), Error> {
        let mut tx = self.db.tx().await?;
        self.outbox
            .enqueue(&mut tx, OutboxKind::WaFile, payload)
            .await?;
        tx.commit().await
    }
}

impl fmt::Debug for OutboxSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutboxSender")
            .field("method", &self.method)
            .finish()
    }
}

impl PackSender for OutboxSender {
    async fn send(&self, req: SendRequest) -> Result<(), Error> {
        let payload = self.payload(&req);
        self.enqueue(payload)
            .await
            .map_err(|e| Error::new(e.code, "vault outbox: failed"))
    }
}

/// The one sender type for all three `Delivery` slots.
pub enum VaultSender<M> {
    /// `email`.
    Email(EmailSender<M>),
    /// `whatsapp`.
    Whatsapp(OutboxSender),
    /// `manual`.
    Manual(OutboxSender),
}

impl<M: MailTransport> VaultSender<M> {
    /// The `email` sender over `transport`.
    pub fn email(transport: M) -> VaultSender<M> {
        VaultSender::Email(EmailSender::new(transport))
    }

    /// The `whatsapp` sender.
    pub fn whatsapp(db: Arc<dyn Db>, outbox: Arc<dyn Outbox>) -> VaultSender<M> {
        VaultSender::Whatsapp(OutboxSender::new(db, outbox, OutboxMethod::Whatsapp))
    }

    /// The `manual` sender.
    pub fn manual(db: Arc<dyn Db>, outbox: Arc<dyn Outbox>) -> VaultSender<M> {
        VaultSender::Manual(OutboxSender::new(db, outbox, OutboxMethod::Manual))
    }
}

impl<M> fmt::Debug for VaultSender<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            VaultSender::Email(_) => "VaultSender::Email",
            VaultSender::Whatsapp(_) => "VaultSender::Whatsapp",
            VaultSender::Manual(_) => "VaultSender::Manual",
        })
    }
}

impl<M: MailTransport> PackSender for VaultSender<M> {
    async fn send(&self, req: SendRequest) -> Result<(), Error> {
        match self {
            VaultSender::Email(s) => s.send(req).await,
            VaultSender::Whatsapp(s) | VaultSender::Manual(s) => s.send(req).await,
        }
    }
}
