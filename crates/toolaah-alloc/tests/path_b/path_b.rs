//! Path B against `toolaah-ports` mocks and the in-memory store (AT-FR-112-a, AT-FR-113-a, AT-FR-114-a).

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use toolaah_alloc::path_b::{LiveAlloc, OpenTrade, PathBService, StockBar};
use toolaah_ports::{
    AllocService, AllotExtract, AllotLine, AllotRun, Commodity, Error, ErrorCode, IngestErr,
    IstDate, MockAliasMatcher, MockDb, MockIngest, MockLedger, MockUnits, NewEvent, Plan, PlanLine,
    Source, UtcTime, WriteCtx,
};
use toolaah_types::{BarId, CommodityId, EventSeq, PartyId, Qty, TradeId, Version};

use crate::fakes::{FakeStore, TestClock, lock};

const GOLD: CommodityId = CommodityId::new(1);
const TOL: i64 = 5_000;
const USHA: PartyId = PartyId::new(11);
const RAMESH: PartyId = PartyId::new(12);
const MOHAN: PartyId = PartyId::new(13);
const NOW: UtcTime = UtcTime::from_unix_micros(1_795_000_000_000_000);

fn day(d: u8) -> IstDate {
    IstDate {
        year: 2026,
        month: 11,
        day: d,
    }
}

fn bar(id: i64, weight: i64) -> StockBar {
    StockBar {
        id: BarId::new(id),
        commodity_id: GOLD,
        weight: Qty::from_e4(weight),
        live: None,
    }
}

fn trade(id: i64, d: u8, serial: i32, qty: Option<u32>, allocated: u32) -> OpenTrade {
    OpenTrade {
        id: TradeId::new(id),
        trade_day: day(d),
        serial,
        qty_packages: qty,
        allocated_peti: allocated,
    }
}

fn line(party: &str, bar_no: &str, weight: i64) -> AllotLine {
    AllotLine::new(party, bar_no, Qty::from_e4(weight))
}

fn ctx() -> WriteCtx {
    let mut c = WriteCtx::new(Source::Wa, "919800000001");
    c.msg_id = Some("wamid.PATHB1".to_owned());
    c
}

/// Mocks plus the store; each test sets expectations, then calls `run`.
struct Rig {
    ingest: MockIngest,
    alias: MockAliasMatcher,
    units: MockUnits,
    db: MockDb,
    ledger: MockLedger,
    store: FakeStore,
    events: Arc<Mutex<Vec<NewEvent>>>,
}

impl Rig {
    fn new() -> Rig {
        let mut alias = MockAliasMatcher::new();
        alias.expect_match_alias().returning(|t| match t {
            "Usha" => Ok(Some(USHA)),
            "Ramesh" => Ok(Some(RAMESH)),
            "Mohan" => Ok(Some(MOHAN)),
            "Two" => Err(Error::new(ErrorCode::Ambiguous, "2 parties")),
            "Boom" => Err(Error::new(ErrorCode::Internal, "alias index down")),
            _ => Ok(None),
        });
        let mut units = MockUnits::new();
        units.expect_commodity().returning(|id| {
            Ok(Commodity::new(
                id,
                "GOLD",
                "Gold",
                "g",
                Qty::from_e4(TOL),
                true,
                Version::INITIAL,
            ))
        });
        Rig {
            ingest: MockIngest::new(),
            alias,
            units,
            db: MockDb::new(),
            ledger: MockLedger::new(),
            store: FakeStore::default(),
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn sheet(&mut self, lines: Vec<AllotLine>) {
        let mut x = AllotExtract::default();
        x.allocations = lines;
        self.ingest
            .expect_allot_extract()
            .return_once(move |_| Ok(x));
    }

    /// Expects no transaction and no event.
    fn no_writes(&mut self) {
        self.db.expect_tx().never();
        self.ledger.expect_append().never();
    }

    /// Expects one transaction and `n` events, recorded in `events`.
    fn writes(&mut self, n: usize, commit_err: Option<Error>) {
        let tx = self.store.tx(commit_err);
        self.db.expect_tx().times(1).return_once(move || Ok(tx));
        let events = self.events.clone();
        let state = self.store.state.clone();
        self.ledger
            .expect_append()
            .times(n)
            .returning(move |_tx, ev| {
                // Lock order: allocation rows are written before any ledger event.
                assert!(!lock(&state).staged.is_empty());
                let mut evs = events.lock().unwrap_or_else(PoisonError::into_inner);
                evs.push(ev);
                Ok(EventSeq::new(i64::try_from(evs.len()).unwrap_or(0)))
            });
    }

    fn service(
        self,
    ) -> (
        PathBService<FakeStore>,
        FakeStore,
        Arc<Mutex<Vec<NewEvent>>>,
    ) {
        let store = self.store.clone();
        let svc = PathBService::new(
            Arc::new(self.ingest),
            Arc::new(self.alias),
            Arc::new(self.units),
            Arc::new(self.db),
            Arc::new(self.ledger),
            Arc::new(TestClock { now: NOW }),
            self.store,
        );
        (svc, store, self.events)
    }

    async fn run(self, xlsx: Vec<u8>) -> (Result<Plan, Error>, FakeStore, Vec<NewEvent>) {
        let (svc, store, events) = self.service();
        let out = svc.path_b(&ctx(), xlsx).await;
        let evs = events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        (out, store, evs)
    }
}

fn fields(e: &Error) -> Vec<(String, String)> {
    e.fields
        .iter()
        .map(|f| (f.path.to_string(), f.rule.to_string()))
        .collect()
}

fn has(fs: &[(String, String)], path: &str, rule: &str) -> bool {
    fs.iter().any(|(p, r)| p == path && r.contains(rule))
}

fn validation(out: Result<Plan, Error>) -> Vec<(String, String)> {
    match out {
        Err(e) if e.code == ErrorCode::Validation => fields(&e),
        other => panic!("want VALIDATION, got {other:?}"),
    }
}

fn assert_no_writes(store: &FakeStore) {
    assert!(store.saved().is_empty(), "saved rows: {:?}", store.saved());
    assert_eq!(store.commits(), 0);
}

#[tokio::test]
async fn at_fr_112_a() {
    let mut rig = Rig::new();
    let s = &rig.store;
    s.add_bar("B001", bar(1, 1_000_000));
    s.add_bar("B002", bar(2, 1_000_000));
    s.add_bar("B777", bar(77, 1_000_000));
    s.add_bar("B777", bar(78, 1_000_000));
    let mut taken = bar(3, 1_000_000);
    taken.live = Some(LiveAlloc {
        trade_id: TradeId::new(900),
        holder: "Kiran".to_owned(),
    });
    s.add_bar("B003", taken);
    s.add_bar("B004", bar(4, 1_000_000));
    s.add_bar("B005", bar(5, 1_000_000));
    s.add_bar("B006", bar(6, 1_000_000));
    s.add_bar("B007", bar(7, 1_000_000));
    s.add_bar("B008", bar(8, 1_000_000));
    s.add_trade(USHA, GOLD, trade(101, 20, 1, Some(5), 0));
    s.add_trade(MOHAN, GOLD, trade(301, 20, 1, Some(1), 1));
    let long_bar = "X".repeat(65);
    rig.sheet(vec![
        // 0: good, weight off by exactly the tolerance.
        line("Usha", "B001", 1_000_000 + TOL),
        // 1: blank party (6a).
        line("   ", "B002", 1_000_000),
        // 2: over-long bar number (6a).
        line("Usha", &long_bar, 1_000_000),
        // 3: bar listed twice (6b).
        line("Usha", "B001", 1_000_000),
        // 4: not in stock (6c).
        line("Usha", "B404", 1_000_000),
        // 5: ambiguous bar number (6c).
        line("Usha", "B777", 1_000_000),
        // 6: already allotted (6d).
        line("Usha", "B003", 1_000_000),
        // 7: off by tolerance + 1 (6e).
        line("Usha", "B004", 1_000_000 - TOL - 1),
        // 8: unknown party (6f).
        line("Nobody", "B005", 1_000_000),
        // 9: ambiguous party (6f).
        line("Two", "B006", 1_000_000),
        // 10: no open trade (6g).
        line("Ramesh", "B007", 1_000_000),
        // 11: peti count exceeded (6g).
        line("Mohan", "B008", 1_000_000),
    ]);
    rig.no_writes();
    let (out, store, _) = rig.run(vec![1]).await;
    let fs = validation(out);

    assert!(has(&fs, "allocations[1].party", "party is blank"), "{fs:?}");
    assert!(
        has(&fs, "allocations[2].bar_no", "longer than 64 bytes"),
        "{fs:?}"
    );
    assert!(!fs.iter().any(|(_, r)| r.contains(&long_bar)));
    assert!(
        has(&fs, "allocations[3].bar_no", "bar B001: listed twice"),
        "{fs:?}"
    );
    assert!(
        has(&fs, "allocations[4].bar_no", "bar B404: not in stock"),
        "{fs:?}"
    );
    assert!(
        has(
            &fs,
            "allocations[5].bar_no",
            "bar B777: bar number matches 2 bars"
        ),
        "{fs:?}"
    );
    assert!(
        has(
            &fs,
            "allocations[6].bar_no",
            "bar B003: already given to Kiran"
        ),
        "{fs:?}"
    );
    assert!(
        has(&fs, "allocations[7].weight", "bar B004: weight"),
        "{fs:?}"
    );
    assert!(
        has(&fs, "allocations[8].party", "bar B005: unknown party"),
        "{fs:?}"
    );
    assert!(
        has(
            &fs,
            "allocations[9].party",
            "bar B006: party Two matches more than one"
        ),
        "{fs:?}"
    );
    assert!(
        has(&fs, "allocations[10].party", "bar B007: no open trade"),
        "{fs:?}"
    );
    assert!(
        has(
            &fs,
            "allocations[11].party",
            "bar B008: peti count exceeded"
        ),
        "{fs:?}"
    );
    // One error per failing line, in line order, none for the good line.
    assert_eq!(fs.len(), 11, "{fs:?}");
    assert!(!fs.iter().any(|(p, _)| p.starts_with("allocations[0]")));
    let order: Vec<&str> = fs.iter().map(|(p, _)| p.as_str()).collect();
    let mut sorted = order.clone();
    sorted.sort_by_key(|p| {
        p.trim_start_matches("allocations[")
            .split(']')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
    });
    assert_eq!(order, sorted);
    assert_no_writes(&store);
}

#[tokio::test]
async fn at_fr_113_a() {
    let mut rig = Rig::new();
    rig.store.add_bar("B001", bar(1, 1_000_000));
    rig.store.add_bar("B002", bar(2, 1_000_000));
    let mut taken = bar(3, 1_000_000);
    taken.live = Some(LiveAlloc {
        trade_id: TradeId::new(900),
        holder: "Usha".to_owned(),
    });
    rig.store.add_bar("004671", taken);
    rig.store
        .add_trade(RAMESH, GOLD, trade(201, 20, 1, Some(10), 0));
    rig.sheet(vec![
        line("Ramesh", "B001", 1_000_000),
        line("Ramesh", "004671", 1_000_000),
        line("Ramesh", "B002", 1_000_000),
    ]);
    rig.no_writes();
    let (out, store, events) = rig.run(vec![1]).await;
    let fs = validation(out);
    assert!(
        has(
            &fs,
            "allocations[1].bar_no",
            "bar 004671: already given to Usha"
        ),
        "{fs:?}"
    );
    assert_eq!(fs.len(), 1);
    assert_no_writes(&store);
    assert!(events.is_empty());
}

#[tokio::test]
async fn at_fr_114_a() {
    let mut rig = Rig::new();
    rig.store.add_bar("B001", bar(1, 1_000_000));
    rig.store.add_bar("B002", bar(2, 2_000_000));
    rig.store.add_bar("B003", bar(3, 1_000_000));
    // FIFO by (trade_day, serial): 102 (day 20, serial 1) before 101 (day 20, serial 2).
    rig.store
        .add_trade(USHA, GOLD, trade(101, 20, 2, Some(1), 0));
    rig.store
        .add_trade(USHA, GOLD, trade(102, 20, 1, Some(1), 0));
    rig.store
        .add_trade(USHA, GOLD, trade(103, 21, 1, Some(4), 0));
    rig.store
        .add_trade(RAMESH, GOLD, trade(201, 19, 1, Some(3), 2));
    rig.sheet(vec![
        line("Usha", "B001", 1_000_000),
        line("Ramesh", "B002", 2_000_000 - TOL),
        line("Usha", "B003", 1_000_000),
    ]);
    rig.writes(3, None);
    let (out, store, events) = rig.run(vec![1]).await;
    let plan = match out {
        Ok(p) => p,
        Err(e) => panic!("want Ok, got {e:?}"),
    };
    let want = vec![
        PlanLine::new(BarId::new(1), TradeId::new(102), true),
        PlanLine::new(BarId::new(2), TradeId::new(201), true),
        PlanLine::new(BarId::new(3), TradeId::new(101), true),
    ];
    assert_eq!(plan.lines, want);
    assert!(plan.lines.iter().all(|l| l.pinned));

    let saved = store.saved();
    assert_eq!(saved.len(), 3);
    let today = TestClock { now: NOW };
    let today = toolaah_ports::Clock::today_ist(&today);
    for (row, want) in saved.iter().zip(&want) {
        assert_eq!(row.line, *want);
        assert!(row.line.pinned);
        assert_eq!(row.delivery_date, today);
    }
    assert_eq!(store.commits(), 1);

    let c = ctx();
    assert_eq!(events.len(), 3);
    for (ev, row) in events.iter().zip(&saved) {
        assert_eq!(ev.actor, c.actor);
        assert_eq!(ev.source, c.source);
        assert_eq!(ev.msg_id, c.msg_id);
        assert_eq!(ev.at, NOW);
        assert_eq!(ev.action, "allocation.pin.path_b");
        assert_eq!(ev.object_type, "allocation");
        assert_eq!(ev.object_id, row.id.get().to_string());
        assert_eq!(ev.version, Version::INITIAL);
        let after = format!(
            "{{\"bar_id\":{},\"trade_id\":{},\"pinned\":true}}",
            row.line.bar_id.get(),
            row.line.trade_id.get()
        );
        assert_eq!(ev.after.as_deref(), Some(after.as_str()));
        for text in ["Usha", "Ramesh", "B00"] {
            assert!(!after.contains(text));
        }
    }
}

/// Test-only adapter: the wave integrator owns the real `impl AllocService`.
struct Adapter(PathBService<FakeStore>);

#[async_trait]
impl AllocService for Adapter {
    async fn commit(&self, _ctx: &WriteCtx, _run: AllotRun) -> Result<Plan, Error> {
        Err(Error::new(ErrorCode::Internal, "test stub"))
    }

    async fn reallot(&self, _trade_id: TradeId, _version: Version) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "test stub"))
    }

    async fn path_b(&self, ctx: &WriteCtx, xlsx: Vec<u8>) -> Result<Plan, Error> {
        self.0.path_b(ctx, xlsx).await
    }
}

#[tokio::test]
async fn path_b_implements_port_against_mock() {
    let mut rig = Rig::new();
    rig.store.add_bar("B001", bar(1, 1_000_000));
    rig.store
        .add_trade(USHA, GOLD, trade(101, 20, 1, Some(1), 0));
    rig.sheet(vec![line("Usha", "B001", 1_000_000)]);
    rig.writes(1, None);
    let (svc, store, _) = rig.service();
    let port: Arc<dyn AllocService> = Arc::new(Adapter(svc));
    let plan = port.path_b(&ctx(), vec![1]).await;
    assert_eq!(
        plan.map(|p| p.lines),
        Ok(vec![PlanLine::new(BarId::new(1), TradeId::new(101), true)])
    );
    assert_eq!(store.saved().len(), 1);
    let stub = port.reallot(TradeId::new(1), Version::INITIAL).await;
    assert_eq!(stub.map_err(|e| e.code), Err(ErrorCode::Internal));
    let run = AllotRun::new(day(20), USHA, 1);
    let stub = port.commit(&ctx(), run).await;
    assert_eq!(stub.map_err(|e| e.code), Err(ErrorCode::Internal));
}

/// A rig with one good line, so failures come from the case under test.
fn good_rig() -> Rig {
    let mut rig = Rig::new();
    rig.store.add_bar("B001", bar(1, 1_000_000));
    rig.store
        .add_trade(USHA, GOLD, trade(101, 20, 1, Some(1), 0));
    rig
}

fn ingest_err(err: IngestErr) -> Rig {
    let mut rig = Rig::new();
    rig.ingest
        .expect_allot_extract()
        .return_once(move |_| Err(err));
    rig.no_writes();
    rig
}

fn extract_rig(x: AllotExtract) -> Rig {
    let mut rig = Rig::new();
    rig.ingest
        .expect_allot_extract()
        .return_once(move |_| Ok(x));
    rig.no_writes();
    rig
}

#[tokio::test]
async fn path_b_errors_typed_zero_writes() {
    // Over 10 MB: rejected before ingest runs.
    let mut rig = Rig::new();
    rig.ingest.expect_allot_extract().never();
    rig.no_writes();
    let (out, store, _) = rig.run(vec![0; 10_485_761]).await;
    assert_eq!(out.map_err(|e| e.code), Err(ErrorCode::PayloadTooLarge));
    assert_no_writes(&store);

    for (err, code) in [
        (IngestErr::Layout, ErrorCode::Validation),
        (IngestErr::Corrupt, ErrorCode::Validation),
        (IngestErr::TooLarge, ErrorCode::PayloadTooLarge),
        (IngestErr::Timeout, ErrorCode::Deadline),
    ] {
        let (out, store, _) = ingest_err(err).run(vec![1]).await;
        let e = match out {
            Err(e) => e,
            Ok(p) => panic!("{err:?}: want {code}, got {p:?}"),
        };
        assert_eq!(e.code, code, "{err:?}");
        if code == ErrorCode::Validation {
            assert_eq!(fields(&e).len(), 1);
            assert!(has(&fields(&e), "file", ""), "{err:?}");
        }
        assert_no_writes(&store);
    }

    // Empty sheet.
    let (out, store, _) = extract_rig(AllotExtract::default()).run(vec![1]).await;
    assert!(has(&validation(out), "allocations", "no lines"));
    assert_no_writes(&store);

    // More than 100 lines.
    let mut x = AllotExtract::default();
    x.allocations = (0..101)
        .map(|i| line("Usha", &format!("B{i:03}"), 1_000_000))
        .collect();
    let (out, store, _) = extract_rig(x).run(vec![1]).await;
    assert!(has(&validation(out), "allocations", "more than 100 lines"));
    assert_no_writes(&store);

    // Unsure fields from the code reader.
    let mut x = AllotExtract::default();
    x.allocations = vec![line("Usha", "B001", 1_000_000)];
    x.unsure_fields = vec!["allocations[0].weight".to_owned(), "x".to_owned()];
    let (out, store, _) = extract_rig(x).run(vec![1]).await;
    let fs = validation(out);
    assert_eq!(fs.len(), 2);
    assert!(has(&fs, "unsure_fields[0]", ""));
    assert!(has(&fs, "unsure_fields[1]", ""));
    assert_no_writes(&store);

    // Store read error is passed through unchanged.
    let down = Error::new(ErrorCode::Internal, "db down");
    let mut rig = good_rig();
    lock(&rig.store.state).bars_err = Some(down.clone());
    rig.sheet(vec![line("Usha", "B001", 1_000_000)]);
    rig.no_writes();
    let (out, store, _) = rig.run(vec![1]).await;
    assert_eq!(out, Err(down));
    assert_no_writes(&store);

    // A non-AMBIGUOUS alias error is passed through unchanged.
    let mut rig = good_rig();
    rig.sheet(vec![line("Boom", "B001", 1_000_000)]);
    rig.no_writes();
    let (out, store, _) = rig.run(vec![1]).await;
    assert_eq!(
        out,
        Err(Error::new(ErrorCode::Internal, "alias index down"))
    );
    assert_no_writes(&store);

    // Race: another writer takes the bar between check and save.
    let mut rig = good_rig();
    lock(&rig.store.state).take_before_save = Some(BarId::new(1));
    rig.sheet(vec![line("Usha", "B001", 1_000_000)]);
    rig.writes(0, None);
    let (out, store, events) = rig.run(vec![1]).await;
    assert_eq!(out.map_err(|e| e.code), Err(ErrorCode::BarAllocated));
    assert_no_writes(&store);
    assert!(events.is_empty());

    // `append` failure: passed through, the Tx rolls back.
    let ledger_err = Error::new(ErrorCode::Internal, "ledger");
    let mut rig = good_rig();
    rig.sheet(vec![line("Usha", "B001", 1_000_000)]);
    let tx = rig.store.tx(None);
    rig.db.expect_tx().times(1).return_once(move || Ok(tx));
    let e = ledger_err.clone();
    rig.ledger
        .expect_append()
        .times(1)
        .return_once(move |_, _| Err(e));
    let (out, store, _) = rig.run(vec![1]).await;
    assert_eq!(out, Err(ledger_err));
    assert_no_writes(&store);

    // `commit` failure: passed through, nothing saved.
    let commit_err = Error::new(ErrorCode::QuorumLost, "no standby ack");
    let mut rig = good_rig();
    rig.sheet(vec![line("Usha", "B001", 1_000_000)]);
    rig.writes(1, Some(commit_err.clone()));
    let (out, store, _) = rig.run(vec![1]).await;
    assert_eq!(out, Err(commit_err));
    assert_no_writes(&store);
}

#[tokio::test]
async fn path_b_hot_path_100pct_lines() {
    // Text bounds the other way round, overflowing weights and a trade with no qty_packages.
    let mut rig = Rig::new();
    rig.store.add_bar("B001", bar(1, 1_000_000));
    rig.store.add_bar("B002", bar(2, 1));
    rig.store.add_bar("B003", bar(3, 0));
    rig.store.add_bar("B004", bar(4, 1_000_000));
    rig.store
        .add_trade(USHA, GOLD, trade(101, 20, 1, Some(10), 0));
    rig.store.add_trade(MOHAN, GOLD, trade(301, 20, 1, None, 0));
    let long_party = "P".repeat(65);
    rig.sheet(vec![
        line("Usha", "", 1_000_000),
        line(&long_party, "B001", 1_000_000),
        line("Usha", "B002", i64::MIN),
        line("Usha", "B003", i64::MIN),
        line("Mohan", "B004", 1_000_000),
    ]);
    rig.no_writes();
    let (out, store, _) = rig.run(vec![1]).await;
    let fs = validation(out);
    assert!(
        has(&fs, "allocations[0].bar_no", "line 1: bar number is blank"),
        "{fs:?}"
    );
    assert!(
        has(
            &fs,
            "allocations[1].party",
            "bar B001: party is longer than 64 bytes"
        ),
        "{fs:?}"
    );
    assert!(!fs.iter().any(|(_, r)| r.contains(&long_party)));
    assert!(
        has(&fs, "allocations[2].weight", "bar B002: weight"),
        "{fs:?}"
    );
    assert!(
        has(&fs, "allocations[3].weight", "bar B003: weight"),
        "{fs:?}"
    );
    assert!(
        has(&fs, "allocations[4].party", "bar B004: peti count exceeded"),
        "{fs:?}"
    );
    assert_eq!(fs.len(), 5, "{fs:?}");
    assert_no_writes(&store);

    // `Units::commodity` error is passed through unchanged.
    let units_err = Error::new(ErrorCode::NotFound, "commodity 1");
    let mut rig = good_rig();
    let e = units_err.clone();
    rig.units = MockUnits::new();
    rig.units.expect_commodity().return_once(move |_| Err(e));
    rig.sheet(vec![line("Usha", "B001", 1_000_000)]);
    rig.no_writes();
    let (out, store, _) = rig.run(vec![1]).await;
    assert_eq!(out, Err(units_err));
    assert_no_writes(&store);

    // `open_sell_trades` error is passed through unchanged.
    let trades_err = Error::new(ErrorCode::Busy, "permit full");
    let mut rig = good_rig();
    lock(&rig.store.state).trades_err = Some(trades_err.clone());
    rig.sheet(vec![line("Usha", "B001", 1_000_000)]);
    rig.no_writes();
    let (out, store, _) = rig.run(vec![1]).await;
    assert_eq!(out, Err(trades_err));
    assert_no_writes(&store);
}
