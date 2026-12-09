//! REST claim outcome and request hash (CR-100; ADR-028): what [`super::IdemService::claim_rest`]
//! returns, and the hash a REST route claims with. Layout and golden vector are in the module docs
//! of `super`.

use sha2::{Digest, Sha256};
use toolaah_ports::StoredResult;

/// Outcome of [`super::IdemService::claim_rest`] (CR-100). A hash mismatch or a bad key is
/// `Err` 1001 `VALIDATION`, not a variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestClaim {
    /// This call inserted the row, or took over a stale `CLAIMED` row: run the request, then
    /// `finish` with `attempt_id` in the business txn.
    Run {
        /// Fence token for `finish` (always 1 on `PgClaimStore`).
        attempt_id: i32,
    },
    /// The row is DONE with the same request hash: answer with the stored status and body.
    Replay(StoredResult),
    /// Another caller holds the claim in lease, or the take-over of a stale row matched nothing.
    InProgress,
}

/// SHA-256 over `method`, `path` (no query string), the `X-Actor` value and the raw body, in that
/// order, each prefixed by its byte length as a big-endian u32 (CR-100). A field longer than
/// `u32::MAX` bytes is prefixed with `u32::MAX`; its bytes are still hashed in full.
pub fn rest_request_hash(method: &str, path: &str, actor: &str, body: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    for field in [method.as_bytes(), path.as_bytes(), actor.as_bytes(), body] {
        h.update(u32::try_from(field.len()).unwrap_or(u32::MAX).to_be_bytes());
        h.update(field);
    }
    h.finalize().into()
}
