//! U2.62 M18 `delivery_net` tests: the delivery txn of 12-delta-v061-txn.md §3 (handover + credit +
//! new nets, steps 0-12). Every test name starts with `delivery_net_`, so
//! `cargo test -p toolaah-delivery -- delivery_net` selects them all.
//!
//! The ports are fakes over one in-memory [`World`]: a transaction stages a copy, `commit` writes it
//! back (after the `trg_dn_sums` check), and dropping it rolls back. The world enforces the 0214
//! guards the txn relies on (net key, `trg_dn_insert`, `trg_dnt_member`, `trg_dnc_cap`). Every
//! statement, port call and commit is recorded in order. `pg` (feature `postgres`) runs the same txn
//! on a real schema.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod credit;
mod errors;
mod nets;
mod order;
mod paths;
mod pg;
mod refusals;
mod retry;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_delivery::carry_settle_ask::StepMode;
use toolaah_delivery::delivery_net::{
    ALLOC_DO_SQL, ALLOC_LOCK_SQL, ALLOC_PACKAGE_QTY_SQL, ALLOC_STATE_SQL, ALLOC_TRADE_SQL,
    ALLOC_VERSION_SQL, ALLOC_WEIGHT_SQL, ASK_SERIES_BUMP_SQL, ASK_SERIES_LOCK_SQL,
    ASK_SERIES_UPSERT_SQL, CREDIT_INSERT_SQL, DEFAULT_ISSUER_KEY, DELIVERED_SQL, DeliveryNet,
    DeliveryNetError, DeliveryNetReq, FR60_DELIVERY_JID_KEY, Fr55Extra, INVOICE_ROOT_SQL,
    LIVE_NET_NEXT_SQL, LOCK_TIMEOUT_SQL, MEMBER_INSERT_SQL, MSG_CLAIM_FENCE_SQL,
    NET_ASK_EXPIRE_SQL, NET_ASK_INSERT_SQL, NET_CREDITED_SQL, NET_E4_SQL, NET_FULFIL_SQL,
    NET_INSERT_SQL, NET_INVOICE_INSERT_SQL, NET_KEY_EXISTS_SQL, NET_LOCK_SQL, NET_MEMBER_NEXT_SQL,
    NET_STATUS_SQL, NetFr55, RELEASE_SQL, TRADE_COMMODITY_SQL, TRADE_LOCK_SQL, TRADE_QTY_SQL,
    TRADE_SELL_PARTY_SQL,
};
use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, IstDate, Ledger, Mono, NewEvent, Param, Setting, Settings,
    Source, StoredResult, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{
    AllocationId, CommodityId, DocId, EventSeq, Money, PartyId, Qty, TradeId, Version,
};

/// Runs a future that never waits; every fake future is ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// The DO (`doc(kind='DO')`) of the handover.
pub const DO: i64 = 900;
/// Another DO, for an older net.
pub const DO_OLD: i64 = 800;
pub const PARTY_A: i64 = 10;
pub const PARTY_B: i64 = 11;
pub const SILVER: i64 = 20;
pub const SILVER_2: i64 = 21;
pub const GOLD: i64 = 30;
/// One peti: 30 kg in 1e-4 kg.
pub const PETI: i64 = 300_000;
pub const JID: &str = "120363000000000002@g.us";
pub const ISSUER: i64 = 3;
pub const AT: UtcTime = UtcTime::from_unix_micros(1_765_000_000_000_000);
pub const HANDOVER_DATE: IstDate = IstDate {
    year: 2026,
    month: 12,
    day: 6,
};
pub const KEY: &str = "wamid.u262";

// Test-only statements the fake ports run through the caller's `Tx`, so they stage and roll back
// with it and appear in the recorded order.
pub const FAKE_FINISH: &str = "fake: Idem::finish";
pub const FAKE_APPEND: &str = "fake: Ledger::append";
pub const FAKE_FR55: &str = "fake: FR-55 seam";

/// One recorded call, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Claim,
    Begin,
    Sql(&'static str, Vec<Param>),
    Commit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeRow {
    pub sell: bool,
    pub party: i64,
    pub commodity: i64,
    pub qty: i64,
    /// `delivered_qty` from allocations outside this test's rows.
    pub delivered: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocRow {
    pub trade: i64,
    pub state: &'static str,
    pub version: i64,
    pub weight: i64,
    pub package_qty: Option<i64>,
    pub do_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetRow {
    pub do_id: i64,
    pub party: i64,
    pub commodity: i64,
    pub net_e4: i64,
    pub petis: i64,
    pub w_e4: i64,
    pub status: String,
    /// Inserted by the current transaction (`created_xid = pg_current_xact_id()`).
    pub this_tx: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRow {
    pub petis: i64,
    pub w_e4: i64,
    pub d_e4: i64,
    pub resid_e4: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskRow {
    pub q_no: String,
    pub kind: String,
    pub chat_jid: String,
    pub net_id: Option<i64>,
    pub trade_id: Option<i64>,
    pub state: String,
}

/// Committed (or, inside a transaction, staged) database state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct World {
    pub attempt_id: i64,
    pub trades: BTreeMap<i64, TradeRow>,
    pub allocs: BTreeMap<i64, AllocRow>,
    pub nets: BTreeMap<i64, NetRow>,
    pub members: BTreeMap<(i64, i64), MemberRow>,
    pub credits: BTreeMap<(i64, i64, i64), i64>,
    pub links: BTreeMap<i64, i64>,
    /// `(party, do)` -> the current invoice's `chain_root_id`.
    pub invoice_roots: BTreeMap<(i64, i64), i64>,
    pub asks: Vec<AskRow>,
    pub series_next: i64,
    pub next_net: i64,
}

impl World {
    pub fn new() -> World {
        World {
            attempt_id: 1,
            series_next: 7,
            next_net: 500,
            ..World::default()
        }
    }

    /// A sell trade of `party` / `commodity` with `qty` and `delivered` before this handover.
    pub fn sell(&mut self, id: i64, party: i64, commodity: i64, qty: i64, delivered: i64) {
        self.trades.insert(
            id,
            TradeRow {
                sell: true,
                party,
                commodity,
                qty,
                delivered,
            },
        );
    }

    pub fn buy(&mut self, id: i64, party: i64, commodity: i64, qty: i64) {
        self.trades.insert(
            id,
            TradeRow {
                sell: false,
                party,
                commodity,
                qty,
                delivered: 0,
            },
        );
    }

    /// A COMMITTED peti allocation of one [`PETI`] with bar `weight`.
    pub fn peti(&mut self, id: i64, trade: i64, weight: i64) {
        self.allocs.insert(
            id,
            AllocRow {
                trade,
                state: "COMMITTED",
                version: 1,
                weight,
                package_qty: Some(PETI),
                do_id: None,
            },
        );
    }

    /// A COMMITTED gold allocation (no package_qty).
    pub fn bar(&mut self, id: i64, trade: i64, weight: i64) {
        self.allocs.insert(
            id,
            AllocRow {
                trade,
                state: "COMMITTED",
                version: 1,
                weight,
                package_qty: None,
                do_id: None,
            },
        );
    }

    /// A committed net from an older txn with one member per `(trade, d_e4, resid_e4)`.
    pub fn old_net(
        &mut self,
        id: i64,
        do_id: i64,
        party: i64,
        commodity: i64,
        status: &str,
        members: &[(i64, i64, i64)],
    ) {
        let net_e4: i64 = members.iter().map(|m| m.1).sum();
        let petis = i64::try_from(members.len()).unwrap();
        self.nets.insert(
            id,
            NetRow {
                do_id,
                party,
                commodity,
                net_e4,
                petis,
                w_e4: petis * PETI,
                status: status.to_owned(),
                this_tx: false,
            },
        );
        for &(trade, d_e4, resid_e4) in members {
            self.members.insert(
                (id, trade),
                MemberRow {
                    petis: 1,
                    w_e4: PETI,
                    d_e4,
                    resid_e4,
                },
            );
        }
    }

    /// The `trade_delivery_v.delivered_qty` of `trade`.
    pub fn delivered(&self, trade: i64) -> i64 {
        let base = self.trades.get(&trade).map_or(0, |t| t.delivered);
        base + self
            .allocs
            .values()
            .filter(|a| a.trade == trade && matches!(a.state, "RELEASED" | "RECEIVED"))
            .map(|a| a.weight)
            .sum::<i64>()
    }

    pub fn credited(&self, net: i64) -> i64 {
        self.credits
            .iter()
            .filter(|(k, _)| k.0 == net)
            .map(|(_, v)| *v)
            .sum()
    }

    /// Nets this test created (absent from `before`).
    pub fn new_nets(&self, before: &World) -> Vec<(i64, NetRow)> {
        self.nets
            .iter()
            .filter(|(id, _)| !before.nets.contains_key(id))
            .map(|(id, n)| (*id, n.clone()))
            .collect()
    }
}

type Hook = Box<dyn FnMut(&mut World) + Send>;

/// Shared fake state: the committed world, the call log, hooks and forced errors.
#[derive(Default)]
pub struct Shared {
    pub world: World,
    pub log: Vec<Call>,
    pub events: Vec<NewEvent>,
    /// Run before the statement, on the committed world and the staged copy: a concurrent commit.
    pub hooks: Vec<(&'static str, usize, Hook)>,
    /// The next `n` runs of the statement fail with the error.
    pub fail: Vec<(&'static str, usize, Error)>,
    /// `NET_ASK_INSERT_SQL` hits 0 rows (forced m3 case).
    pub ask_insert_zero: bool,
    pub claim: Option<Claim>,
    pub finished: Vec<StoredResult>,
}

#[derive(Clone, Default)]
pub struct Fake(pub Arc<Mutex<Shared>>);

impl Fake {
    pub fn new(world: World) -> Fake {
        Fake(Arc::new(Mutex::new(Shared {
            world,
            ..Shared::default()
        })))
    }

    pub fn world(&self) -> World {
        self.0.lock().unwrap().world.clone()
    }

    pub fn log(&self) -> Vec<Call> {
        self.0.lock().unwrap().log.clone()
    }

    pub fn events(&self) -> Vec<NewEvent> {
        self.0.lock().unwrap().events.clone()
    }

    pub fn hook(
        &self,
        sql: &'static str,
        times: usize,
        f: impl FnMut(&mut World) + Send + 'static,
    ) {
        self.0.lock().unwrap().hooks.push((sql, times, Box::new(f)));
    }

    pub fn fail(&self, sql: &'static str, times: usize, e: Error) {
        self.0.lock().unwrap().fail.push((sql, times, e));
    }

    pub fn ask_insert_zero(&self) {
        self.0.lock().unwrap().ask_insert_zero = true;
    }

    pub fn claim_done(&self, stored: StoredResult) {
        self.0.lock().unwrap().claim = Some(Claim::Done(stored));
    }

    fn push(&self, c: Call) {
        self.0.lock().unwrap().log.push(c);
    }

    /// The flow over this fake, `settings` with the JID and issuer.
    pub fn flow(&self) -> DeliveryNet {
        DeliveryNet::new(
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            Arc::new(FakeSettings::full()),
            Arc::new(FakeFr55(self.clone())),
        )
    }

    /// The SQL texts run, in order.
    pub fn sqls(&self) -> Vec<&'static str> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Sql(s, _) => Some(s),
                _ => None,
            })
            .collect()
    }

    pub fn count(&self, sql: &str) -> usize {
        self.sqls().iter().filter(|s| **s == sql).count()
    }

    /// Every call that locks or writes, by name, in order: plain reads left out (12-delta-v061-txn.md
    /// §3 order). `append:<action>` and `fr55:<trade>` name the port calls.
    pub fn effects(&self) -> Vec<String> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Claim => Some("claim".to_owned()),
                Call::Begin => Some("begin".to_owned()),
                Call::Commit => Some("commit".to_owned()),
                Call::Sql(s, p) => effect_name(s, &p),
            })
            .collect()
    }

    pub fn commits(&self) -> usize {
        self.log().iter().filter(|c| **c == Call::Commit).count()
    }

    pub fn begins(&self) -> usize {
        self.log().iter().filter(|c| **c == Call::Begin).count()
    }

    /// `(trade, extra_e4, new_member)` of every FR-55 seam call, in order.
    pub fn fr55_calls(&self) -> Vec<(i64, i64, bool)> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Sql(FAKE_FR55, p) => match p.as_slice() {
                    [Param::I64(t), Param::I64(x), Param::Bool(n)] => Some((*t, *x, *n)),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    /// Statements that write (INSERT / UPDATE / fake port writes), in order.
    pub fn writes(&self) -> Vec<&'static str> {
        self.sqls()
            .into_iter()
            .filter(|s| s.starts_with("INSERT") || s.starts_with("UPDATE") || s.starts_with("fake"))
            .collect()
    }
}

fn effect_name(sql: &'static str, p: &[Param]) -> Option<String> {
    let name = match sql {
        s if s == LOCK_TIMEOUT_SQL => "lock_timeout",
        s if s == MSG_CLAIM_FENCE_SQL => "fence",
        s if s == TRADE_LOCK_SQL => "trade_lock",
        s if s == ALLOC_LOCK_SQL => "alloc_lock",
        s if s == RELEASE_SQL => "release",
        s if s == NET_LOCK_SQL => "net_lock",
        s if s == CREDIT_INSERT_SQL => "credit",
        s if s == NET_FULFIL_SQL => "fulfil",
        s if s == NET_INSERT_SQL => "net",
        s if s == MEMBER_INSERT_SQL => "member",
        s if s == NET_INVOICE_INSERT_SQL => "link",
        s if s == ASK_SERIES_UPSERT_SQL => "series_upsert",
        s if s == ASK_SERIES_LOCK_SQL => "series_lock",
        s if s == ASK_SERIES_BUMP_SQL => "series_bump",
        s if s == NET_ASK_INSERT_SQL => "ask",
        s if s == NET_ASK_EXPIRE_SQL => "expire",
        FAKE_FINISH => "finish",
        FAKE_APPEND => {
            return match p.first() {
                Some(Param::Text(a)) => Some(format!("append:{a}")),
                _ => Some("append".to_owned()),
            };
        }
        FAKE_FR55 => {
            return match p.first() {
                Some(Param::I64(t)) => Some(format!("fr55:{t}")),
                _ => Some("fr55".to_owned()),
            };
        }
        _ => return None,
    };
    Some(name.to_owned())
}

/// The `lock_order.txt` slot and mode of an effect name; port calls and BEGIN/COMMIT map to `None`.
pub fn slot(effect: &str) -> Option<(&'static str, StepMode)> {
    Some(match effect {
        "fence" => ("msg_claim", StepMode::ForUpdate),
        "trade_lock" => ("trade", StepMode::ForUpdate),
        "alloc_lock" => ("allocation", StepMode::ForUpdate),
        "release" => ("allocation", StepMode::Update),
        "net_lock" => ("delivery_net", StepMode::ForUpdate),
        "credit" | "net" | "member" | "link" => ("delivery_net", StepMode::Insert),
        "fulfil" => ("delivery_net", StepMode::Update),
        e if e.starts_with("fr55") => ("excess_entry", StepMode::Insert),
        "series_upsert" => ("series", StepMode::Insert),
        "series_lock" => ("series", StepMode::ForUpdate),
        "series_bump" => ("series", StepMode::Update),
        "ask" => ("ask", StepMode::Insert),
        "expire" => ("ask", StepMode::Update),
        e if e.starts_with("append") => ("ledger_head", StepMode::Append),
        _ => return None,
    })
}

fn db_err(msg: &str) -> Error {
    Error::new(
        ErrorCode::Internal,
        format!("db: error returned from database: {msg}"),
    )
}

fn i(p: &[Param], n: usize) -> i64 {
    match p.get(n) {
        Some(Param::I64(v)) => *v,
        Some(Param::Text(t)) => t.parse().unwrap(),
        other => panic!("param {n} is not an integer: {other:?}"),
    }
}

fn text(p: &[Param], n: usize) -> String {
    match p.get(n) {
        Some(Param::Text(t)) => t.to_string(),
        other => panic!("param {n} is not text: {other:?}"),
    }
}

/// `{1,2,3}` (the `$1::text::bigint[]` literal) to ids.
fn array(p: &[Param]) -> Vec<i64> {
    let t = text(p, 0);
    let inner = t
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap();
    if inner.is_empty() {
        return Vec::new();
    }
    inner.split(',').map(|s| s.parse().unwrap()).collect()
}

const LIVE: [&str; 3] = ["AWAIT_PICK", "CARRIED", "PRICE_DIFF_AWAIT_FIX"];

struct FakeTx {
    fake: Fake,
    staged: World,
}

impl FakeTx {
    fn before(&mut self, sql: &'static str) -> Result<(), Error> {
        let mut shared = self.fake.0.lock().unwrap();
        let Shared {
            world, hooks, fail, ..
        } = &mut *shared;
        // One hook per run of the statement: the first one still armed.
        if let Some((_, times, f)) = hooks.iter_mut().find(|(s, t, _)| *s == sql && *t > 0) {
            *times -= 1;
            f(world);
            f(&mut self.staged);
        }
        for (s, times, e) in fail.iter_mut() {
            if *s == sql && *times > 0 {
                *times -= 1;
                return Err(e.clone());
            }
        }
        Ok(())
    }

    fn run(&mut self, sql: &'static str, p: &[Param]) -> Result<(u64, Option<i64>), Error> {
        self.fake.push(Call::Sql(sql, p.to_vec()));
        self.before(sql)?;
        let ask_zero = self.fake.0.lock().unwrap().ask_insert_zero;
        let w = &mut self.staged;
        let one = |v: Option<i64>| Ok((u64::from(v.is_some()), v));
        match sql {
            s if s == LOCK_TIMEOUT_SQL => one(Some(0)),
            s if s == MSG_CLAIM_FENCE_SQL => one(Some(w.attempt_id)),
            s if s == ALLOC_TRADE_SQL => one(w.allocs.get(&i(p, 0)).map(|a| a.trade)),
            s if s == ALLOC_WEIGHT_SQL => one(w.allocs.get(&i(p, 0)).map(|a| a.weight)),
            s if s == ALLOC_PACKAGE_QTY_SQL => {
                one(w.allocs.get(&i(p, 0)).and_then(|a| a.package_qty))
            }
            s if s == TRADE_SELL_PARTY_SQL => {
                one(w.trades.get(&i(p, 0)).filter(|t| t.sell).map(|t| t.party))
            }
            s if s == TRADE_COMMODITY_SQL => one(w.trades.get(&i(p, 0)).map(|t| t.commodity)),
            s if s == TRADE_QTY_SQL => one(w.trades.get(&i(p, 0)).map(|t| t.qty)),
            s if s == DELIVERED_SQL => one(Some(w.delivered(i(p, 0)))),
            s if s == LIVE_NET_NEXT_SQL => {
                let (trade, after) = (i(p, 0), i(p, 1));
                one(w
                    .members
                    .keys()
                    .filter(|(n, t)| {
                        *t == trade
                            && *n > after
                            && w.nets
                                .get(n)
                                .is_some_and(|x| LIVE.contains(&x.status.as_str()))
                    })
                    .map(|(n, _)| *n)
                    .min())
            }
            s if s == NET_STATUS_SQL => {
                one(w.nets.get(&i(p, 0)).map(|n| match n.status.as_str() {
                    "AWAIT_PICK" => 1,
                    "CARRIED" => 2,
                    "PRICE_DIFF_AWAIT_FIX" => 3,
                    _ => 0,
                }))
            }
            s if s == NET_MEMBER_NEXT_SQL => {
                let (net, after) = (i(p, 0), i(p, 1));
                one(w
                    .members
                    .keys()
                    .filter(|(n, t)| *n == net && *t > after)
                    .map(|(_, t)| *t)
                    .min())
            }
            s if s == TRADE_LOCK_SQL => {
                let ids = array(p);
                let n = ids.iter().filter(|t| w.trades.contains_key(t)).count();
                Ok((n as u64, ids.first().copied()))
            }
            s if s == NET_KEY_EXISTS_SQL => {
                let (d, party, c) = (i(p, 0), i(p, 1), i(p, 2));
                one(w
                    .nets
                    .iter()
                    .find(|(_, n)| n.do_id == d && n.party == party && n.commodity == c)
                    .map(|(id, _)| *id))
            }
            s if s == ALLOC_LOCK_SQL => {
                let ids = array(p);
                let n = ids.iter().filter(|a| w.allocs.contains_key(a)).count();
                Ok((n as u64, ids.first().copied()))
            }
            s if s == ALLOC_STATE_SQL => one(w.allocs.get(&i(p, 0)).map(|a| match a.state {
                "PREVIEW" => 0,
                "COMMITTED" => 1,
                "BILLED" => 2,
                "RELEASED" => 3,
                "RECEIVED" => 4,
                "REVERSED" => 5,
                _ => -1,
            })),
            s if s == ALLOC_VERSION_SQL => one(w.allocs.get(&i(p, 0)).map(|a| a.version)),
            s if s == ALLOC_DO_SQL => one(w.allocs.get(&i(p, 0)).and_then(|a| a.do_id)),
            s if s == RELEASE_SQL => {
                let (id, d, ver) = (i(p, 0), i(p, 2), i(p, 3));
                assert_eq!(text(p, 1), "2026-12-06", "release binds the handover date");
                match w.allocs.get_mut(&id) {
                    Some(a) if a.version == ver && a.do_id.is_none_or(|x| x == d) => {
                        a.state = "RELEASED";
                        a.do_id = Some(d);
                        a.version += 1;
                        Ok((1, None))
                    }
                    _ => Ok((0, None)),
                }
            }
            s if s == NET_LOCK_SQL => {
                let ids = array(p);
                let n = ids.iter().filter(|x| w.nets.contains_key(x)).count();
                Ok((n as u64, ids.first().copied()))
            }
            s if s == NET_E4_SQL => one(w.nets.get(&i(p, 0)).map(|n| n.net_e4)),
            s if s == NET_CREDITED_SQL => one(Some(w.credited(i(p, 0)))),
            s if s == CREDIT_INSERT_SQL => {
                let (net, trade, receipt, credit) = (i(p, 0), i(p, 1), i(p, 2), i(p, 3));
                if !w.members.contains_key(&(net, trade)) {
                    return Err(db_err(
                        "insert or update on table \"delivery_net_credit\" violates foreign key constraint",
                    ));
                }
                let n = w.nets.get(&net).unwrap();
                if !matches!(n.status.as_str(), "AWAIT_PICK" | "CARRIED") || credit <= 0 {
                    return Err(db_err("toolaah:net_immut"));
                }
                if w.credits.contains_key(&(net, trade, receipt)) {
                    return Ok((0, None));
                }
                if w.credited(net) + credit > -n.net_e4 {
                    return Err(db_err("toolaah:net_immut"));
                }
                w.credits.insert((net, trade, receipt), credit);
                Ok((1, None))
            }
            s if s == NET_FULFIL_SQL => match w.nets.get_mut(&i(p, 0)) {
                Some(n) if matches!(n.status.as_str(), "AWAIT_PICK" | "CARRIED") => {
                    n.status = "FULFILLED".to_owned();
                    Ok((1, None))
                }
                _ => Ok((0, None)),
            },
            s if s == NET_INSERT_SQL => {
                let (d, party, c, net_e4, petis, w_e4) =
                    (i(p, 0), i(p, 1), i(p, 2), i(p, 3), i(p, 4), i(p, 5));
                let status = text(p, 6);
                if w.nets
                    .values()
                    .any(|n| n.do_id == d && n.party == party && n.commodity == c)
                {
                    return Err(db_err(
                        "duplicate key value violates unique constraint \"delivery_net_do_party_side_commodity_key\"",
                    ));
                }
                let want = match net_e4 {
                    0 => "NET_ZERO",
                    x if x > 0 => "AWAIT_FIX",
                    _ => "AWAIT_PICK",
                };
                if status != want {
                    return Err(db_err("toolaah:net_immut"));
                }
                let id = w.next_net;
                w.next_net += 1;
                w.nets.insert(
                    id,
                    NetRow {
                        do_id: d,
                        party,
                        commodity: c,
                        net_e4,
                        petis,
                        w_e4,
                        status,
                        this_tx: true,
                    },
                );
                one(Some(id))
            }
            s if s == MEMBER_INSERT_SQL => {
                let (net, trade) = (i(p, 0), i(p, 1));
                let n = w.nets.get(&net).unwrap();
                let t = w.trades.get(&trade).unwrap();
                let released = w.allocs.values().any(|a| {
                    a.trade == trade
                        && a.do_id == Some(n.do_id)
                        && a.package_qty.is_some()
                        && a.state == "RELEASED"
                });
                if !(n.this_tx
                    && t.sell
                    && t.party == n.party
                    && t.commodity == n.commodity
                    && released)
                {
                    return Err(db_err("toolaah:net_immut"));
                }
                w.members.insert(
                    (net, trade),
                    MemberRow {
                        petis: i(p, 2),
                        w_e4: i(p, 3),
                        d_e4: i(p, 4),
                        resid_e4: i(p, 5),
                    },
                );
                Ok((1, None))
            }
            s if s == INVOICE_ROOT_SQL => one(w.invoice_roots.get(&(i(p, 0), i(p, 1))).copied()),
            s if s == NET_INVOICE_INSERT_SQL => {
                let (net, root) = (i(p, 0), i(p, 1));
                if w.links.contains_key(&net) {
                    return Ok((0, None));
                }
                w.links.insert(net, root);
                Ok((1, None))
            }
            s if s == ASK_SERIES_UPSERT_SQL => Ok((0, None)),
            s if s == ASK_SERIES_LOCK_SQL => one(Some(w.series_next)),
            s if s == ASK_SERIES_BUMP_SQL => {
                w.series_next += 1;
                Ok((1, None))
            }
            s if s == NET_ASK_INSERT_SQL => {
                let net = i(p, 3);
                let open = w.asks.iter().any(|a| {
                    a.net_id == Some(net)
                        && a.state == "OPEN"
                        && matches!(a.kind.as_str(), "carry_settle" | "net_fix")
                });
                if open || ask_zero {
                    return Ok((0, None));
                }
                w.asks.push(AskRow {
                    q_no: text(p, 0),
                    kind: text(p, 1),
                    chat_jid: text(p, 2),
                    net_id: Some(net),
                    trade_id: None,
                    state: "OPEN".to_owned(),
                });
                Ok((1, None))
            }
            s if s == NET_ASK_EXPIRE_SQL => {
                let net: i64 = text(p, 0).parse().unwrap();
                let mut n = 0;
                for a in w.asks.iter_mut() {
                    if a.kind == "carry_settle" && a.net_id == Some(net) && a.state == "OPEN" {
                        a.state = "EXPIRED".to_owned();
                        n += 1;
                    }
                }
                Ok((n, None))
            }
            FAKE_FINISH | FAKE_APPEND | FAKE_FR55 => Ok((1, None)),
            other => panic!("unexpected statement: {other}"),
        }
    }

    /// `trg_dn_sums` at COMMIT: 1..128 members whose sums equal the net's.
    fn sums_ok(&self) -> bool {
        self.staged
            .nets
            .iter()
            .filter(|(_, n)| n.this_tx)
            .all(|(id, n)| {
                let m: Vec<&MemberRow> = self
                    .staged
                    .members
                    .iter()
                    .filter(|(k, _)| k.0 == *id)
                    .map(|(_, v)| v)
                    .collect();
                (1..=128).contains(&m.len())
                    && m.iter().map(|x| x.w_e4).sum::<i64>() == n.w_e4
                    && m.iter().map(|x| x.petis).sum::<i64>() == n.petis
                    && m.iter().map(|x| x.d_e4).sum::<i64>() == n.net_e4
            })
    }
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.fake.push(Call::Commit);
        if !self.sums_ok() {
            return Err(Error::new(
                ErrorCode::Held,
                "COMMIT failed, outcome unknown: error returned from database: toolaah:net_sums",
            ));
        }
        let mut staged = self.staged;
        for n in staged.nets.values_mut() {
            n.this_tx = false;
        }
        self.fake.0.lock().unwrap().world = staged;
        Ok(())
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.run(sql, params).map(|(n, _)| n)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.run(sql, params).map(|(_, v)| v)
    }
}

#[async_trait]
impl Db for Fake {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        self.push(Call::Begin);
        Ok(Box::new(FakeTx {
            fake: self.clone(),
            staged: self.world(),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl Idem for Fake {
    async fn claim(&self, _key: &str, _t0: Mono) -> Result<Claim, Error> {
        self.push(Call::Claim);
        let claim = self.0.lock().unwrap().claim.clone();
        Ok(claim.unwrap_or(Claim::InProgress {
            lease: Mono::from_duration(std::time::Duration::ZERO),
            attempt_id: 1,
        }))
    }

    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        _key: &str,
        _attempt_id: i32,
        result: StoredResult,
    ) -> Result<(), Error> {
        tx.execute(FAKE_FINISH, &[]).await?;
        self.0.lock().unwrap().finished.push(result);
        Ok(())
    }

    async fn cas_takeover(&self, _key: &str) -> Result<Option<i32>, Error> {
        Ok(None)
    }

    async fn sweep(&self) -> Result<u32, Error> {
        Ok(0)
    }

    fn dup_key(
        &self,
        _party_id: PartyId,
        _commodity_id: CommodityId,
        _qty: Qty,
        _premium_paise: Option<Money>,
        _trade_day: IstDate,
    ) -> [u8; 32] {
        [0; 32]
    }

    async fn release_own(&self, _pairs: &[(String, i32)]) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl Ledger for Fake {
    async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        tx.execute(FAKE_APPEND, &[Param::Text(event.action.clone().into())])
            .await?;
        let mut s = self.0.lock().unwrap();
        s.events.push(event);
        Ok(EventSeq::new(i64::try_from(s.events.len()).unwrap()))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }
}

/// The FR-55 seam fake: records the call through the `Tx` and returns one `fr55.extra` event.
pub struct FakeFr55(pub Fake);

#[async_trait]
impl NetFr55 for FakeFr55 {
    async fn bill_extra(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        at: UtcTime,
        extra: &Fr55Extra,
    ) -> Result<Vec<NewEvent>, Error> {
        tx.execute(
            FAKE_FR55,
            &[
                Param::I64(extra.trade_id.get()),
                Param::I64(extra.extra.e4()),
                Param::Bool(extra.new_member),
            ],
        )
        .await?;
        Ok(vec![NewEvent::new(
            at,
            ctx.actor.clone(),
            ctx.source,
            "fr55.extra",
            "trade",
            extra.trade_id.get().to_string(),
            Version::INITIAL,
        )])
    }
}

/// `Settings` with fixed values; a missing key is `NOT_FOUND`.
pub struct FakeSettings(pub HashMap<&'static str, &'static str>);

impl FakeSettings {
    pub fn full() -> FakeSettings {
        FakeSettings(HashMap::from([
            (FR60_DELIVERY_JID_KEY, "\"120363000000000002@g.us\""),
            (DEFAULT_ISSUER_KEY, "3"),
        ]))
    }
}

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.0
            .get(key)
            .map(|v| Setting::new(key, Version::INITIAL, *v))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no such setting"))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        _key: &str,
        _expected: Version,
        _value: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }
}

pub fn ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "919800000002");
    ctx.msg_id = Some(KEY.to_owned());
    ctx
}

/// A request for `allocations` with `final_trades`.
pub fn req(allocations: &[i64], final_trades: &[i64]) -> DeliveryNetReq {
    DeliveryNetReq {
        key: KEY.to_owned(),
        t0: Mono::from_duration(std::time::Duration::ZERO),
        ctx: ctx(),
        at: AT,
        do_id: DocId::new(DO),
        allocations: allocations.iter().copied().map(AllocationId::new).collect(),
        delivery_date: HANDOVER_DATE,
        final_trades: final_trades.iter().copied().map(TradeId::new).collect(),
    }
}

/// Runs the flow once over `fake`.
pub fn run(fake: &Fake, r: &DeliveryNetReq) -> Result<StoredResult, DeliveryNetError> {
    block_on(fake.flow().deliver(r))
}

/// The error's code number.
pub fn code(e: &DeliveryNetError) -> u16 {
    e.code()
}

/// Asserts no write reached the committed world and nothing committed.
pub fn assert_zero_writes(fake: &Fake, before: &World) {
    assert_eq!(fake.commits(), 0, "no COMMIT");
    assert_eq!(&fake.world(), before, "committed world unchanged");
    assert!(fake.events().is_empty(), "no ledger event appended");
}

/// Ids of a set, for messages.
pub fn ids<T: Copy + Ord>(s: &BTreeSet<T>) -> Vec<T> {
    s.iter().copied().collect()
}

/// Gold sell trade 1 (party A), one bar (allocation 101) of exactly its qty: a plain handover.
pub fn handover_only() -> World {
    let mut w = World::new();
    w.sell(1, PARTY_A, GOLD, 10_000, 0);
    w.bar(101, 1, 10_000);
    w
}

/// Trade 1 (party A, silver, one peti, 29.8 kg delivered) is the one member of live net 400
/// (`status`, net -0.2 kg, older DO); allocation 101 of trade 1 tops up `top_up`.
pub fn credit_world(status: &str, top_up: i64) -> World {
    let mut w = World::new();
    w.sell(1, PARTY_A, SILVER, PETI, PETI - 2_000);
    w.old_net(400, DO_OLD, PARTY_A, SILVER, status, &[(1, -2_000, 2_000)]);
    w.peti(101, 1, top_up);
    w
}

/// [`credit_world`] (SP, +0.1 kg) plus trade 2 (party A, silver, one peti) whose allocation 102
/// weighs 30.2 kg: a final delivery that makes a +0.2 kg net.
pub fn mixed() -> World {
    let mut w = credit_world("AWAIT_PICK", 1_000);
    w.sell(2, PARTY_A, SILVER, PETI, 0);
    w.peti(102, 2, PETI + 2_000);
    w
}

/// Trade 1 (party B, silver, +0.2 kg, allocation 101) and trade 2 (party A, silver, -0.3 kg,
/// allocation 102), both final: two new nets.
pub fn two_nets() -> World {
    let mut w = World::new();
    w.sell(1, PARTY_B, SILVER, PETI, 0);
    w.peti(101, 1, PETI + 2_000);
    w.sell(2, PARTY_A, SILVER, PETI, 0);
    w.peti(102, 2, PETI - 3_000);
    w
}
