// G1: code outside M21 cannot mint a GatedRow with a struct literal.
use toolaah_outbox::handoff::{DestClass, GatedRow};
use toolaah_types::OutboxId;

fn main() {
    let _row = GatedRow {
        outbox_id: OutboxId::new(1),
        gate_version: Some(1),
        dest_class: DestClass::WaJid,
        lease_ms_left: 30_000,
    };
}
