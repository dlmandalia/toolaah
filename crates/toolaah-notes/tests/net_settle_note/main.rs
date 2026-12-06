//! U2.64 M38 net settle note tests (12-delta-v061-txn2.md §1, §5; api §2, §4, §6): the i128
//! settle amount, the NET_SHORT and NET_EXTRA notes, and the settle body over a fake store that
//! records every call.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::path::PathBuf;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_notes::net_settle_note::{LinkedInvoice, MemberRate, NetFix, NetNoteRecord};
use toolaah_notes::note::{LockedNote, NoteRecord, NoteStore, NumberRef, SeriesRow};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Mono, NoteFilter, NoteId, NoteKind, Setting, Settings,
    Source, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{IssuerId, TradeId, Version};

// ---------------------------------------------------------------- fakes

/// Runs a future that never waits (every fake is ready at once); the crate has no tokio dev-dep.
fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

struct State {
    /// Every store call, in order.
    ops: Vec<String>,
    /// `(issuer, kind)` of each `series_lock`.
    series: Vec<(IssuerId, NoteKind)>,
    /// Notes passed to `net_note_insert`.
    notes: Vec<NetNoteRecord>,
    /// Net ids passed to `stamp_members`.
    stamps: Vec<i64>,
    cas_rows: u64,
    p_rem: Option<i64>,
    rates: Vec<MemberRate>,
    linked: Option<LinkedInvoice>,
    /// Detail of an error `net_note_insert` returns, if set.
    insert_err: Option<String>,
    next_no: i32,
    commits: u32,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
struct FakeStore {
    state: Arc<Mutex<State>>,
}

const RS: i64 = 100;
const KG: i64 = 10_000;

/// Golden members: 1 kg @ Rs 1,50,000 and 1 kg @ Rs 1,52,000.
fn golden_rates() -> Vec<MemberRate> {
    vec![
        MemberRate {
            trade: TradeId::new(11),
            w_e4: KG,
            rate_p: Some(150_000 * RS),
        },
        MemberRate {
            trade: TradeId::new(12),
            w_e4: KG,
            rate_p: Some(152_000 * RS),
        },
    ]
}

impl FakeStore {
    fn new() -> FakeStore {
        FakeStore {
            state: Arc::new(Mutex::new(State {
                ops: Vec::new(),
                series: Vec::new(),
                notes: Vec::new(),
                stamps: Vec::new(),
                cas_rows: 1,
                p_rem: Some(2000),
                rates: golden_rates(),
                linked: None,
                insert_err: None,
                next_no: 0,
                commits: 0,
            })),
        }
    }

    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn ops(&self) -> Vec<String> {
        self.st().ops.clone()
    }

    fn push(&self, op: &str) {
        self.st().ops.push(op.to_owned());
    }
}

fn unused() -> Error {
    Error::new(ErrorCode::Internal, "not used by net notes")
}

impl NoteStore for FakeStore {
    async fn invoice_issuer(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<Option<IssuerId>, Error> {
        self.push("invoice_issuer");
        Err(unused())
    }

    async fn series_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        issuer: IssuerId,
        kind: NoteKind,
        _fy: &str,
        seed_next: i32,
    ) -> Result<SeriesRow, Error> {
        self.push("series");
        let mut st = self.st();
        st.series.push((issuer, kind));
        if st.next_no == 0 {
            st.next_no = seed_next;
        }
        Ok(SeriesRow {
            id: 300,
            next_no: st.next_no,
        })
    }

    async fn series_advance(
        &self,
        _tx: &mut Box<dyn Tx>,
        _series_id: i64,
        n: i32,
    ) -> Result<(), Error> {
        self.push("series_advance");
        self.st().next_no = n + 1;
        Ok(())
    }

    async fn note_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _record: &NoteRecord,
    ) -> Result<NoteId, Error> {
        self.push("note_insert");
        Err(unused())
    }

    async fn number_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _number: NumberRef,
        _note: NoteId,
    ) -> Result<(), Error> {
        self.push("note_number");
        Ok(())
    }

    async fn note_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _id: NoteId,
    ) -> Result<Option<LockedNote>, Error> {
        self.push("note_lock");
        Err(unused())
    }

    async fn note_supersede(&self, _tx: &mut Box<dyn Tx>, _id: NoteId) -> Result<u64, Error> {
        self.push("note_supersede");
        Err(unused())
    }

    async fn max_rev(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<i16, Error> {
        self.push("max_rev");
        Err(unused())
    }

    async fn burn(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<u64, Error> {
        self.push("burn");
        Err(unused())
    }

    async fn note_get(&self, _id: NoteId) -> Result<Option<NoteRecord>, Error> {
        self.push("note_get");
        Err(unused())
    }

    async fn note_list(&self, _filter: &NoteFilter) -> Result<Vec<NoteRecord>, Error> {
        self.push("note_list");
        Err(unused())
    }
}

impl toolaah_notes::net_settle_note::NetSettleStore for FakeStore {
    async fn net_settle_cas(
        &self,
        _tx: &mut Box<dyn Tx>,
        _net_id: i64,
        _fix: NetFix,
    ) -> Result<u64, Error> {
        self.push("net_cas");
        Ok(self.st().cas_rows)
    }

    async fn net_p_rem(&self, _tx: &mut Box<dyn Tx>, _net_id: i64) -> Result<Option<i64>, Error> {
        self.push("p_rem");
        Ok(self.st().p_rem)
    }

    async fn member_rates(
        &self,
        _tx: &mut Box<dyn Tx>,
        _net_id: i64,
    ) -> Result<Vec<MemberRate>, Error> {
        self.push("rates");
        Ok(self.st().rates.clone())
    }

    async fn stamp_members(&self, _tx: &mut Box<dyn Tx>, net_id: i64) -> Result<u64, Error> {
        self.push("stamp");
        self.st().stamps.push(net_id);
        Ok(0)
    }

    async fn linked_invoice(
        &self,
        _tx: &mut Box<dyn Tx>,
        _net_id: i64,
    ) -> Result<Option<LinkedInvoice>, Error> {
        self.push("linked_invoice");
        Ok(self.st().linked.clone())
    }

    async fn net_note_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        record: &NetNoteRecord,
    ) -> Result<NoteId, Error> {
        self.push("note");
        let mut st = self.st();
        if let Some(detail) = st.insert_err.clone() {
            return Err(Error::new(ErrorCode::Internal, detail));
        }
        let id = NoteId::new(500 + i64::try_from(st.notes.len()).unwrap_or(0));
        let mut row = record.clone();
        row.id = id;
        st.notes.push(row);
        Ok(id)
    }
}

/// Counts `commit`; the module must never call it.
struct FakeTx {
    state: Arc<Mutex<State>>,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        lock(&self.state).commits += 1;
        Ok(())
    }
}

struct FakeDb;

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "the module must not open a tx",
        ))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Only `default_issuer`, when set.
struct FakeSettings {
    default_issuer: Option<&'static str>,
}

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        match (key, self.default_issuer) {
            ("default_issuer", Some(v)) => Ok(Setting::new(key, Version::INITIAL, v)),
            _ => Err(Error::new(ErrorCode::NotFound, "no such setting")),
        }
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

/// 2026-11-10 11:30 IST (FY 26-27).
const NOV_10: i64 = 1_794_290_400_000_000;

struct TestClock;

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(NOV_10)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

fn manifest_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

mod net_settle_note {
    use super::*;
    use toolaah_notes::net_settle_note::{
        NetExtraNote, NetMember, NetNoteError, NetNoteKind, NetNotes, NetSettle, NetSettled,
        map_error, settle_amount,
    };
    use toolaah_notes::settle::{LockKind, LockStep, check_lock_order};
    use toolaah_notes::short_settle_note::ShortSettleSign;
    use toolaah_ports::{NoteDirection, NoteStatus};
    use toolaah_types::{Money, PartyId};

    const NET: i64 = 77;
    const FIX: i64 = 153_000 * RS;

    struct Rig {
        store: FakeStore,
        notes: NetNotes<FakeStore>,
    }

    fn rig_with(default_issuer: Option<&'static str>) -> Rig {
        let store = FakeStore::new();
        let notes = NetNotes::new(
            Arc::new(FakeDb),
            Arc::new(FakeSettings { default_issuer }),
            Arc::new(TestClock),
            store.clone(),
        );
        Rig { store, notes }
    }

    fn rig() -> Rig {
        rig_with(Some("9"))
    }

    fn ctx() -> WriteCtx {
        WriteCtx::new(Source::Wa, "919800000001")
    }

    fn fix(rate: i64) -> NetFix {
        NetFix {
            mcx: Money::from_paise(rate - 2000 * RS),
            prem: Money::from_paise(2000 * RS),
            rate: Money::from_paise(rate),
        }
    }

    /// Golden net: 2 members, short 0.2 kg (net_e4 -2000), fix Rs 1,53,000.
    fn req(rule: ShortSettleSign) -> NetSettle {
        NetSettle {
            net_id: NET,
            party: PartyId::new(5),
            net_e4: -2000,
            petis: 2,
            members: vec![
                NetMember {
                    trade: TradeId::new(11),
                    version: Version::new(3),
                },
                NetMember {
                    trade: TradeId::new(12),
                    version: Version::new(4),
                },
            ],
            fix: fix(FIX),
            sign_rule: rule,
            at: UtcTime::from_unix_micros(NOV_10),
        }
    }

    fn settle(rig: &Rig, r: &NetSettle) -> Result<NetSettled, NetNoteError> {
        let mut tx: Box<dyn Tx> = Box::new(FakeTx {
            state: rig.store.state.clone(),
        });
        run(rig.notes.settle(&mut tx, &ctx(), r))
    }

    fn extra(amount_p: i64) -> NetExtraNote {
        NetExtraNote {
            net_id: NET,
            party: PartyId::new(5),
            issuer: IssuerId::new(3),
            linked_inv_no: "INV/26-27/0083".to_owned(),
            net_extra_e4: 2000,
            fix_rate_p: FIX,
            amount_p,
            source: Source::Ui,
        }
    }

    fn issue_extra(rig: &Rig, r: &NetExtraNote) -> Result<NetNoteRecord, NetNoteError> {
        let mut tx: Box<dyn Tx> = Box::new(FakeTx {
            state: rig.store.state.clone(),
        });
        run(rig.notes.issue_net_extra(&mut tx, r))
    }

    fn after(s: &NetSettled, i: usize) -> String {
        s.events
            .get(i)
            .and_then(|e| e.after.clone())
            .unwrap_or_default()
    }

    const FULL_PATH: [&str; 9] = [
        "net_cas",
        "p_rem",
        "rates",
        "stamp",
        "linked_invoice",
        "series",
        "series_advance",
        "note",
        "note_number",
    ];

    // 1. Rs 400 golden: N = 8e12, D = 2e10; CN under client_pays, DN under deliverer_pays.
    #[test]
    fn net_settle_note_rs400_golden_amount() {
        let a = settle_amount(&[(KG, 150_000 * RS), (KG, 152_000 * RS)], FIX, 2000).unwrap();
        assert_eq!(a.n, 8_000_000_000_000);
        assert_eq!(a.w_e4, 2 * KG);
        assert_eq!(a.wr, 302_000_000_000);
        assert_eq!(a.rupees, 400);
        // D = w_e4 x 10^4 x 100 = 2e10.
        assert_eq!(i128::from(a.w_e4) * 1_000_000, 20_000_000_000);
    }

    #[test]
    fn net_settle_note_rs400_cn_client_pays_dn_deliverer_pays() {
        for (rule, kind, amount, dir) in [
            (
                ShortSettleSign::ClientPays,
                NoteKind::Cn,
                -400,
                NoteDirection::Payable,
            ),
            (
                ShortSettleSign::DelivererPays,
                NoteKind::Dn,
                400,
                NoteDirection::Receivable,
            ),
        ] {
            let rig = rig();
            let s = settle(&rig, &req(rule)).unwrap();
            let note = s.note.expect("a Rs 400 note");
            assert_eq!(note.kind, kind, "{rule:?}");
            assert_eq!(note.amount_rupee, amount, "{rule:?}");
            assert_eq!(note.direction, dir, "{rule:?}");
            assert_eq!(rig.store.st().notes.len(), 1);
        }
    }

    // 2. Half-up on the rupee boundary, single division, n = 1 own rate, property test.
    #[test]
    fn net_settle_note_half_up_boundary() {
        // One member of 1 kg, net short 1 (1e-4 kg): N = (fix - r) x 1e4, D = 1e10, D/2 = 5e9.
        let at = |diff: i64| settle_amount(&[(KG, 1_000_000)], 1_000_000 + diff, 1).unwrap();
        assert_eq!(at(500_000).rupees, 1, "|N| = D/2 exactly rounds up");
        assert_eq!(at(499_999).rupees, 0, "one paise less rounds down");
        assert_eq!(at(-500_000).rupees, 1, "half-up on |N|, sign from N");
        assert!(at(-500_000).n < 0);
        assert_eq!(at(1_500_000).rupees, 2, "1.5 rupees rounds up");
        assert_eq!(at(1_499_999).rupees, 1);
    }

    #[test]
    fn net_settle_note_single_member_uses_own_rate() {
        // 3 kg @ Rs 1,40,000, fix Rs 1,41,000, short 0.5 kg: Rs 1,000/kg x 0.5 = Rs 500.
        let a = settle_amount(&[(3 * KG, 140_000 * RS)], 141_000 * RS, 5000).unwrap();
        assert_eq!(a.wr, i128::from(3 * KG) * i128::from(140_000 * RS));
        assert_eq!(a.rupees, 500);
    }

    /// xorshift64*: a fixed-seed generator (no rand dev-dependency).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        fn range(&mut self, lo: i64, hi: i64) -> i64 {
            let span = u64::try_from(hi - lo + 1).unwrap();
            lo + i64::try_from(self.next() % span).unwrap()
        }
    }

    /// Reference: `N = Σ net_short × w_t × (fix − r_t)` as an exact 128-bit rational `N / D`,
    /// rounded half-up on |N| by quotient and remainder.
    fn reference(members: &[(i64, i64)], fix: i64, short: i64) -> (i128, i64) {
        let w: i128 = members.iter().map(|m| i128::from(m.0)).sum();
        let n: i128 = members
            .iter()
            .map(|&(w_t, r_t)| i128::from(short) * i128::from(w_t) * i128::from(fix - r_t))
            .sum();
        let d = w * 10_000 * 100;
        let (q, r) = (n.abs() / d, n.abs() % d);
        let rupees = if 2 * r >= d { q + 1 } else { q };
        (n, i64::try_from(rupees).unwrap())
    }

    #[test]
    fn net_settle_note_property_matches_rational_reference() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut unequal = 0;
        for case in 0..1_000 {
            let k = usize::try_from(rng.range(1, 128)).unwrap();
            let members: Vec<(i64, i64)> = (0..k)
                .map(|_| (rng.range(1, 2_000_000), rng.range(100_000, 30_000_000)))
                .collect();
            if members.iter().any(|m| m.0 != members[0].0) {
                unequal += 1;
            }
            let w: i64 = members.iter().map(|m| m.0).sum();
            let short = rng.range(1, w);
            let fix = rng.range(100_000, 30_000_000);
            let got = settle_amount(&members, fix, short).unwrap();
            let (n, rupees) = reference(&members, fix, short);
            assert_eq!(got.n, n, "case {case}");
            assert_eq!(
                got.rupees, rupees,
                "case {case}: {members:?} fix {fix} short {short}"
            );
            assert_eq!(got.w_e4, w);
        }
        assert!(unequal > 900, "most cases have unequal weights: {unequal}");
    }

    #[test]
    fn net_settle_note_overflow_is_alert_not_wrap() {
        let huge = [
            (i64::MAX, i64::MAX),
            (i64::MAX, i64::MAX),
            (i64::MAX, i64::MAX),
        ];
        let err = settle_amount(&huge, 1, 1).unwrap_err();
        assert!(err.alert(), "{err:?}");
        assert_eq!(err.code(), 9001);
        let err = settle_amount(&[(i64::MAX, 1), (1, 1)], 1, 1).unwrap_err();
        assert!(err.alert(), "w_e4 overflow: {err:?}");
        let err = settle_amount(&[(KG, 0)], i64::MAX, i64::MAX).unwrap_err();
        assert!(err.alert(), "N overflow: {err:?}");
    }

    // 3. d = 0: steps 2, 2b, 3, 4 (and the linked read), no series/note/number, K events.
    #[test]
    fn net_settle_note_zero_amount_no_note() {
        let rig = rig();
        rig.store.st().rates = vec![
            MemberRate {
                trade: TradeId::new(11),
                w_e4: KG,
                rate_p: Some(FIX),
            },
            MemberRate {
                trade: TradeId::new(12),
                w_e4: 3 * KG,
                rate_p: Some(FIX),
            },
        ];
        let s = settle(&rig, &req(ShortSettleSign::DelivererPays)).unwrap();
        assert_eq!(s.amount.n, 0);
        assert!(s.note.is_none());
        assert_eq!(s.events.len(), 2, "K events still returned");
        assert_eq!(
            rig.store.ops(),
            ["net_cas", "p_rem", "rates", "stamp", "linked_invoice"]
        );
        assert!(rig.store.st().series.is_empty());
    }

    #[test]
    fn net_settle_note_rounds_to_zero_rupees_no_note() {
        let rig = rig();
        // N != 0 but |N| < D/2: one paise of diff on 0.2 kg.
        rig.store.st().rates = vec![MemberRate {
            trade: TradeId::new(11),
            w_e4: KG,
            rate_p: Some(FIX - 1),
        }];
        let s = settle(&rig, &req(ShortSettleSign::DelivererPays)).unwrap();
        assert!(s.amount.n > 0);
        assert_eq!(s.amount.rupees, 0);
        assert!(s.note.is_none());
        assert!(!rig.store.ops().iter().any(|o| o == "series" || o == "note"));
    }

    // 4. Settle order and gates.
    #[test]
    fn net_settle_note_settle_order() {
        let rig = rig();
        settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap();
        assert_eq!(rig.store.ops(), FULL_PATH);
        assert_eq!(rig.store.st().commits, 0, "the caller commits");
        assert!(
            !rig.store.ops().iter().any(|o| o.contains("ask")),
            "step 7 ask CAS is the U2.63 caller's (seam split)"
        );
    }

    #[test]
    fn net_settle_note_net_cas_zero_rows_is_2030() {
        let rig = rig();
        rig.store.st().cas_rows = 0;
        let err = settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap_err();
        assert_eq!(err, NetNoteError::Refused);
        assert_eq!(err.code(), 2030);
        assert_eq!(rig.store.ops(), ["net_cas"], "0 further calls");
    }

    #[test]
    fn net_settle_note_p_rem_not_positive_is_500() {
        for p in [0, -1, -2000] {
            let rig = rig();
            rig.store.st().p_rem = Some(p);
            let err = settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap_err();
            assert!(err.alert(), "p_rem {p}: {err:?}");
            assert_eq!(err.code(), 9001);
            assert_eq!(err.http(), Some(500));
            assert_eq!(rig.store.ops(), ["net_cas", "p_rem"], "p_rem {p}");
            assert!(rig.store.st().stamps.is_empty());
        }
    }

    #[test]
    fn net_settle_note_member_without_rate_is_2031() {
        let rig = rig();
        rig.store.st().rates.push(MemberRate {
            trade: TradeId::new(13),
            w_e4: KG,
            rate_p: None,
        });
        let err = settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap_err();
        assert_eq!(err, NetNoteError::RateIncomplete);
        assert_eq!(err.code(), 2031);
        assert_eq!(rig.store.ops(), ["net_cas", "p_rem", "rates"]);
        assert!(rig.store.st().stamps.is_empty());
        assert!(rig.store.st().notes.is_empty());
    }

    // 5. p_rem replaces net_short_e4 everywhere; net_e4 keeps the original; snapshot keys.
    #[test]
    fn net_settle_note_p_rem_and_snapshot() {
        let rig = rig();
        // Original short 0.5 kg; 0.3 kg credited later, so p_rem = 0.2 kg < -net_e4.
        rig.store.st().p_rem = Some(2000);
        let mut r = req(ShortSettleSign::DelivererPays);
        r.net_e4 = -5000;
        let s = settle(&rig, &r).unwrap();
        assert_eq!(s.p_rem, 2000);
        assert_eq!(s.amount.rupees, 400, "amount on p_rem, not on -net_e4");
        let note = s.note.clone().unwrap();
        assert_eq!(note.qty.e4(), 2000);
        let snap = [
            "wr=302000000000",
            "w_e4=20000",
            "fix_p=15300000",
            "net_short_e4=2000",
            "net_e4=-5000",
            "sign_rule=deliverer_pays",
        ];
        for key in snap {
            assert!(
                note.reason.contains(key),
                "reason lacks {key}: {}",
                note.reason
            );
        }
        for i in 0..2 {
            let a = after(&s, i);
            for key in [
                "\"kind\":\"SHORT_PRICE_DIFF\"",
                "\"net_id\":77",
                "\"inv_no\":null",
                "\"petis_combined\":2",
                "\"net_e4\":-5000",
                "\"net_short_e4\":2000",
                "\"rate_paise\":15300000",
                "\"sign_rule\":\"deliverer_pays\"",
                "\"wr\":302000000000",
                "\"w_e4\":20000",
                "\"fix_p\":15300000",
            ] {
                assert!(a.contains(key), "event {i} after lacks {key}: {a}");
            }
        }
    }

    #[test]
    fn net_settle_note_events_one_per_member() {
        let rig = rig();
        rig.store.st().linked = Some(LinkedInvoice {
            invoice_no: "83".to_owned(),
            issuer: IssuerId::new(3),
        });
        let s = settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap();
        assert_eq!(s.events.len(), 2);
        for (e, (id, v)) in s.events.iter().zip([(11, 3), (12, 4)]) {
            assert_eq!(e.action, "extra_short_settlement");
            assert_eq!(e.object_type, "trade");
            assert_eq!(e.object_id, id.to_string());
            assert_eq!(e.version, Version::new(v));
            assert!(
                e.after
                    .as_deref()
                    .unwrap_or("")
                    .contains("\"inv_no\":\"83\"")
            );
        }
    }

    // 13/16. The landed CR-063 0218 guard: SHORT_PRICE_DIFF (with or without net_id) needs an integer
    // rate_paise > 0 and no invoice keys, on a trade id. No other key is required.
    #[test]
    fn net_settle_note_after_meets_0218_guard() {
        let sql = std::fs::read_to_string(
            manifest_dir().join("../../contracts/sql/0218_extra_short_settlement_q2_net.sql"),
        )
        .unwrap();
        assert!(sql.contains(
            "ELSIF k = 'SHORT_PRICE_DIFF' THEN\n        IF NOT rate_ok OR has_invoice THEN"
        ));
        for linked in [None, Some("83")] {
            let rig = rig();
            rig.store.st().linked = linked.map(|n| LinkedInvoice {
                invoice_no: n.to_owned(),
                issuer: IssuerId::new(3),
            });
            let s = settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap();
            for e in &s.events {
                assert_eq!(e.object_type, "trade");
                assert!(e.object_id.bytes().all(|b| b.is_ascii_digit()));
                let a = e.after.clone().unwrap();
                assert!(a.contains("\"kind\":\"SHORT_PRICE_DIFF\""), "{a}");
                assert!(a.contains(&format!("\"rate_paise\":{FIX},")), "{a}");
                assert!(
                    a.contains(&format!("\"net_id\":{NET},")),
                    "net_id number: {a}"
                );
                assert!(
                    !a.contains("invoice_id") && !a.contains("invoice_line_id"),
                    "{a}"
                );
            }
        }
    }

    // 6. The N1 stamp is one seam call with the net id; the module has no trade UPDATE.
    #[test]
    fn net_settle_note_stamp_through_seam() {
        let rig = rig();
        settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap();
        assert_eq!(rig.store.st().stamps, [NET]);
        let src =
            std::fs::read_to_string(manifest_dir().join("src/net_settle_note/mod.rs")).unwrap();
        assert!(!src.contains("UPDATE trade"), "the stamp SQL is CR-060's");
    }

    // 7. Net note fields.
    #[test]
    fn net_settle_note_net_short_fields_linked() {
        let rig = rig();
        rig.store.st().linked = Some(LinkedInvoice {
            invoice_no: "INV/83".to_owned(),
            issuer: IssuerId::new(3),
        });
        let s = settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap();
        let n = s.note.unwrap();
        assert_eq!(n.net_id, NET);
        assert_eq!(n.net_kind, NetNoteKind::NetShort);
        assert_eq!(n.net_kind.as_str(), "NET_SHORT");
        assert_eq!(n.status, NoteStatus::Issued);
        assert_eq!(n.settlement_id, None);
        assert_eq!(n.booking_serial, None);
        assert_eq!(n.booked_mcx, None);
        assert_eq!(n.diff_per_kg, None);
        assert_eq!(n.linked_inv_no.as_deref(), Some("INV/83"));
        assert_eq!(n.issuer, IssuerId::new(3));
        assert_eq!(n.party, PartyId::new(5));
        assert_eq!(n.sqoff_mcx, Money::from_paise(FIX));
        assert_eq!(n.source, Source::Wa);
        assert_eq!(n.note_number, "CN/26-27/1");
        assert_eq!(rig.store.st().series, [(IssuerId::new(3), NoteKind::Cn)]);
    }

    #[test]
    fn net_settle_note_net_short_unlinked_uses_default_issuer() {
        let rig = rig_with(Some("\"9\""));
        let s = settle(&rig, &req(ShortSettleSign::DelivererPays)).unwrap();
        let n = s.note.unwrap();
        assert_eq!(n.linked_inv_no, None);
        assert_eq!(n.issuer, IssuerId::new(9));
        assert_eq!(rig.store.st().series, [(IssuerId::new(9), NoteKind::Dn)]);
    }

    #[test]
    fn net_settle_note_unlinked_without_default_issuer_is_validation() {
        let rig = rig_with(None);
        let err = settle(&rig, &req(ShortSettleSign::DelivererPays)).unwrap_err();
        assert_eq!(err.code(), ErrorCode::Validation.num(), "{err:?}");
        assert!(rig.store.st().series.is_empty());
    }

    #[test]
    fn net_settle_note_net_extra_always_dn() {
        // R-5: NET_EXTRA takes no sign rule at all; it is a DN with a positive amount.
        let rig = rig();
        let n = issue_extra(&rig, &extra(30_600_000)).unwrap();
        assert_eq!(n.kind, NoteKind::Dn);
        assert_eq!(n.direction, NoteDirection::Receivable);
        assert_eq!(n.amount_rupee, 306_000);
        assert_eq!(n.round_off, Some(Money::from_paise(0)));
        assert_eq!(n.net_kind, NetNoteKind::NetExtra);
        assert_eq!(n.net_kind.as_str(), "NET_EXTRA");
        assert_eq!(n.net_id, NET);
        assert_eq!(n.status, NoteStatus::Issued);
        assert_eq!(n.settlement_id, None);
        assert_eq!(n.linked_inv_no.as_deref(), Some("INV/26-27/0083"));
        assert_eq!(n.qty.e4(), 2000);
        assert_eq!(n.issuer, IssuerId::new(3));
        assert_eq!(
            rig.store.ops(),
            ["series", "series_advance", "note", "note_number"]
        );
        assert_eq!(rig.store.st().series, [(IssuerId::new(3), NoteKind::Dn)]);
    }

    #[test]
    fn net_settle_note_net_extra_fr45_rounding() {
        let rig = rig();
        let n = issue_extra(&rig, &extra(150)).unwrap();
        assert_eq!(n.amount_rupee, 2, "Rs 1.50 rounds half-up to Rs 2");
        assert_eq!(n.round_off, Some(Money::from_paise(50)));
        let n = issue_extra(&rig, &extra(149)).unwrap();
        assert_eq!(n.amount_rupee, 1);
        assert_eq!(n.round_off, Some(Money::from_paise(-49)));
    }

    #[test]
    fn net_settle_note_net_extra_rs0_is_500() {
        for p in [49, 0, -100] {
            let rig = rig();
            let err = issue_extra(&rig, &extra(p)).unwrap_err();
            assert!(err.alert(), "amount_p {p}: {err:?}");
            assert!(rig.store.ops().is_empty(), "no statement for amount_p {p}");
        }
    }

    // 8. Settle lock order: fence, members, settle path, claim DONE and head.
    fn lock_steps(ops: &[String], members: &[i64]) -> Vec<LockStep> {
        let mut steps = vec![LockStep::new("msg_claim", 1, LockKind::ForUpdate)];
        steps.extend(
            members
                .iter()
                .map(|id| LockStep::new("trade", *id, LockKind::ForUpdate)),
        );
        for op in ops {
            match op.as_str() {
                "net_cas" => steps.push(LockStep::new("delivery_net", NET, LockKind::Update)),
                "stamp" => steps.extend(
                    members
                        .iter()
                        .map(|id| LockStep::new("trade", *id, LockKind::Update)),
                ),
                "series" => steps.push(LockStep::new("series", 300, LockKind::ForUpdate)),
                "note" => steps.push(LockStep::new("note", 500, LockKind::Insert)),
                "note_number" => steps.push(LockStep::new("note_number", 600, LockKind::Insert)),
                _ => {}
            }
        }
        steps.push(LockStep::new("ask", 700, LockKind::Update));
        steps.push(LockStep::new("msg_claim", 1, LockKind::Update));
        steps.push(LockStep::new("ledger_head", 1, LockKind::ForUpdate));
        steps
    }

    #[test]
    fn net_settle_note_lock_order() {
        let rig = rig();
        settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap();
        let steps = lock_steps(&rig.store.ops(), &[11, 12]);
        assert_eq!(check_lock_order(&steps), Ok(()));

        let mut broken = steps.clone();
        let series = broken.iter().position(|s| s.table == "series").unwrap();
        let s = broken.remove(series);
        let net = broken
            .iter()
            .position(|s| s.table == "delivery_net")
            .unwrap();
        broken.insert(net, s);
        assert!(
            check_lock_order(&broken).is_err(),
            "series before delivery_net"
        );
    }

    // 16. Error map.
    #[test]
    fn net_settle_note_error_map() {
        for index in ["ux_note_net_issued", "ux_event_net", "ux_inv_line_net"] {
            let e = map_error(Error::new(
                ErrorCode::Internal,
                format!("db: duplicate key value violates unique constraint \"{index}\""),
            ));
            assert!(e.alert(), "{index}");
            assert_eq!(e.code(), 9001, "{index}");
            assert_eq!(e.http(), Some(500), "{index}");
        }
        let e = map_error(Error::new(
            ErrorCode::Internal,
            "db: toolaah:invoice_issued",
        ));
        assert_eq!(e, NetNoteError::InvoiceIssued);
        assert_eq!(e.code(), 2024);
        assert_eq!(e.http(), Some(409));
        let busy = Error::new(ErrorCode::Busy, "lock timeout");
        assert_eq!(map_error(busy.clone()), NetNoteError::Port(busy));
    }

    #[test]
    fn net_settle_note_insert_23505_is_alert() {
        let rig = rig();
        rig.store.st().insert_err = Some("db: unique constraint \"ux_note_net_issued\"".to_owned());
        let err = settle(&rig, &req(ShortSettleSign::ClientPays)).unwrap_err();
        assert!(err.alert(), "{err:?}");
    }
}
