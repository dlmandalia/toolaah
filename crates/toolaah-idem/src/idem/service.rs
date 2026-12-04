//! `IdemService`: the M03 `Idem` port over a `ClaimStore` (03-hld-modules §2 M03; 04-lld/00-claim-state §3).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on the sync helpers behind the port methods.
#![allow(clippy::result_large_err)]

use std::future::{Future, ready};
use std::pin::Pin;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use toolaah_ports::{Claim, Clock, Error, ErrorCode, Idem, IstDate, Mono, StoredResult, Tx};
use toolaah_types::{CommodityId, Money, PartyId, Qty};

use super::store::{ClaimState, ClaimStore, Key};
use super::{LEASE, MAX_ATTEMPTS};

/// Boxed future with the shape `#[async_trait]` gives the `Idem` methods.
type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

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

    /// `claim`: insert IN_PROGRESS at lease t0 + 62.85 s, or replay the row; never takes over
    /// (04-lld/00-claim-state §1, §3).
    fn claim_now(&self, key: &str, t0: Mono) -> Result<Claim, Error> {
        let key = parse_key(key)?;
        let lease = lease_from(t0)?;
        let row = self.store.insert_or_read(&key, lease)?;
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

    /// `finish`: DONE only for the current attempt, else `CLAIM_LEASE_LOST` (04-lld/00-claim-state §3).
    fn finish_now(&self, key: &str, attempt_id: i32, result: StoredResult) -> Result<(), Error> {
        let key = parse_key(key)?;
        if self.store.finish(&key, attempt_id, result)? {
            Ok(())
        } else {
            Err(Error::new(
                ErrorCode::ClaimLeaseLost,
                "claim attempt is not current",
            ))
        }
    }

    /// `cas_takeover`: the take-over CAS at now + 62.85 s; `attempts` unchanged (04-lld/00-claim-state §3).
    fn takeover_now(&self, key: &str) -> Result<Option<i32>, Error> {
        let key = parse_key(key)?;
        let now = self.clock.monotonic();
        let lease = lease_from(now)?;
        Ok(self.store.take_over(&key, now, lease, false)?)
    }

    /// `sweep`: one tick over expired IN_PROGRESS claims; take over below [`MAX_ATTEMPTS`], else
    /// FAILED with the note. Each row is its own CAS, so on `Err` the rows already handled stay
    /// handled and the failing row is unchanged (04-lld/00-claim-state §3 sweeper).
    fn sweep_now(&self) -> Result<u32, Error> {
        let now = self.clock.monotonic();
        let lease = lease_from(now)?;
        let mut count = 0u32;
        for row in self.store.expired(now)? {
            let hit = if row.attempts < MAX_ATTEMPTS {
                self.store.take_over(&row.key, now, lease, true)?.is_some()
            } else {
                let mut note = StoredResult::default();
                note.http_status = Some(200);
                note.result = Some(FAILED_NOTE.to_owned());
                self.store.fail(&row.key, now, note)?
            };
            count = count.saturating_add(u32::from(hit));
        }
        Ok(count)
    }

    /// `release_own`: empty is a no-op; else every key is checked, then one batched owner-checked
    /// store call sets `lease_until = now` (04-lld/02-w2-core-bin §1 A27).
    fn release_now(&self, pairs: &[(String, i32)]) -> Result<(), Error> {
        if pairs.is_empty() {
            return Ok(());
        }
        let keys = pairs
            .iter()
            .map(|(key, attempt_id)| Ok((parse_key(key)?, *attempt_id)))
            .collect::<Result<Vec<_>, Error>>()?;
        self.store.release_own(&keys, self.clock.monotonic())?;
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

// Written out as `#[async_trait]` expands the `Idem` declaration: `async-trait` is only a
// dev-dependency of this crate (evidence/U1.4/defects.md D2). The store calls are synchronous.
impl Idem for IdemService {
    fn claim<'life0, 'life1, 'async_trait>(
        &'life0 self,
        key: &'life1 str,
        t0: Mono,
    ) -> PortFuture<'async_trait, Claim>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(ready(self.claim_now(key, t0)))
    }

    /// Never calls `tx.commit()`: the caller owns the write transaction (04-lld/00-claim-state §3).
    fn finish<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        _tx: &'life1 mut Box<dyn Tx>,
        key: &'life2 str,
        attempt_id: i32,
        result: StoredResult,
    ) -> PortFuture<'async_trait, ()>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(ready(self.finish_now(key, attempt_id, result)))
    }

    fn cas_takeover<'life0, 'life1, 'async_trait>(
        &'life0 self,
        key: &'life1 str,
    ) -> PortFuture<'async_trait, Option<i32>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(ready(self.takeover_now(key)))
    }

    fn sweep<'life0, 'async_trait>(&'life0 self) -> PortFuture<'async_trait, u32>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(ready(self.sweep_now()))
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

    fn release_own<'life0, 'life1, 'async_trait>(
        &'life0 self,
        pairs: &'life1 [(String, i32)],
    ) -> PortFuture<'async_trait, ()>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(ready(self.release_now(pairs)))
    }
}
