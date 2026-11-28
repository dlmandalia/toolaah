//! U1.72 M28 xlsx `allot_extract` reader (FR-112 parse step). Every test name
//! contains `xlsx` so `cargo nextest run -E 'test(/xlsx/)'` selects them.

mod book;

use book::{Cell, Sheet, n, one_sheet, s, workbook, zip};
use proptest::prelude::*;
use toolaah_ingest::xlsx::allot_extract;
use toolaah_ports::{AllotExtract, AllotLine, DocExtract, Ingest, IngestErr};
use toolaah_types::Qty;

const CAP: usize = 10 * 1024 * 1024;

fn header() -> Vec<Cell> {
    vec![s("Bar No"), s("Party"), s("Weight (kg)")]
}

fn row(bar: Cell, party: &str, weight: Cell) -> Vec<Cell> {
    vec![bar, s(party), weight]
}

/// AT-FR-112-a sheet with the third row's weight replaced by `w1`.
fn at_fr_112_a_book(w1: Cell) -> Vec<u8> {
    one_sheet(vec![
        header(),
        row(s("0012"), "Ramesh Jewellers", w1),
        vec![s("0013"), Cell::Shared("Ramesh Jewellers".into()), s("2.5")],
        row(n("101"), "Sita Gold", n("120.321")),
    ])
}

fn good_book() -> Vec<u8> {
    at_fr_112_a_book(n("1.0005"))
}

fn expected() -> AllotExtract {
    let mut want = AllotExtract::default();
    want.allocations = vec![
        AllotLine::new("Ramesh Jewellers", "0012", Qty::from_e4(10_005)),
        AllotLine::new("Ramesh Jewellers", "0013", Qty::from_e4(25_000)),
        AllotLine::new("Sita Gold", "101", Qty::from_e4(1_203_210)),
    ];
    want
}

/// Calls twice on a copy; both results match and the bytes are unchanged.
fn run(file: &[u8]) -> Result<AllotExtract, IngestErr> {
    let copy = file.to_vec();
    let first = allot_extract(&copy);
    let second = allot_extract(&copy);
    assert_eq!(first, second, "same bytes must give the same result");
    assert_eq!(copy, file, "input bytes must not change");
    first
}

/// Deterministic pseudo-random bytes (LCG).
fn garbage(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (x >> 56) as u8
        })
        .collect()
}

#[test]
fn xlsx_at_fr_112_a_parse() {
    let got = run(&good_book());
    assert_eq!(got, Ok(expected()));
    if let Ok(got) = got {
        assert!(got.unsure_fields.is_empty());
        assert_eq!(
            got.allocations.first().map(|l| l.bar_no.as_str()),
            Some("0012")
        );
        assert_eq!(
            got.allocations.get(1).map(|l| l.weight),
            Some(Qty::from_e4(25_000))
        );
        assert_eq!(
            got.allocations.get(2).map(|l| l.bar_no.as_str()),
            Some("101")
        );
        assert_eq!(
            got.allocations.get(2).map(|l| l.weight),
            Some(Qty::from_e4(1_203_210))
        );
    }
}

#[test]
fn xlsx_at_fr_112_a_five_decimals_is_layout() {
    assert_eq!(run(&at_fr_112_a_book(n("1.00051"))), Err(IngestErr::Layout));
}

struct XlsxIngest;

impl Ingest for XlsxIngest {
    fn doc_extract(&self, _file: &[u8]) -> Result<DocExtract, IngestErr> {
        Err(IngestErr::Layout)
    }

    fn allot_extract(&self, file: &[u8]) -> Result<AllotExtract, IngestErr> {
        toolaah_ingest::xlsx::allot_extract(file)
    }
}

#[test]
fn xlsx_implements_port_against_mock() {
    let _: fn(&[u8]) -> Result<AllotExtract, IngestErr> = toolaah_ingest::xlsx::allot_extract;
    let port: &dyn Ingest = &XlsxIngest;
    assert_eq!(port.allot_extract(&good_book()), Ok(expected()));
    assert_eq!(
        port.allot_extract(b"not a workbook"),
        Err(IngestErr::Corrupt)
    );
    assert_eq!(port.doc_extract(&good_book()), Err(IngestErr::Layout));
}

/// The good sheet with one data row (bar 0012) replaced by `cells`.
fn with_row(cells: Vec<Cell>) -> Vec<u8> {
    one_sheet(vec![
        header(),
        cells,
        row(n("101"), "Sita Gold", n("120.321")),
    ])
}

fn weight(w: Cell) -> Vec<u8> {
    with_row(row(s("0012"), "Ramesh Jewellers", w))
}

#[test]
fn xlsx_errors_typed_zero_writes() {
    // Size cap.
    assert_eq!(run(&vec![0u8; CAP + 1]), Err(IngestErr::TooLarge));
    assert_eq!(run(&garbage(CAP, 7)), Err(IngestErr::Corrupt));

    // Unreadable input.
    let good = good_book();
    let half = good.get(..good.len() / 2).unwrap_or_default().to_vec();
    let no_workbook = zip(&[("[Content_Types].xml".into(), b"<Types/>".to_vec())]);
    let corrupt: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("garbage", garbage(4096, 1)),
        ("truncated", half),
        ("no workbook.xml", no_workbook),
    ];
    for (name, file) in &corrupt {
        assert_eq!(run(file), Err(IngestErr::Corrupt), "{name}");
    }

    // Unknown or unsure layout.
    let ok_row = || row(s("0012"), "Ramesh Jewellers", n("1.0005"));
    let mut merged = Sheet::new(vec![header(), ok_row()]);
    merged.merges.push("A1:B1".into());
    let layout: Vec<(&str, Vec<u8>)> = vec![
        (
            "title row",
            one_sheet(vec![vec![s("Allotment 27 Nov")], header(), ok_row()]),
        ),
        (
            "missing weight column",
            one_sheet(vec![
                vec![s("Bar No"), s("Party")],
                vec![s("0012"), s("Ramesh")],
            ]),
        ),
        (
            "extra header column",
            one_sheet(vec![
                vec![s("Bar No"), s("Party"), s("Weight (kg)"), s("Purity")],
                vec![s("0012"), s("Ramesh"), n("1"), n("999")],
            ]),
        ),
        (
            "weight (g)",
            one_sheet(vec![
                vec![s("Bar No"), s("Party"), s("Weight (g)")],
                vec![s("0012"), s("Ramesh"), n("1")],
            ]),
        ),
        ("no data rows", one_sheet(vec![header()])),
        (
            "empty row then data",
            one_sheet(vec![
                header(),
                ok_row(),
                vec![],
                row(n("101"), "Sita Gold", n("1")),
            ]),
        ),
        (
            "missing party",
            with_row(vec![s("0012"), Cell::Empty, n("1.0005")]),
        ),
        (
            "value in non-header column",
            with_row(vec![s("0012"), s("Ramesh"), n("1.0005"), s("note")]),
        ),
        (
            "error cell",
            with_row(vec![s("0012"), s("Ramesh"), Cell::Err("#N/A".into())]),
        ),
        (
            "boolean cell",
            with_row(vec![s("0012"), s("Ramesh"), Cell::Bool(true)]),
        ),
        ("merged region", workbook(&[merged])),
        (
            "duplicate bar_no",
            with_row(row(n("101"), "Ramesh Jewellers", n("1"))),
        ),
        ("zero weight", weight(n("0"))),
        ("negative weight", weight(n("-1.5"))),
        ("thousands separator", weight(s("1,000.5"))),
        ("exponent text", weight(s("1e3"))),
        ("five decimals", weight(n("1.00001"))),
        (
            "non-whole numeric bar",
            with_row(row(n("12.5"), "Ramesh Jewellers", n("1"))),
        ),
        ("numeric party", with_row(vec![s("0012"), n("42"), n("1")])),
    ];
    for (name, file) in &layout {
        assert_eq!(run(file), Err(IngestErr::Layout), "{name}");
    }

    // Accepted variations.
    let trailing = one_sheet(vec![
        header(),
        row(s("0012"), "Ramesh Jewellers", n("1.0005")),
        vec![s("0013"), s("Ramesh Jewellers"), s("2.5")],
        row(n("101"), "Sita Gold", n("120.321")),
        vec![],
        vec![Cell::Empty, Cell::Empty, Cell::Empty],
    ]);
    assert_eq!(run(&trailing), Ok(expected()), "trailing empty rows");
    let first = Sheet::new(vec![
        header(),
        row(s("0012"), "Ramesh Jewellers", n("1.0005")),
        vec![s("0013"), s("Ramesh Jewellers"), s("2.5")],
        row(n("101"), "Sita Gold", n("120.321")),
    ]);
    let second = Sheet::new(vec![vec![s("scratch"), Cell::Bool(false), n("1.5")]]);
    assert_eq!(
        run(&workbook(&[first, second])),
        Ok(expected()),
        "second sheet"
    );
}

#[test]
fn xlsx_header_variants_accepted() {
    let file = one_sheet(vec![
        vec![s("  NET   Wt "), Cell::Empty, s("PARTY NAME"), s("bar #")],
        vec![n("1"), Cell::Empty, s(" Ramesh "), s("A-1/2")],
    ]);
    let mut want = AllotExtract::default();
    want.allocations = vec![AllotLine::new("Ramesh", "A-1/2", Qty::from_e4(10_000))];
    assert_eq!(run(&file), Ok(want));
}

fn cell() -> impl Strategy<Value = Cell> {
    prop_oneof![
        prop::sample::select(vec![
            "Party",
            "Bar No",
            "Weight",
            "wt (kg)",
            "bar no.",
            "party name"
        ])
        .prop_map(s),
        "[ -~]{0,10}".prop_map(|v| s(&v)),
        any::<i32>().prop_map(|v| n(&v.to_string())),
        (0u32..100_000, 0u32..100_000).prop_map(|(a, b)| n(&format!("{a}.{b}"))),
        Just(Cell::Empty),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn xlsx_proptest_no_panic_bytes(bytes in prop::collection::vec(any::<u8>(), 0..65_536)) {
        check(allot_extract(&bytes))?;
    }

    #[test]
    fn xlsx_proptest_no_panic_pk(tail in prop::collection::vec(any::<u8>(), 0..4096)) {
        let mut bytes = b"PK\x03\x04".to_vec();
        bytes.extend_from_slice(&tail);
        check(allot_extract(&bytes))?;
    }

    #[test]
    fn xlsx_proptest_no_panic_workbooks(
        rows in prop::collection::vec(prop::collection::vec(cell(), 0..5), 0..20)
    ) {
        check(allot_extract(&one_sheet(rows)))?;
    }
}

fn check(got: Result<AllotExtract, IngestErr>) -> Result<(), TestCaseError> {
    if let Ok(got) = got {
        prop_assert!(!got.allocations.is_empty());
        let mut bars = std::collections::HashSet::new();
        for line in &got.allocations {
            prop_assert!(line.weight.e4() > 0);
            prop_assert!(bars.insert(line.bar_no.clone()), "duplicate bar_no");
        }
    }
    Ok(())
}
