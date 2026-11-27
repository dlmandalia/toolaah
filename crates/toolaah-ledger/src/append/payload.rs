//! Canonical payload v1 and the event hash (layout in the `append` module doc).

use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use sha2::{Digest, Sha256};
use toolaah_ports::{Error, ErrorCode, NewEvent, ParseMethod, Source};
use toolaah_types::EventSeq;

/// `prev_hash` of event 1 and `last_hash` of the genesis head (sql/0010 `ledger_head`).
pub const GENESIS_HASH: [u8; 32] = [0; 32];

/// Leading tag; a layout change needs a new tag (`v2`) and a CR.
const TAG_V1: &[u8; 16] = b"toolaah.event.v1";

/// `INTERNAL` detail for a `Source`/`ParseMethod` variant added after v1.
const UNKNOWN_VARIANT: &str = "unknown enum variant in canonical payload v1";

/// Room for a typical event, so the buffer rarely regrows in the arena.
const PAYLOAD_CAPACITY: usize = 512;

/// Appends the canonical payload v1 of `event` at `seq` to `out`. An unknown future
/// `Source` or `ParseMethod` variant returns `INTERNAL` and appends nothing.
pub fn canonical_payload_v1(
    seq: EventSeq,
    reverses_seq: Option<EventSeq>,
    event: &NewEvent,
    out: &mut BumpVec<'_, u8>,
) -> Result<(), Error> {
    let source = match event.source {
        Source::Wa => "wa",
        Source::Ui => "ui",
        Source::System => "system",
        _ => return Err(Error::new(ErrorCode::Internal, UNKNOWN_VARIANT)),
    };
    let method = match event.parse.as_ref().map(|p| p.method) {
        None => None,
        Some(ParseMethod::Code) => Some("code"),
        Some(ParseMethod::Ai) => Some("ai"),
        Some(_) => return Err(Error::new(ErrorCode::Internal, UNKNOWN_VARIANT)),
    };

    out.extend_from_slice(TAG_V1);
    out.extend_from_slice(&seq.get().to_be_bytes());
    put_opt(out, reverses_seq, |out, s| {
        out.extend_from_slice(&s.get().to_be_bytes())
    });
    out.extend_from_slice(&event.at.unix_micros().to_be_bytes());
    put_str(out, &event.actor);
    put_str(out, source);
    put_str(out, &event.action);
    put_str(out, &event.object_type);
    put_str(out, &event.object_id);
    put_opt_str(out, event.before.as_deref());
    put_opt_str(out, event.after.as_deref());
    out.extend_from_slice(&event.version.get().to_be_bytes());
    put_opt_str(out, event.msg_id.as_deref());
    put_opt(out, event.parse.as_ref().zip(method), |out, (p, method)| {
        put_str(out, method);
        put_opt_str(out, p.provider.as_deref());
        put_opt_str(out, p.model.as_deref());
        put_opt_str(out, p.prompt_ver.as_deref());
        put_opt_str(out, p.schema_ver.as_deref());
        put_opt_str(out, p.rules_ver.as_deref());
        out.extend_from_slice(&p.latency_ms.to_be_bytes());
    });
    put_opt_str(out, event.unit_snapshot.as_deref());
    put_opt(out, event.asset_sha256.as_ref(), |out, a| {
        out.extend_from_slice(a)
    });
    Ok(())
}

/// `sha256(prev_hash || canonical_payload_v1(..))`: the payload is built in `arena`, the digest
/// stays on the stack. The only event hash in the crate; `reverse` and U1.0 call it too.
pub fn event_hash_v1(
    prev_hash: &[u8; 32],
    seq: EventSeq,
    reverses_seq: Option<EventSeq>,
    event: &NewEvent,
    arena: &Bump,
) -> Result<[u8; 32], Error> {
    let mut payload = BumpVec::with_capacity_in(PAYLOAD_CAPACITY, arena);
    canonical_payload_v1(seq, reverses_seq, event, &mut payload)?;
    let mut hasher = Sha256::new();
    hasher.update(prev_hash);
    hasher.update(&payload);
    Ok(hasher.finalize().into())
}

/// `str`: UTF-8 byte length as u64 BE, then the bytes.
fn put_str(out: &mut BumpVec<'_, u8>, s: &str) {
    // usize is at most 64 bits on every target this crate builds for, so the cast is lossless.
    out.extend_from_slice(&(s.len() as u64).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// `opt(x)`: `0x00` when absent, else `0x01` then x.
fn put_opt<T>(
    out: &mut BumpVec<'_, u8>,
    value: Option<T>,
    write: impl FnOnce(&mut BumpVec<'_, u8>, T),
) {
    match value {
        None => out.push(0x00),
        Some(v) => {
            out.push(0x01);
            write(out, v);
        }
    }
}

fn put_opt_str(out: &mut BumpVec<'_, u8>, value: Option<&str>) {
    put_opt(out, value, put_str);
}
