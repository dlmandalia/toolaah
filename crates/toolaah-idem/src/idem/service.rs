//! `IdemService`: the M03 `Idem` port over a `ClaimStore` (03-hld-modules §2 M03; 04-lld/00-claim-state §3).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the helpers behind the port methods.
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use toolaah_ports::{Claim, Clock, Error, ErrorCode, Idem, IstDate, Mono, StoredResult, Tx};
use toolaah_types::{CommodityId, Money, PartyId, Qty};

use super::rest::RestClaim;
use super::store::{ClaimState, ClaimStore, Key};
use super::{LEASE, MAX_ATTEMPTS};

/// Failure note the sweeper stores on FAILED and `claim` replays with 200 (04-lld/00-claim-state §3).
const FAILED_NOTE: &str = r#"{"status":"FAILED","note":"no reply after 3 attempts"}"#;

/// M03 `Idem` implementation: claim rules over an injected [`ClaimStore`] and [`Clock`]
/// (03-hld-modules §2 M03; 04-lld/00-claim-state §1-§3).
pub struct IdemService {
    clock: Arc<dyn Clock>,
    store: Arc<dyn ClaimStore>,
}

/// Checks the key is 1 to 128 bytes and holds it inline (04-lld/01-budgets-core M03).
fn parse_key(key: &str) -> Result<Key, Error> {
    match Key::from(key) {
        Ok(k) if !k.is_empty() => Ok(k),
        _ => Err(Error::new(
            ErrorCode::Validation,
            "claim key must be 1 to 128 bytes",
        )),
    }
}

/// `start` + [`LEASE`], or `VALIDATION` when it overflows (04-lld/00-claim-state §1).
fn lease_from(start: Mono) -> Result<Mono, Error> {
    start
        .checked_add(LEASE)
        .ok_or_else(|| Error::new(ErrorCode::Validation, "lease end overflows the clock"))
}

impl IdemService {
    /// Builds the service on a clock and a claim store (03-hld-modules §2 M03; 03-hld-test §4).
    pub fn new(clock: Arc<dyn Clock>, store: Arc<dyn ClaimStore>) -> IdemService {
        IdemService { clock, store }
    }

    /// `claim` with the request body's SHA-256: as the port's `claim`, and the hash is stored on a
    /// new row. When an existing row's stored hash differs (a stored `None` included), it returns
    /// `VALIDATION` with no write and no take-over (CR-108; ADR-028).
    pub async fn claim_request(
        &self,
        key: &str,
        request_hash: &[u8; 32],
        t0: Mono,
    ) -> Result<Claim, Error> {
        self.claim_now(key, Some(request_hash), t0).await
    }

    /// REST claim (CR-100): `Run` when this call inserted the row or took over a stale `CLAIMED`
    /// row, `Replay` when the row is finished with the same hash, `InProgress` when another caller
    /// holds it in lease or the take-over matched nothing. A stored hash that differs (`None`
    /// included) is `VALIDATION` with no write and no take-over. "Inserted" comes from the store,
    /// never from comparing `Mono` values.
    pub async fn claim_rest(
        &self,
        key: &str,
        request_hash: &[u8; 32],
        t0: Mono,
    ) -> Result<RestClaim, Error> {
        let key = parse_key(key)?;
        let lease = lease_from(t0)?;
        let (row, inserted) = self
            .store
            .insert_or_read_owned(&key, lease, Some(request_hash))
            .await?;
        if row.request_hash.as_ref() != Some(request_hash) {
            return Err(Error::new(
                ErrorCode::Validation,
                "idempotency key was used with a different request",
            ));
        }
        if inserted {
            return Ok(RestClaim::Run {
                attempt_id: row.attempt_id,
            });
        }
        Ok(match row.state {
            ClaimState::InProgress if row.lease_until <= self.clock.monotonic() => {
                match self.takeover_now(key.as_str()).await? {
                    Some(attempt_id) => RestClaim::Run { attempt_id },
                    None => RestClaim::InProgress,
                }
            }
            ClaimState::InProgress => RestClaim::InProgress,
            ClaimState::Done | ClaimState::Asked | ClaimState::Failed => {
                RestClaim::Replay(row.result.unwrap_or_default())
            }
        })
    }

    /// `claim`: insert IN_PROGRESS at lease t0 + 62.85 s, or replay the row; never takes over
    /// (04-lld/00-claim-state §1, §3). With `request_hash`, a row holding another hash is
    /// `VALIDATION`; without one, no hash is stored or compared (CR-108).
    async fn claim_now(
        &self,
        key: &str,
        request_hash: Option<&[u8; 32]>,
        t0: Mono,
    ) -> Result<Claim, Error> {
        let key = parse_key(key)?;
        let lease = lease_from(t0)?;
        let row = self.store.insert_or_read(&key, lease, request_hash).await?;
        if let Some(hash) = request_hash
            && row.request_hash.as_ref() != Some(hash)
        {
            return Err(Error::new(
                ErrorCode::Validation,
                "idempotency key was used with a different request",
            ));
        }
        Ok(match row.state {
            ClaimState::InProgress => Claim::InProgress {
                lease: row.lease_until,
                attempt_id: row.attempt_id,
            },
            ClaimState::Done | ClaimState::Asked | ClaimState::Failed => {
                Claim::Done(row.result.unwrap_or_default())
            }
        })
    }

    /// `finish`: DONE only for the current attempt, written through the caller's `tx`, else
    /// `CLAIM_LEASE_LOST`; never commits `tx` (04-lld/00-claim-state §3; ADR-028).
    async fn finish_now(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<(), Error> {
        let key = parse_key(key)?;
        if self.store.finish(tx, &key, attempt_id, result).await? {
            Ok(())
        } else {
            Err(Error::new(
                ErrorCode::ClaimLeaseLost,
                "claim attempt is not current",
            ))
        }
    }

    /// `cas_takeover`: the take-over CAS at now + 62.85 s; `attempts` unchanged (04-lld/00-claim-state §3).
    async fn takeover_now(&self, key: &str) -> Result<Option<i32>, Error> {
        let key = parse_key(key)?;
        let now = self.clock.monotonic();
        let lease = lease_from(now)?;
        Ok(self.store.take_over(&key, now, lease, false).await?)
    }

    /// `sweep`: one tick over expired IN_PROGRESS claims; take over below [`MAX_ATTEMPTS`], else
    /// FAILED with the note. Each row is its own CAS, so on `Err` the rows already handled stay
    /// handled and the failing row is unchanged (04-lld/00-claim-state §3 sweeper).
    async fn sweep_now(&self) -> Result<u32, Error> {
        let now = self.clock.monotonic();
        let lease = lease_from(now)?;
        let mut count = 0u32;
        for row in self.store.expired(now).await? {
            let hit = if row.attempts < MAX_ATTEMPTS {
                self.store
                    .take_over(&row.key, now, lease, true)
                    .await?
                    .is_some()
            } else {
                let mut note = StoredResult::default();
                note.http_status = Some(200);
                note.result = Some(FAILED_NOTE.to_owned());
                self.store.fail(&row.key, now, note).await?
            };
            count = count.saturating_add(u32::from(hit));
        }
        Ok(count)
    }

    /// `release_own`: empty is a no-op; else every key is checked, then one batched owner-checked
    /// store call sets `lease_until = now` (04-lld/02-w2-core-bin §1 A27).
    async fn release_now(&self, pairs: &[(String, i32)]) -> Result<(), Error> {
        if pairs.is_empty() {
            return Ok(());
        }
        let keys = pairs
            .iter()
            .map(|(key, attempt_id)| Ok((parse_key(key)?, *attempt_id)))
            .collect::<Result<Vec<_>, Error>>()?;
        self.store
            .release_own(&keys, self.clock.monotonic())
            .await?;
        Ok(())
    }
}

/// `dup_key`: SHA-256 over the fixed-width big-endian layout in the module docs, fed field by field
/// from stack bytes with no heap allocation (04-lld/00-contracts-db-domain §3).
fn dup_key_of(
    party_id: PartyId,
    commodity_id: CommodityId,
    qty: Qty,
    premium_paise: Option<Money>,
    trade_day: IstDate,
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(party_id.get().to_be_bytes());
    h.update(commodity_id.get().to_be_bytes());
    h.update(qty.e4().to_be_bytes());
    match premium_paise {
        None => h.update([0x00]),
        Some(m) => {
            h.update([0x01]);
            h.update(m.paise().to_be_bytes());
        }
    }
    h.update(trade_day.year.to_be_bytes());
    h.update([trade_day.month, trade_day.day]);
    h.finalize().into()
}

#[async_trait]
impl Idem for IdemService {
    async fn claim(&self, key: &str, t0: Mono) -> Result<Claim, Error> {
        self.claim_now(key, None, t0).await
    }

    /// Passes `tx` to the store and never calls `tx.commit()`: the caller owns the write
    /// transaction (04-lld/00-claim-state §3; ADR-028).
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<(), Error> {
        self.finish_now(tx, key, attempt_id, result).await
    }

    async fn cas_takeover(&self, key: &str) -> Result<Option<i32>, Error> {
        self.takeover_now(key).await
    }

    async fn sweep(&self) -> Result<u32, Error> {
        self.sweep_now().await
    }

    fn dup_key(
        &self,
        party_id: PartyId,
        commodity_id: CommodityId,
        qty: Qty,
        premium_paise: Option<Money>,
        trade_day: IstDate,
    ) -> [u8; 32] {
        dup_key_of(party_id, commodity_id, qty, premium_paise, trade_day)
    }

    async fn release_own(&self, pairs: &[(String, i32)]) -> Result<(), Error> {
        self.release_now(pairs).await
    }
}
