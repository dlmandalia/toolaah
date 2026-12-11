//! U2.57 M38 short-settle note tests (FR-159, FR-127): the `short_settle_sign` rule, the CN/DN table,
//! the amount, and the issue entry point over a fake `NoteStore` that counts every call.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_notes::note::{LockedNote, NoteRecord, NoteStore, Notes, NumberRef, SeriesRow};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Mono, NoteFilter, NoteId, NoteKind, Setting, Settings,
    Side, Source, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{IssuerId, Money, PartyId, Qty, TradeId, Version};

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

#[derive(Default)]
struct State {
    /// Every NoteService store call, in order.
    ops: Vec<String>,
    /// Notes passed to `note_insert`.
    notes: Vec<NoteRecord>,
    next_no: i32,
    commits: u32,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Default)]
struct FakeStore {
    state: Arc<Mutex<State>>,
}

impl FakeStore {
    fn ops(&self) -> Vec<String> {
        lock(&self.state).ops.clone()
    }

    fn notes(&self) -> Vec<NoteRecord> {
        lock(&self.state).notes.clone()
    }

    fn commits(&self) -> u32 {
        lock(&self.state).commits
    }

    fn push(&self, op: &str) {
        lock(&self.state).ops.push(op.to_owned());
    }
}

fn unused() -> Error {
    Error::new(ErrorCode::Internal, "not used by issue")
}

impl NoteStore for FakeStore {
    async fn invoice_issuer(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<Option<IssuerId>, Error> {
        self.push("invoice_issuer");
        Ok(Some(IssuerId::new(7)))
    }

    async fn series_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _issuer: IssuerId,
        _kind: NoteKind,
        _fy: &str,
        seed_next: i32,
    ) -> Result<SeriesRow, Error> {
        self.push("series_lock");
        let mut st = lock(&self.state);
        if st.next_no == 0 {
            st.next_no = seed_next;
        }
        Ok(SeriesRow {
            id: 1,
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
        lock(&self.state).next_no = n + 1;
        Ok(())
    }

    async fn note_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        record: &NoteRecord,
    ) -> Result<NoteId, Error> {
        self.push("note_insert");
        let mut st = lock(&self.state);
        let id = NoteId::new(i64::try_from(st.notes.len()).unwrap_or(0) + 100);
        let mut row = record.clone();
        row.note.id = id;
        st.notes.push(row);
        Ok(id)
    }

    async fn number_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _number: NumberRef,
        _note: NoteId,
    ) -> Result<(), Error> {
        self.push("number_insert");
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

/// Counts `commit`; the entry point must never call it.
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
            "the entry point must not open a tx",
        ))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// No settings: default number format, series starts at 1.
struct NoSettings;

#[async_trait]
impl Settings for NoSettings {
    fn get(&self, _key: &str) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::NotFound, "no such setting"))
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

// ---------------------------------------------------------------- rig

struct Rig {
    store: FakeStore,
    notes: Notes<FakeStore>,
}

fn new_rig() -> Rig {
    let store = FakeStore::default();
    let notes = Notes::new(
        Arc::new(FakeDb),
        Arc::new(NoSettings),
        Arc::new(TestClock),
        store.clone(),
    );
    Rig { store, notes }
}

impl Rig {
    fn tx(&self) -> Box<dyn Tx> {
        Box::new(FakeTx {
            state: self.store.state.clone(),
        })
    }
}

mod short_settle_note {
    use super::*;
    use std::cmp::Ordering;
    use toolaah_notes::short_settle_note::{
        ShortSettle, ShortSettleOutcome, ShortSettleSign, direction, issue, note_kind, short_amount,
    };
    use toolaah_ports::NoteDirection;

    const KG: Qty = Qty::from_e4(10_000);

    /// 2 kg short, booked Rs 5,000/kg; `day_rate` per the 1 kg basis.
    fn input(rule: ShortSettleSign, side: Side, day_rate: i64) -> ShortSettle {
        ShortSettle {
            stamped: true,
            pending: Qty::from_e4(20_000),
            sign_rule: rule,
            side,
            day_rate: Money::from_paise(day_rate),
            booked_rate: Money::from_paise(500_000),
            rate_basis: KG,
            trade: TradeId::new(9),
            party: PartyId::new(11),
            booking_serial: 42,
            source: Source::Ui,
        }
    }

    fn issue_one(rig: &Rig, s: &ShortSettle) -> Result<ShortSettleOutcome, Error> {
        let mut tx = rig.tx();
        run(issue(&rig.notes, &mut tx, s))
    }

    const TABLE: [(ShortSettleSign, Side, NoteKind); 4] = [
        (ShortSettleSign::DelivererPays, Side::Buy, NoteKind::Cn),
        (ShortSettleSign::DelivererPays, Side::Sell, NoteKind::Dn),
        (ShortSettleSign::ClientPays, Side::Buy, NoteKind::Dn),
        (ShortSettleSign::ClientPays, Side::Sell, NoteKind::Cn),
    ];

    fn flip(k: NoteKind) -> NoteKind {
        match k {
            NoteKind::Cn => NoteKind::Dn,
            NoteKind::Dn => NoteKind::Cn,
        }
    }

    fn want_direction(k: NoteKind) -> NoteDirection {
        match k {
            NoteKind::Cn => NoteDirection::Payable,
            NoteKind::Dn => NoteDirection::Receivable,
        }
    }

    // 1. rule x side goldens, d > 0.
    #[test]
    fn short_settle_note_goldens_d_positive() {
        assert_eq!(
            note_kind(ShortSettleSign::DelivererPays, Side::Buy, Ordering::Greater).unwrap(),
            Some(NoteKind::Cn)
        );
        assert_eq!(
            note_kind(
                ShortSettleSign::DelivererPays,
                Side::Sell,
                Ordering::Greater
            )
            .unwrap(),
            Some(NoteKind::Dn)
        );
        assert_eq!(
            note_kind(ShortSettleSign::ClientPays, Side::Buy, Ordering::Greater).unwrap(),
            Some(NoteKind::Dn)
        );
        assert_eq!(
            note_kind(ShortSettleSign::ClientPays, Side::Sell, Ordering::Greater).unwrap(),
            Some(NoteKind::Cn)
        );
        assert_eq!(direction(NoteKind::Cn), NoteDirection::Payable);
        assert_eq!(direction(NoteKind::Dn), NoteDirection::Receivable);
        for (rule, side, kind) in TABLE {
            let rig = new_rig();
            // day Rs 5,200 vs booked Rs 5,000: d = +Rs 400.
            let out = issue_one(&rig, &input(rule, side, 520_000)).unwrap();
            let ShortSettleOutcome::Issued {
                kind: got, note, ..
            } = out
            else {
                panic!("{rule:?} {side:?}: {out:?}");
            };
            assert_eq!(got, kind, "{rule:?} {side:?}");
            assert_eq!(note.note.kind, kind, "{rule:?} {side:?}");
            assert_eq!(
                note.note.direction,
                want_direction(kind),
                "{rule:?} {side:?}"
            );
        }
    }

    // 2. d < 0 flips CN and DN.
    #[test]
    fn short_settle_note_d_negative_flips() {
        for (rule, side, kind) in TABLE {
            assert_eq!(
                note_kind(rule, side, Ordering::Less).unwrap(),
                Some(flip(kind))
            );
            let rig = new_rig();
            // day Rs 4,800 vs booked Rs 5,000: d = -Rs 400.
            let out = issue_one(&rig, &input(rule, side, 480_000)).unwrap();
            let ShortSettleOutcome::Issued {
                kind: got,
                amount,
                note,
                ..
            } = out
            else {
                panic!("{rule:?} {side:?}: {out:?}");
            };
            assert_eq!(got, flip(kind), "{rule:?} {side:?}");
            assert_eq!(amount, Money::from_paise(40_000));
            assert_eq!(note.note.kind, flip(kind));
            assert_eq!(note.note.direction, want_direction(flip(kind)));
            assert_eq!(note.note.diff_per_kg, Money::from_paise(-20_000));
        }
    }

    // 3. d = 0: ZeroDiff, NoteService never called.
    #[test]
    fn short_settle_note_zero_diff_no_note() {
        for (rule, side, _) in TABLE {
            assert_eq!(note_kind(rule, side, Ordering::Equal).unwrap(), None);
            let rig = new_rig();
            let out = issue_one(&rig, &input(rule, side, 500_000)).unwrap();
            assert_eq!(out, ShortSettleOutcome::ZeroDiff { sign_rule: rule });
            assert_eq!(rig.store.ops().len(), 0, "{:?}", rig.store.ops());
        }
        // A diff that rounds to Rs 0 (2 kg x 24 paise = 48 paise) is ZeroDiff too.
        let rig = new_rig();
        let out = issue_one(
            &rig,
            &input(ShortSettleSign::DelivererPays, Side::Buy, 500_024),
        )
        .unwrap();
        assert_eq!(
            out,
            ShortSettleOutcome::ZeroDiff {
                sign_rule: ShortSettleSign::DelivererPays
            }
        );
        assert_eq!(rig.store.ops().len(), 0, "{:?}", rig.store.ops());
    }

    // 4. Rs 400 golden: 2 kg short, basis 1 kg, day - booked = Rs 200/kg.
    #[test]
    fn short_settle_note_rs_400_golden() {
        let calc = short_amount(
            Qty::from_e4(20_000),
            Money::from_paise(520_000),
            Money::from_paise(500_000),
            KG,
        )
        .unwrap();
        assert_eq!(calc, Money::from_paise(40_000));

        let rig = new_rig();
        let out = issue_one(
            &rig,
            &input(ShortSettleSign::DelivererPays, Side::Sell, 520_000),
        )
        .unwrap();
        let ShortSettleOutcome::Issued {
            kind, amount, note, ..
        } = out
        else {
            panic!("{out:?}");
        };
        assert_eq!(kind, NoteKind::Dn);
        assert_eq!(amount, Money::from_paise(40_000));
        assert_eq!(note.note.amount_rupee, 400);
        assert_eq!(note.note.booked_mcx, Money::from_paise(500_000));
        assert_eq!(note.note.sqoff_mcx, Money::from_paise(520_000));
        assert_eq!(note.note.diff_per_kg, Money::from_paise(20_000));
        assert_eq!(note.note.settlement_id, None);
        assert_eq!(note.note.status, toolaah_ports::NoteStatus::Issued);
        assert_eq!(note.note.party, PartyId::new(11));
        assert_eq!(note.note.booking_serial, 42);
        assert_eq!(note.note.source, Source::Ui);
        assert_eq!(note.note.note_number.as_deref(), Some("DN/26-27/1"));
        assert_eq!(note.note.id, NoteId::new(100));

        // A CN keeps U2.26's signed row: negative amount_rupee, absolute outcome amount.
        let rig = new_rig();
        let out = issue_one(
            &rig,
            &input(ShortSettleSign::DelivererPays, Side::Buy, 520_000),
        )
        .unwrap();
        let ShortSettleOutcome::Issued {
            kind, amount, note, ..
        } = out
        else {
            panic!("{out:?}");
        };
        assert_eq!(kind, NoteKind::Cn);
        assert_eq!(amount, Money::from_paise(40_000));
        assert_eq!(note.note.amount_rupee, -400);
    }

    // 5. Half-up at the boundary: x.50 away from zero, x.49 down, both signs.
    #[test]
    fn short_settle_note_half_up_boundary() {
        let booked = Money::from_paise(500_000);
        // (day rate, signed d, |d|, note amount_rupee); ClientPays + BUY: d > 0 is DN, d < 0 is CN.
        let cases = [
            (500_000 + 12_350, 12_400, 12_400, 124),
            (500_000 + 12_349, 12_300, 12_300, 123),
            (500_000 - 12_350, -12_400, 12_400, -124),
            (500_000 - 12_349, -12_300, 12_300, -123),
        ];
        for (day, signed, want, rupee) in cases {
            // 1 kg short at basis 1 kg: amount = day - booked.
            let got = short_amount(KG, Money::from_paise(day), booked, KG).unwrap();
            assert_eq!(got, Money::from_paise(signed), "day {day}");

            let rig = new_rig();
            let mut s = input(ShortSettleSign::ClientPays, Side::Buy, day);
            s.pending = KG;
            let out = issue_one(&rig, &s).unwrap();
            let ShortSettleOutcome::Issued { amount, note, .. } = out else {
                panic!("{out:?}");
            };
            assert_eq!(amount, Money::from_paise(want), "day {day}");
            assert_eq!(note.note.amount_rupee, rupee, "day {day}");
        }
        // Sub-paise on a 3 kg basis, 1 kg short: Rs 148.49 / 3 = 4949.67 paise -> Rs 49;
        // Rs 148.50 / 3 = 4950 paise -> Rs 50.
        for (diff, want, rupee) in [(14_849, 4_900, 49), (14_850, 5_000, 50)] {
            let basis = Qty::from_e4(30_000);
            let got = short_amount(KG, Money::from_paise(diff), Money::from_paise(0), basis);
            assert_eq!(got.unwrap(), Money::from_paise(want), "diff {diff}");

            let rig = new_rig();
            let mut s = input(ShortSettleSign::DelivererPays, Side::Sell, 500_000 + diff);
            s.pending = KG;
            s.rate_basis = basis;
            let out = issue_one(&rig, &s).unwrap();
            let ShortSettleOutcome::Issued { amount, note, .. } = out else {
                panic!("{out:?}");
            };
            assert_eq!(amount, Money::from_paise(want), "diff {diff}");
            assert_eq!(note.note.amount_rupee, rupee, "diff {diff}");
        }
        // Overflow is an error, never a wrap.
        assert!(
            short_amount(
                Qty::from_e4(i64::MAX),
                Money::from_paise(i64::MAX),
                Money::from_paise(i64::MIN),
                KG,
            )
            .is_err()
        );
    }

    // 6. A false stamp: NotStamped, NoteService never called.
    #[test]
    fn short_settle_note_not_stamped() {
        let rig = new_rig();
        let mut s = input(ShortSettleSign::DelivererPays, Side::Buy, 520_000);
        s.stamped = false;
        let out = issue_one(&rig, &s).unwrap();
        assert_eq!(out, ShortSettleOutcome::NotStamped);
        assert_eq!(rig.store.ops().len(), 0, "{:?}", rig.store.ops());
    }

    // 7. Note qty is the stamp `pending`.
    #[test]
    fn short_settle_note_qty_is_stamp_pending() {
        let rig = new_rig();
        let mut s = input(ShortSettleSign::DelivererPays, Side::Buy, 520_000);
        s.pending = Qty::from_e4(12_345);
        issue_one(&rig, &s).unwrap();
        let notes = rig.store.notes();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].note.qty, Qty::from_e4(12_345));
    }

    // 8. Strict parser.
    #[test]
    fn short_settle_note_parser_strict() {
        assert_eq!(
            ShortSettleSign::parse("deliverer_pays").unwrap(),
            ShortSettleSign::DelivererPays
        );
        assert_eq!(
            ShortSettleSign::parse("client_pays").unwrap(),
            ShortSettleSign::ClientPays
        );
        for rule in [ShortSettleSign::DelivererPays, ShortSettleSign::ClientPays] {
            assert_eq!(ShortSettleSign::parse(rule.as_str()).unwrap(), rule);
        }
        for bad in ["Deliverer_Pays", " deliverer_pays", "", "payer"] {
            let e = ShortSettleSign::parse(bad).unwrap_err();
            assert_eq!(e.code, ErrorCode::Validation, "{bad:?}");
            assert!(
                e.fields.iter().any(|f| f.path == "short_settle_sign"),
                "{bad:?}: {e:?}"
            );
        }
    }

    // 9. Default rule.
    #[test]
    fn short_settle_note_default_is_deliverer_pays() {
        assert_eq!(ShortSettleSign::default(), ShortSettleSign::DelivererPays);
    }

    // 10. The rule on the note's reason and in the outcome is the one passed in.
    #[test]
    fn short_settle_note_sign_rule_snapshot() {
        for rule in [ShortSettleSign::DelivererPays, ShortSettleSign::ClientPays] {
            let rig = new_rig();
            let out = issue_one(&rig, &input(rule, Side::Buy, 520_000)).unwrap();
            let ShortSettleOutcome::Issued {
                sign_rule, note, ..
            } = out
            else {
                panic!("{out:?}");
            };
            assert_eq!(sign_rule, rule);
            let reason = note.note.reason.clone().unwrap();
            assert_eq!(
                reason,
                format!("FR-159 short settle; sign_rule={}", rule.as_str())
            );
            assert_eq!(rig.store.notes()[0].note.reason, Some(reason));
        }
        let rig = new_rig();
        let out = issue_one(
            &rig,
            &input(ShortSettleSign::ClientPays, Side::Buy, 520_000),
        )
        .unwrap();
        let ShortSettleOutcome::Issued { note, .. } = out else {
            panic!("{out:?}");
        };
        assert!(note.note.reason.unwrap().contains("sign_rule=client_pays"));
        let rig = new_rig();
        let out = issue_one(
            &rig,
            &input(ShortSettleSign::DelivererPays, Side::Buy, 520_000),
        )
        .unwrap();
        let ShortSettleOutcome::Issued { note, .. } = out else {
            panic!("{out:?}");
        };
        assert!(
            note.note
                .reason
                .unwrap()
                .contains("sign_rule=deliverer_pays")
        );
    }

    // 11. The entry point never commits (nor opens a tx: FakeDb::tx errors).
    #[test]
    fn short_settle_note_never_commits() {
        let rig = new_rig();
        let out = issue_one(
            &rig,
            &input(ShortSettleSign::DelivererPays, Side::Buy, 520_000),
        )
        .unwrap();
        assert!(matches!(out, ShortSettleOutcome::Issued { .. }));
        assert_eq!(
            rig.store.ops(),
            [
                "invoice_issuer",
                "series_lock",
                "series_advance",
                "note_insert",
                "number_insert"
            ]
        );
        assert_eq!(rig.store.commits(), 0);
    }
}
