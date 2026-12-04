//! Classification by destination, not kind (V1, V5, N4; 04-lld/06-delta-v032-txn.md §2).

use super::gated_row::DestClass;
use super::store::{Allowlist, Destination};

/// Kinds with no external recipient (sql/0012 `outbox.kind`).
const INTERNAL_KINDS: [&str; 3] = ["render", "reallot", "sheet_mirror"];
/// Kinds that send to someone (sql/0012 `outbox.kind`).
const EXTERNAL_KINDS: [&str; 7] = [
    "wa_reply",
    "wa_react",
    "wa_file",
    "holding",
    "vault_deliver",
    "digest",
    "reminder",
];

/// The class of a row with `kind` to `dest`, or `None` when unknown (fail closed, N4).
pub(super) fn classify(kind: &str, dest: &Destination, allowlist: &Allowlist) -> Option<DestClass> {
    if INTERNAL_KINDS.contains(&kind) {
        return matches!(dest, Destination::None).then_some(DestClass::Internal);
    }
    if !EXTERNAL_KINDS.contains(&kind) {
        return None;
    }
    match dest {
        Destination::WaJid(jid) if allowlist.jids.contains(jid) => Some(DestClass::LksGroup),
        Destination::WaJid(_) => Some(DestClass::WaJid),
        Destination::Email(_) => Some(DestClass::Email),
        Destination::Vault(_) => Some(DestClass::Vault),
        Destination::None => None,
    }
}
