// The public path and the read-only getters resolve outside M21.
use toolaah_outbox::handoff::{DestClass, GatedRow};
use toolaah_types::OutboxId;

fn f(r: GatedRow) -> OutboxId {
    let _: (Option<i32>, DestClass, u64) = (r.gate_version(), r.dest_class(), r.lease_ms_left());
    r.outbox_id()
}

fn main() {
    let _ = f as fn(GatedRow) -> OutboxId;
}
