//! U2.54 M05 JID lookup: a WA sender JID and chat JID to a pending-delivery report scope
//! (04-lld/10-delta-v053-api.md §2; FR-74, FR-157, FR-2; error 2027 in 04-lld/00-error-codes-2.md).
//!
//! The sender JID is normalised to a `party_contact.number` (`contracts/sql/0202_party_contact.sql`;
//! a number MAY be shared by parties, V14 / ADR-021) and the chat JID to its `dest_jid.class`
//! (04-lld/09-delta-v048-data.md §1). Both reads go through a caller-supplied `JidReader`, so they run
//! in the caller's READ ONLY REPEATABLE READ transaction with the report query (m2); this module
//! never opens, commits or locks anything. Its SQL has no row-lock clause.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;

use toolaah_ports::Error;
use toolaah_types::PartyId;

use crate::numbers_alias::normalize_number;

/// Distinct parties holding a normalised number (`$1`), in id order. Plain read, no row-lock clause.
pub const PARTY_IDS_FOR_NUMBER_SQL: &str =
    "SELECT DISTINCT party_id FROM party_contact WHERE number = $1 ORDER BY party_id";

/// The `dest_jid.class` of a chat JID (`$1`), if the chat is listed. Plain read, no row-lock clause.
pub const DEST_CLASS_SQL: &str = "SELECT class FROM dest_jid WHERE jid = $1";

/// The `dest_jid.class` that turns a zero-hit sender into staff (all parties).
pub const LKS_GROUP: &str = "lks_group";

/// Error number for a refused actor, `PENDING_DELIVERY_ACTOR` (403).
pub const ACTOR_CODE_NUM: u16 = 2027;

/// Wire code string of [`ACTOR_CODE_NUM`].
pub const ACTOR_CODE: &str = "PENDING_DELIVERY_ACTOR";

/// Reads for the resolver, run on the caller's open transaction ([`PARTY_IDS_FOR_NUMBER_SQL`],
/// [`DEST_CLASS_SQL`]). Mocked in tests; the Postgres adapter belongs to the wave integrator.
pub trait JidReader: Send {
    /// Distinct `party_contact.party_id`s for `number`, in id order.
    fn party_ids_for_number(
        &mut self,
        number: &str,
    ) -> impl Future<Output = Result<Vec<PartyId>, Error>> + Send;

    /// `dest_jid.class` for `chat_jid`, `None` if the chat is not listed.
    fn dest_class(
        &mut self,
        chat_jid: &str,
    ) -> impl Future<Output = Result<Option<String>, Error>> + Send;
}

/// Why an actor was refused with 2027.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    /// No party holds the sender number (or the JID has no number) and the chat is not `lks_group`.
    NoParty,
    /// Two or more parties hold the sender number (V14), whatever the chat class.
    ManyParties,
}

/// FR-2 audit sink for a 2027 refusal. It must not write through the reader's READ ONLY
/// transaction; the ledger writer belongs to a later unit.
pub trait DenialAudit: Send + Sync {
    /// Records one refusal.
    fn actor_denied(
        &self,
        sender_jid: &str,
        chat_jid: &str,
        denial: Denial,
    ) -> impl Future<Output = ()> + Send;
}

/// Who the report is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorScope {
    /// Only this party's trades (`counterparty_id = $party_id`).
    Party(PartyId),
    /// Staff in the `lks_group` chat: every party.
    AllParties,
}

/// A resolver failure: a 2027 refusal (no data) or a reader error passed through unchanged.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // `Store` carries `toolaah_ports::Error` by value.
pub enum ResolveError {
    /// 2027 `PENDING_DELIVERY_ACTOR`, already audited once.
    Denied(Denial),
    /// The reader failed; nothing was audited.
    Store(Error),
}

/// The `party_contact.number` of a WA JID: drops everything from the first `@`, then a `:<device>`
/// suffix, then applies the FR-74 `normalize_number`. `None` if no valid number is left.
pub fn normalize_jid(jid: &str) -> Option<String> {
    let user = jid.split('@').next().unwrap_or_default();
    let user = user.split(':').next().unwrap_or_default();
    normalize_number(user)
}

/// Resolves the report scope (api.md §2), reading only through `reader`:
/// - exactly one party: that party, even in an `lks_group` chat (R11b);
/// - zero parties (or no number in the JID): all parties in an `lks_group` chat, else 2027;
/// - two or more parties: 2027.
///
/// Each 2027 makes exactly one `audit` call and returns no data.
pub async fn resolve_actor<R: JidReader, A: DenialAudit>(
    reader: &mut R,
    audit: &A,
    sender_jid: &str,
    chat_jid: &str,
) -> Result<ActorScope, ResolveError> {
    let parties = match normalize_jid(sender_jid) {
        Some(number) => reader
            .party_ids_for_number(&number)
            .await
            .map_err(ResolveError::Store)?,
        None => Vec::new(),
    };
    let denial = match parties.as_slice() {
        [one] => return Ok(ActorScope::Party(*one)),
        [] => {
            let class = reader
                .dest_class(chat_jid)
                .await
                .map_err(ResolveError::Store)?;
            if class.as_deref() == Some(LKS_GROUP) {
                return Ok(ActorScope::AllParties);
            }
            Denial::NoParty
        }
        _ => Denial::ManyParties,
    };
    audit.actor_denied(sender_jid, chat_jid, denial).await;
    Err(ResolveError::Denied(denial))
}
