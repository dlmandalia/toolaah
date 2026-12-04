// G1: a GatedRow has no Default to mint one from.
use toolaah_outbox::handoff::GatedRow;

fn main() {
    let _row = GatedRow::default();
}
