// G1: a GatedRow cannot be cloned to replay a send.
use toolaah_outbox::handoff::GatedRow;

fn twice(row: GatedRow) -> (GatedRow, GatedRow) {
    (row.clone(), row)
}

fn main() {
    let _ = twice;
}
