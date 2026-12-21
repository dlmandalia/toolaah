//! `PgHandoffStore`: `HandoffStore` in the caller's `Tx` (handoff/store.rs; contracts/sql/0002_party.sql,
//! 0011_msg_claim.sql, 0013_setting_metric.sql, 0020_outbox_holding_lock.sql, 0202_party_contact.sql,
//! 0203_outbox_gate.sql). Every statement goes through `Tx::execute` or `Tx::fetch_i64`, one
//! statement per SQL text. The current value of a setting is its highest `ver` row; `gate_version`
//! and `allowlist_version` are that `ver` (ADR-024, as `toolaah-settings` outbound_gate states it).

use std::borrow::Cow;

use async_trait::async_trait;
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, Param, Tx};
use toolaah_types::{OutboxId, PartyId};

use super::error::{internal, not_found};
use crate::handoff::{Allowlist, DestClass, GateRead, GateState, HandoffRow, HandoffStore};

/// N1 step 2 (0020); a missing claim row locks nothing.
const SHARE_CLAIM: &str = "SELECT 1 FROM msg_claim WHERE key = $1 FOR SHARE";

/// N1 step 3 (0020).
const LOCK_NEW: &str =
    "SELECT id FROM outbox WHERE id = $1 AND state = 'NEW' FOR UPDATE SKIP LOCKED";

const ALLOWLIST_VERSION: &str =
    "SELECT ver::bigint FROM setting WHERE key = 'lks_jid_allowlist' ORDER BY ver DESC LIMIT 1";

/// The next party (keyset on `party_id`) whose `party_number` or shared `party_contact` number is $1
/// (C-V14; 0002, 0202).
const NEXT_NUMBER_PARTY: &str = "SELECT party_id FROM (\
     SELECT party_id FROM party_number WHERE wa_number = $1 \
     UNION SELECT party_id FROM party_contact WHERE number = $1) p \
     WHERE party_id > $2 ORDER BY party_id LIMIT 1";

/// Locks switch row $1 FOR SHARE and reads `send_on` as 1/0 (0202). `read_gate` runs it once per
/// party in ascending `party_id` order (N2); the `ORDER BY` states that order for the F8 lint.
const SHARE_SWITCH: &str = "SELECT CASE WHEN send_on THEN 1 ELSE 0 END::bigint \
     FROM party_send_switch WHERE party_id = $1 ORDER BY party_id FOR SHARE";

/// Locks the current `outbound_gate` row FOR SHARE and reads its `ver` (0203).
const SHARE_GATE: &str = "SELECT ver::bigint FROM setting WHERE key = 'outbound_gate' \
     ORDER BY ver DESC LIMIT 1 FOR SHARE";

/// The latest `outbound_gate` `ver`, unlocked. Run as its own statement after `SHARE_GATE`, it reads
/// a new READ COMMITTED snapshot, so it sees a close (`ver + 1`) that committed while `SHARE_GATE`
/// waited for the row lock (CR-200 D1; evidence/CR-194/defects.md D1).
const LATEST_GATE: &str =
    "SELECT ver::bigint FROM setting WHERE key = 'outbound_gate' ORDER BY ver DESC LIMIT 1";

/// 1 when gate row `ver` $1 is `{"state":"OPEN",..}`, else 0 (fails closed).
const GATE_OPEN: &str = "SELECT CASE WHEN value->>'state' = 'OPEN' THEN 1 ELSE 0 END::bigint \
     FROM setting WHERE key = 'outbound_gate' AND ver = $1";

const SET_DEST_CLASS: &str = "UPDATE outbox SET dest_class = $2 WHERE id = $1";

const SET_HELD: &str = "UPDATE outbox SET state = 'HELD_GATED', \
     held_at = to_timestamp(0) + $2 * interval '1 microsecond' WHERE id = $1";

const SET_CLAIMED: &str = "UPDATE outbox SET state = 'CLAIMED', \
     claim_until = to_timestamp(0) + $2 * interval '1 microsecond', gate_version = $3 WHERE id = $1";

const SET_CLAIMED_UNGATED: &str = "UPDATE outbox SET state = 'CLAIMED', \
     claim_until = to_timestamp(0) + $2 * interval '1 microsecond', gate_version = NULL WHERE id = $1";

const NEXT_HELD: &str = "SELECT id FROM outbox \
     WHERE state = 'HELD_GATED' AND held_at IS NOT NULL AND id > $1 ORDER BY id LIMIT 1";

const HELD_AT: &str = "SELECT (extract(epoch FROM held_at) * 1000000)::bigint FROM outbox \
     WHERE id = $1 AND state = 'HELD_GATED' AND held_at IS NOT NULL";

/// The current `outbox.trading_day_end` (`HH:MM`, checked by 0203) as minutes after midnight.
const TRADING_DAY_END: &str = "SELECT (split_part(value #>> '{}', ':', 1)::int * 60 \
     + split_part(value #>> '{}', ':', 2)::int)::bigint \
     FROM setting WHERE key = 'outbox.trading_day_end' ORDER BY ver DESC LIMIT 1";

const EXPIRE: &str =
    "UPDATE outbox SET state = 'HELD_EXPIRED' WHERE id = $1 AND state = 'HELD_GATED'";

/// A missing `outbox.trading_day_end` reads as midnight (`toolaah-settings` default).
const DEFAULT_DAY_END: &str = "00:00";

/// The digits of a JID's user part (before `@`, without a `:<device>` suffix), or `None` when it is
/// empty or not all digits.
fn jid_number(jid: &str) -> Option<&str> {
    let user = jid.split_once('@').map_or(jid, |(user, _)| user);
    let user = user.split_once(':').map_or(user, |(user, _)| user);
    (!user.is_empty() && user.bytes().all(|b| b.is_ascii_digit())).then_some(user)
}

/// `minutes` after midnight as `HH:MM`, or `None` outside 00:00-23:59.
fn hhmm(minutes: i64) -> Option<String> {
    if !(0..24 * 60).contains(&minutes) {
        return None;
    }
    let (h, m) = (minutes / 60, minutes % 60);
    let mut out = String::with_capacity(5);
    for (i, d) in [h / 10, h % 10, m / 10, m % 10].into_iter().enumerate() {
        if i == 2 {
            out.push(':');
        }
        out.push(char::from_digit(u32::try_from(d).ok()?, 10)?);
    }
    Some(out)
}

/// The gate state and version for locked `ver` and the unlocked `latest` re-read. A `latest` other
/// than `ver` (a close, or a close and reopen, committed while `SHARE_GATE` waited) or none fails
/// closed at `latest` when present, else at `ver`.
fn gate_state(ver: i64, latest: Option<i64>, open: bool) -> Result<(GateState, i32), Error> {
    let (state, ver) = match latest {
        Some(latest) if latest == ver => (
            if open {
                GateState::Open
            } else {
                GateState::Closed
            },
            ver,
        ),
        Some(latest) => (GateState::Closed, latest),
        None => (GateState::Closed, ver),
    };
    let ver = i32::try_from(ver).map_err(|_| internal("gate version out of range"))?;
    Ok((state, ver))
}

/// The 0203 `dest_class` text.
fn class_param(class: DestClass) -> Param {
    Param::Text(Cow::Borrowed(class.as_str()))
}

/// One row changed, or `NOT_FOUND`.
fn one_row(changed: u64) -> Result<(), Error> {
    if changed == 0 {
        return Err(not_found());
    }
    Ok(())
}

/// `HandoffStore` (handoff/store.rs) on Postgres. Holds no connection: every method runs in the
/// caller's `Tx` and publishes on its commit. It never sets `lock_timeout`; whoever begins the txn
/// does (0012, 0020; evidence/U2.00j/defects.md (d)).
#[derive(Clone, Copy, Debug, Default)]
pub struct PgHandoffStore;

impl PgHandoffStore {
    /// A store over the caller's txns.
    pub fn new() -> PgHandoffStore {
        PgHandoffStore
    }
}

#[async_trait]
impl HandoffStore for PgHandoffStore {
    /// Not buildable on `Tx` (only `execute`/`fetch_i64`): always `INTERNAL`, touching nothing.
    async fn read_row(
        &self,
        _tx: &mut Box<dyn Tx>,
        _id: OutboxId,
    ) -> Result<Option<HandoffRow>, Error> {
        Err(internal(
            "HandoffStore::read_row needs a text/row read the Tx port lacks \
             (evidence/U2.00j/defects.md (b))",
        ))
    }

    async fn share_claim(&self, tx: &mut Box<dyn Tx>, key: &str) -> Result<(), Error> {
        let params = [Param::Text(Cow::Owned(key.to_owned()))];
        tx.execute(SHARE_CLAIM, &params).await?;
        Ok(())
    }

    async fn lock_new(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error> {
        let row = tx.fetch_i64(LOCK_NEW, &[Param::I64(id.get())]).await?;
        Ok(row.is_some())
    }

    async fn allowlist_version(&self, tx: &mut Box<dyn Tx>) -> Result<i64, Error> {
        Ok(tx.fetch_i64(ALLOWLIST_VERSION, &[]).await?.unwrap_or(0))
    }

    /// Not buildable on `Tx` (only `execute`/`fetch_i64`): always `INTERNAL`, touching nothing.
    async fn load_allowlist(&self, _tx: &mut Box<dyn Tx>) -> Result<Allowlist, Error> {
        Err(internal(
            "HandoffStore::load_allowlist needs a text/row read the Tx port lacks \
             (evidence/U2.00j/defects.md (b))",
        ))
    }

    /// Distinct, ascending; empty when the JID's user part is not digits or matches nothing.
    async fn number_parties(&self, tx: &mut Box<dyn Tx>, jid: &str) -> Result<Vec<PartyId>, Error> {
        let Some(number) = jid_number(jid) else {
            return Ok(Vec::new());
        };
        let number = Param::Text(Cow::Owned(number.to_owned()));
        let mut parties = Vec::new();
        let mut last = i64::MIN;
        while let Some(id) = tx
            .fetch_i64(NEXT_NUMBER_PARTY, &[number.clone(), Param::I64(last)])
            .await?
        {
            parties.push(PartyId::new(id));
            last = id;
        }
        Ok(parties)
    }

    /// Locks the switch rows (deduped, ascending) FOR SHARE, then the current gate row FOR SHARE,
    /// and reads the values under those locks. It then re-reads the latest gate `ver` unlocked
    /// (`LATEST_GATE`); when that is not the locked `ver`, the gate reads `Closed` (`gate_state`).
    /// A lock timeout passes through from `tx`.
    async fn read_gate(
        &self,
        tx: &mut Box<dyn Tx>,
        parties: &[PartyId],
    ) -> Result<GateRead, Error> {
        let mut ids = parties.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut switches = Vec::with_capacity(ids.len());
        for id in ids {
            let on = tx.fetch_i64(SHARE_SWITCH, &[Param::I64(id.get())]).await?;
            switches.push((id, on == Some(1)));
        }
        let Some(ver) = tx.fetch_i64(SHARE_GATE, &[]).await? else {
            return Ok(GateRead {
                state: GateState::Closed,
                gate_version: 0,
                switches,
            });
        };
        let latest = tx.fetch_i64(LATEST_GATE, &[]).await?;
        let open = latest == Some(ver)
            && tx.fetch_i64(GATE_OPEN, &[Param::I64(ver)]).await? == Some(1);
        let (state, gate_version) = gate_state(ver, latest, open)?;
        Ok(GateRead {
            state,
            gate_version,
            switches,
        })
    }

    async fn set_dest_class(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        class: DestClass,
    ) -> Result<(), Error> {
        let params = [Param::I64(id.get()), class_param(class)];
        one_row(tx.execute(SET_DEST_CLASS, &params).await?)
    }

    async fn set_held(&self, tx: &mut Box<dyn Tx>, id: OutboxId, at: UtcTime) -> Result<(), Error> {
        let params = [Param::I64(id.get()), Param::I64(at.unix_micros())];
        one_row(tx.execute(SET_HELD, &params).await?)
    }

    async fn set_claimed(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        until: UtcTime,
        gate_version: Option<i32>,
    ) -> Result<(), Error> {
        let (id, until) = (Param::I64(id.get()), Param::I64(until.unix_micros()));
        let changed = match gate_version {
            Some(v) => {
                tx.execute(SET_CLAIMED, &[id, until, Param::I64(i64::from(v))])
                    .await?
            }
            None => tx.execute(SET_CLAIMED_UNGATED, &[id, until]).await?,
        };
        one_row(changed)
    }

    async fn held_rows(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<(OutboxId, UtcTime)>, Error> {
        let mut rows = Vec::new();
        let mut last = i64::MIN;
        while let Some(id) = tx.fetch_i64(NEXT_HELD, &[Param::I64(last)]).await? {
            last = id;
            // A row released by another txn between the two reads is no longer held.
            if let Some(at) = tx.fetch_i64(HELD_AT, &[Param::I64(id)]).await? {
                rows.push((OutboxId::new(id), UtcTime::from_unix_micros(at)));
            }
        }
        Ok(rows)
    }

    async fn trading_day_end(&self, tx: &mut Box<dyn Tx>) -> Result<String, Error> {
        match tx.fetch_i64(TRADING_DAY_END, &[]).await? {
            None => Ok(DEFAULT_DAY_END.to_owned()),
            Some(minutes) => hhmm(minutes).ok_or_else(|| internal("trading day end out of range")),
        }
    }

    async fn expire(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error> {
        Ok(tx.execute(EXPIRE, &[Param::I64(id.get())]).await? == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::{gate_state, hhmm, internal, jid_number};
    use crate::handoff::GateState;

    #[test]
    fn jid_user_part_digits_only() {
        assert_eq!(
            jid_number("919800000001@s.whatsapp.net"),
            Some("919800000001")
        );
        assert_eq!(
            jid_number("919800000001:7@s.whatsapp.net"),
            Some("919800000001")
        );
        assert_eq!(jid_number("919800000001"), Some("919800000001"));
        assert_eq!(jid_number("9198-1600000000@g.us"), None);
        assert_eq!(jid_number("@s.whatsapp.net"), None);
        assert_eq!(jid_number("+919800000001@s.whatsapp.net"), None);
    }

    #[test]
    fn minutes_format_as_hhmm() {
        assert_eq!(hhmm(0).as_deref(), Some("00:00"));
        assert_eq!(hhmm(17 * 60 + 30).as_deref(), Some("17:30"));
        assert_eq!(hhmm(23 * 60 + 59).as_deref(), Some("23:59"));
        assert_eq!(hhmm(24 * 60), None);
        assert_eq!(hhmm(-1), None);
    }

    #[test]
    fn gate_state_reads_locked_ver_when_latest_matches() {
        assert_eq!(gate_state(7, Some(7), true), Ok((GateState::Open, 7)));
        assert_eq!(gate_state(7, Some(7), false), Ok((GateState::Closed, 7)));
    }

    #[test]
    fn gate_state_fails_closed_on_a_newer_ver() {
        // A close committed while SHARE_GATE waited: the locked ver is stale.
        assert_eq!(gate_state(7, Some(8), true), Ok((GateState::Closed, 8)));
        assert_eq!(gate_state(7, Some(8), false), Ok((GateState::Closed, 8)));
        // Close then reopen while waiting: the reopened row is not locked, so still closed.
        assert_eq!(gate_state(7, Some(9), true), Ok((GateState::Closed, 9)));
    }

    #[test]
    fn gate_state_fails_closed_on_a_missing_latest() {
        assert_eq!(gate_state(7, None, true), Ok((GateState::Closed, 7)));
    }

    #[test]
    fn gate_state_rejects_out_of_range_versions() {
        let range = Err(internal("gate version out of range"));
        assert_eq!(gate_state(i64::from(i32::MAX) + 1, None, true), range);
        assert_eq!(gate_state(-(1_i64 << 40), Some(-(1_i64 << 40)), true), range);
        assert_eq!(gate_state(7, Some(i64::MAX), false), range);
    }
}
