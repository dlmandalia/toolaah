#![cfg(feature = "postgres")]
//! CR-139 (D-619) `wire/units_ingest.rs`: the M06 `Units` slot is the `Deps.units` snapshot
//! `app::start` loads (CR-085), and the M28 `Ingest` slot is `PassIngest`. Each test calls the real
//! behaviour through the slot (a unit conversion, a commodity lookup, PDF / xlsx extraction), so a
//! stub or an empty `wire` fails it. The real-Postgres test prints `SKIP db` and returns without
//! `TOOLAAH_TEST_DB_URL`.

mod common;

use std::sync::Arc;

use common::*;
use toolaah_commodity::pg::PgUnits;
use toolaah_commodity::units::{CommodityUnits, UnitRow};
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_ports::*;
use toolaah_types::{CommodityId, Qty, UnitFactor, Version};

/// Held by the DB test: parallel `full_db` migrations on one database race on shared catalog rows.
static DB: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A snapshot of the sql/0001 seed rows: `g` and `kg` (1e-4 g), silver (id 1) on `kg`, gold (id 2)
/// on `g`.
fn seed_units() -> Arc<CommodityUnits> {
    let units = vec![
        UnitRow::new("g", UnitFactor::new(10_000).unwrap()),
        UnitRow::new("kg", UnitFactor::new(10_000_000).unwrap()),
    ];
    let silver = Commodity::new(
        CommodityId::new(1),
        "silver",
        "Silver",
        "kg",
        Qty::from_e4(10),
        true,
        Version::INITIAL,
    );
    let gold = Commodity::new(
        CommodityId::new(2),
        "gold",
        "Gold",
        "g",
        Qty::from_e4(10_000),
        true,
        Version::INITIAL,
    );
    Arc::new(CommodityUnits::new(units, vec![silver, gold], Vec::new()).unwrap())
}

/// `Deps` over mocks with `units`; `MockDb` has no expectations, so any DB call panics.
fn deps(units: Option<Arc<CommodityUnits>>) -> Deps {
    let dp = deps_ports();
    Deps {
        db: Arc::new(MockDb::new()),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: None,
        units,
    }
}

fn builder() -> StateBuilder {
    StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    )
}

/// `units_ingest::wire` alone on a fresh builder, built in test mode.
fn wired(deps: &Deps) -> AppState {
    let mut b = builder();
    wire::units_ingest::wire(&mut b, deps);
    b.build(Mode::Test).unwrap()
}

fn qty(e4: i64, unit: &str) -> UnitQty {
    UnitQty::new(Qty::from_e4(e4), unit)
}

/// The AT-FR-63-a packing list (crates/toolaah-ingest/tests/pdf/main.rs `PACKING_LIST`).
const PACKING_LIST: [&str; 7] = [
    "PACKING LIST",
    "Invoice No: GST/26-27/77",
    "Bar No  Weight (kg)",
    "0012 1.0005",
    "0013 2.5",
    "0101 120.321",
    "Total 123.8215",
];

/// A one-page PDF 1.4 with Helvetica and one `Tj` per line (toolaah-ingest tests `text_pdf`).
fn text_pdf(lines: &[&str]) -> Vec<u8> {
    let mut content = String::from("BT\n/F1 12 Tf\n14 TL\n50 750 Td\n");
    for line in lines {
        let line = line
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        content.push_str(&format!("({line}) Tj\nT*\n"));
    }
    content.push_str("ET\n");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// `Units` is the very `Deps.units` snapshot and converts and looks up through the slot.
#[test]
fn units_slot_is_the_deps_snapshot() {
    let snap = seed_units();
    let state = wired(&deps(Some(snap.clone())));
    let units = state.ports.units.as_ref().expect("Units slot set");
    assert_eq!(
        Arc::as_ptr(units) as *const (),
        Arc::as_ptr(&snap) as *const (),
        "the slot holds the Deps.units Arc, not a copy"
    );
    assert_eq!(
        units.convert(&qty(10_000, "kg"), "g").unwrap(),
        Qty::from_e4(10_000_000),
        "1 kg is exactly 1000 g"
    );
    assert_eq!(
        units.convert(&qty(10_000_000, "g"), "kg").unwrap(),
        Qty::from_e4(10_000),
        "1000 g is exactly 1 kg"
    );
    let silver = units.commodity(CommodityId::new(1)).unwrap();
    assert_eq!(silver.id, CommodityId::new(1));
    assert_eq!(silver.code, "silver");
    assert_eq!(silver.base_unit, "kg");
    assert!(
        units.convert(&qty(10_000, "kg"), "tola").is_err(),
        "unknown unit"
    );
    assert!(
        units.commodity(CommodityId::new(99)).is_err(),
        "unknown commodity"
    );
}

/// Without a snapshot `Units` stays unset (fail closed); `Ingest` needs none and is set.
#[test]
fn units_unset_without_snapshot_ingest_set() {
    let state = wired(&deps(None));
    assert!(state.ports.units.is_none(), "no snapshot, no Units");
    assert!(
        state.ports.ingest.is_some(),
        "Ingest is pure and always set"
    );
}

/// `Ingest` reads a packing-list PDF and matches `toolaah_ingest::xlsx::allot_extract`.
#[test]
fn ingest_slot_extracts() {
    let state = wired(&deps(None));
    let ingest = state.ports.ingest.as_ref().expect("Ingest slot set");

    let doc = ingest.doc_extract(&text_pdf(&PACKING_LIST)).unwrap();
    assert_eq!(doc.doc_type.as_deref(), Some("packing_list"));
    assert_eq!(doc.invoice_no.as_deref(), Some("GST/26-27/77"));
    assert_eq!(
        doc.bars,
        vec![
            ExtractBar::new("0012", Qty::from_e4(10_005)),
            ExtractBar::new("0013", Qty::from_e4(25_000)),
            ExtractBar::new("0101", Qty::from_e4(1_203_210)),
        ]
    );
    assert_eq!(ingest.doc_extract(b"not a pdf"), Err(IngestErr::Corrupt));

    // An empty zip (end-of-central-directory record only) next to plain garbage.
    let mut empty_zip = b"PK\x05\x06".to_vec();
    empty_zip.extend_from_slice(&[0; 18]);
    let inputs: [&[u8]; 4] = [b"", b"not an xlsx", &empty_zip, &text_pdf(&PACKING_LIST)];
    for file in inputs {
        assert_eq!(
            ingest.allot_extract(file),
            toolaah_ingest::xlsx::allot_extract(file),
            "allot_extract on {} bytes",
            file.len()
        );
    }
}

/// `wire_all` on a lazy, unreachable `PgDb` with a snapshot: prod still exits 4 on other slots but
/// lists neither `Units` nor `Ingest`, and wiring opens no connection. The same wiring built in
/// test mode holds the `Deps.units` snapshot and a working `Ingest`, so an unmarked stub fails too.
#[tokio::test]
async fn prod_list_has_no_units_or_ingest() {
    let clock = clock();
    let pg = Arc::new(
        PgDb::new(
            DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
            clock.clone(),
        )
        .unwrap(),
    );
    let snap = seed_units();
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: Arc::new(MapSettings::issuer("1")),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(MockLedger::new()),
        pg: Some(pg.clone()),
        units: Some(snap.clone()),
    };
    let all = || {
        let mut b = StateBuilder::new(clock.clone(), pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_pg(pg.clone());
        app::wire_all(&mut b, &deps);
        b
    };

    let state = all().build(Mode::Test).unwrap();
    let units = state.ports.units.as_ref().expect("Units slot set");
    assert_eq!(
        Arc::as_ptr(units) as *const (),
        Arc::as_ptr(&snap) as *const ()
    );
    let ingest = state.ports.ingest.as_ref().expect("Ingest slot set");
    let doc = ingest.doc_extract(&text_pdf(&PACKING_LIST)).unwrap();
    assert_eq!(doc.bars.len(), 3);

    let err = all()
        .build(Mode::Prod)
        .err()
        .expect("prod refuses other open slots");
    assert_eq!(err.exit_code(), 4);
    let text = err.to_string();
    for slot in [
        "Units (unset)",
        "Ingest (unset)",
        "Units (mock)",
        "Ingest (mock)",
    ] {
        assert!(!text.contains(slot), "{slot} in: {text}");
    }
    assert_eq!(pg.writes().size(), 0, "no writes connection at wire time");
    assert_eq!(pg.reads().size(), 0, "no reads connection at wire time");
    assert_eq!(pg.outbox().size(), 0, "no outbox connection at wire time");
}

/// On a real `full_db` schema: one `PgUnits` load, then `wire_all`; the slot converts and finds
/// commodity 1 from the sql/0001 seed.
#[tokio::test]
async fn units_slot_on_real_postgres() {
    let _db = DB.lock().await;
    let Some(db) = full_db("cr139_units").await else {
        return;
    };
    let clock = clock();
    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
    let loader = PgUnits::new(pg.reads().clone());
    loader.load().await.unwrap();
    let snap = loader.snapshot();
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: Arc::new(MapSettings::issuer("1")),
        outbox: Arc::new(MockOutbox::new()),
        ledger: Arc::new(MockLedger::new()),
        pg: Some(pg.clone()),
        units: snap.clone(),
    };
    let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg.clone());
    app::wire_all(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    let units = state.ports.units.as_ref().expect("Units slot set");
    assert_eq!(
        Arc::as_ptr(units) as *const (),
        Arc::as_ptr(snap.as_ref().unwrap()) as *const ()
    );
    assert_eq!(
        units.convert(&qty(10_000, "kg"), "g").unwrap(),
        Qty::from_e4(10_000_000)
    );
    let one = units.commodity(CommodityId::new(1)).unwrap();
    assert_eq!(one.id, CommodityId::new(1));
    assert!(state.ports.ingest.is_some(), "Ingest slot set");
    drop(state);
    db.drop_schema().await;
}
