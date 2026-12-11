// G1: a GatedRow cannot be deserialized from the wire.
use toolaah_outbox::handoff::GatedRow;

fn main() {
    let _ = serde_json::from_str::<GatedRow>(r#"{"outbox_id":1}"#);
}
