//! `GatedRow` (G1) and `DestClass` (04-lld/06-delta-v032-data.md §3 `dest_class`, "GatedRow").

use toolaah_types::OutboxId;

/// `outbox.dest_class`, written by the handoff from its own classification (G4; sql/0203).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestClass {
    /// A WA group JID on the LKS allowlist: ungated.
    LksGroup,
    /// Any other WA JID, a party DM included: gated.
    WaJid,
    /// An email address: gated.
    Email,
    /// A vault delivery method: gated.
    Vault,
    /// No external recipient (`render`/`reallot`/`sheet_mirror`): ungated.
    Internal,
}

impl DestClass {
    /// The `outbox.dest_class` string (sql/0203).
    pub fn as_str(self) -> &'static str {
        match self {
            DestClass::LksGroup => "lks_group",
            DestClass::WaJid => "wa_jid",
            DestClass::Email => "email",
            DestClass::Vault => "vault",
            DestClass::Internal => "internal",
        }
    }

    /// Whether a send needs the gate (and, outside the DO pack, the party switch).
    pub fn is_gated(self) -> bool {
        !matches!(self, DestClass::LksGroup | DestClass::Internal)
    }
}

/// Proof that row `outbox_id` passed the handoff choke and its COMMIT returned (G1, ADR-021).
/// Only `Handoff::handoff` makes one; it cannot be cloned, defaulted or deserialized, and a consumer
/// takes it by value, so one handoff yields at most one send.
#[derive(Debug, PartialEq, Eq)]
pub struct GatedRow {
    outbox_id: OutboxId,
    gate_version: Option<i32>,
    dest_class: DestClass,
    lease_ms_left: u64,
}

impl GatedRow {
    pub(super) fn new(
        outbox_id: OutboxId,
        gate_version: Option<i32>,
        dest_class: DestClass,
        lease_ms_left: u64,
    ) -> GatedRow {
        GatedRow {
            outbox_id,
            gate_version,
            dest_class,
            lease_ms_left,
        }
    }

    /// The handed `outbox.id`.
    pub fn outbox_id(&self) -> OutboxId {
        self.outbox_id
    }

    /// The `gate_version` stamped on the row; `None` for `lks_group`/`internal` (G7).
    pub fn gate_version(&self) -> Option<i32> {
        self.gate_version
    }

    /// The class the handoff wrote (G4).
    pub fn dest_class(&self) -> DestClass {
        self.dest_class
    }

    /// Lease left at release, `claim_until - now` in whole ms (G2); never an absolute time.
    pub fn lease_ms_left(&self) -> u64 {
        self.lease_ms_left
    }
}
