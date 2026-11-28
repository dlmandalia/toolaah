//! U1.32 (M15): one-party allotment Excel (FR-115).
//! Every test name contains `allot_xlsx`, so `-E 'test(/allot_xlsx/)'` selects them all.
//! All party names, bar numbers and weights below are invented.

use std::io::Cursor;

use calamine::{Data, Reader, Xlsx, open_workbook_from_rs};
use proptest::prelude::*;
use toolaah_ports::{DocKind, MockRender, Render, RenderErr, Template};
use toolaah_render::allot_xlsx::{MAX_BYTES, cap, render_allotment};
use toolaah_types::TemplateId;

const LAYOUT: &str =
    r#"{"columns":[{"field":"bar_no","header":"Bar No"},{"field":"weight","header":"Weight"}]}"#;

const MODEL_A: &str = r#"{"party":"A","bars":[
    {"party":"A","bar_no":"007","weight":"12.3456"},
    {"party":"A","bar_no":"A-102","weight":"0.5000","note":"ignored"},
    {"party":"A","bar_no":"A-103","weight":"999.0001"}
]}"#;

const MODEL_B: &str = r#"{"party":"B","bars":[
    {"party":"B","bar_no":"B-201","weight":"1.2345"},
    {"party":"B","bar_no":"0042","weight":"7.0000"}
]}"#;

const KINDS: [DocKind; 5] = [
    DocKind::Do,
    DocKind::Proforma,
    DocKind::Allotment,
    DocKind::PackingList,
    DocKind::AuthorityLetter,
];

fn template(kind: DocKind, layout: Option<&str>) -> Template {
    let mut t = Template::new(TemplateId::new(3), kind, 1);
    t.xlsx_layout = layout.map(str::to_owned);
    t
}

/// Reads the only sheet back: its names, cell strings by row, and formulas.
struct ReadBack {
    sheets: Vec<String>,
    rows: Vec<Vec<String>>,
    formulas: Vec<String>,
}

fn read_back(bytes: &[u8]) -> ReadBack {
    let mut book: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes.to_vec())).unwrap();
    let sheets = book.sheet_names();
    let range = book.worksheet_range("Allotment").unwrap();
    let rows = range
        .rows()
        .map(|r| {
            r.iter()
                .map(|c| match c {
                    Data::String(s) => s.clone(),
                    other => panic!("cell is not text: {other:?}"),
                })
                .collect()
        })
        .collect();
    let formulas = book
        .worksheet_formula("Allotment")
        .unwrap()
        .rows()
        .flatten()
        .filter(|f| !f.is_empty())
        .cloned()
        .collect();
    ReadBack {
        sheets,
        rows,
        formulas,
    }
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|c| (*c).to_owned()).collect()
}

#[test]
fn at_fr_115_a_allot_xlsx_two_parties_two_files() {
    let tpl = template(DocKind::Allotment, Some(LAYOUT));

    let a = render_allotment(DocKind::Allotment, MODEL_A, &tpl).unwrap();
    let b = render_allotment(DocKind::Allotment, MODEL_B, &tpl).unwrap();
    assert!(a.starts_with(b"PK"));
    assert!(b.starts_with(b"PK"));

    let ra = read_back(&a);
    assert_eq!(ra.sheets, vec!["Allotment".to_owned()]);
    assert_eq!(
        ra.rows,
        vec![
            row(&["Bar No", "Weight"]),
            row(&["007", "12.3456"]),
            row(&["A-102", "0.5000"]),
            row(&["A-103", "999.0001"]),
        ]
    );

    let rb = read_back(&b);
    assert_eq!(rb.sheets, vec!["Allotment".to_owned()]);
    assert_eq!(
        rb.rows,
        vec![
            row(&["Bar No", "Weight"]),
            row(&["B-201", "1.2345"]),
            row(&["0042", "7.0000"]),
        ]
    );

    let cells = |r: &ReadBack| r.rows.iter().skip(1).flatten().cloned().collect::<Vec<_>>();
    let (ca, cb) = (cells(&ra), cells(&rb));
    assert!(ca.iter().all(|v| !cb.contains(v)), "A shows a B value");
    assert!(cb.iter().all(|v| !ca.contains(v)), "B shows an A value");

    let again = render_allotment(DocKind::Allotment, MODEL_A, &tpl).unwrap();
    assert_eq!(again, a, "same input must give the same bytes");
}

#[test]
fn allot_xlsx_text_not_formula() {
    let tpl = template(DocKind::Allotment, Some(LAYOUT));
    let model = r#"{"party":"A","bars":[
        {"party":"A","bar_no":"=1+1","weight":"+2"},
        {"party":"A","bar_no":"@SUM(A1)","weight":"-3"}
    ]}"#;
    let bytes = render_allotment(DocKind::Allotment, model, &tpl).unwrap();
    let r = read_back(&bytes);
    assert_eq!(
        r.rows,
        vec![
            row(&["Bar No", "Weight"]),
            row(&["=1+1", "+2"]),
            row(&["@SUM(A1)", "-3"]),
        ]
    );
    assert!(
        r.formulas.is_empty(),
        "cells hold formulas: {:?}",
        r.formulas
    );
}

#[test]
fn allot_xlsx_implements_port_against_mock() {
    let as_fn: fn(DocKind, &str, &Template) -> Result<Vec<u8>, RenderErr> = render_allotment;

    let mut mock = MockRender::new();
    mock.expect_render().returning(render_allotment);
    let tpl = template(DocKind::Allotment, Some(LAYOUT));

    for model in [MODEL_A, MODEL_B, "not json"] {
        let via_port = Render::render(&mock, DocKind::Allotment, model, &tpl);
        assert_eq!(via_port, render_allotment(DocKind::Allotment, model, &tpl));
        assert_eq!(via_port, as_fn(DocKind::Allotment, model, &tpl));
    }
    assert!(Render::render(&mock, DocKind::Allotment, MODEL_A, &tpl).is_ok());
}

/// Renders and checks the error is `Template` and the inputs are unchanged.
fn assert_template_err(kind: DocKind, model: &str, tpl: &Template) {
    let model = model.to_owned();
    let (model_before, tpl_before) = (model.clone(), tpl.clone());
    assert_eq!(
        render_allotment(kind, &model, tpl),
        Err(RenderErr::Template),
        "kind {kind:?}, model {model:.80}, layout {:?}",
        tpl.xlsx_layout
    );
    assert_eq!(model, model_before);
    assert_eq!(*tpl, tpl_before);
}

#[test]
fn allot_xlsx_errors_kind() {
    let tpl = template(DocKind::Allotment, Some(LAYOUT));
    assert_template_err(DocKind::Do, MODEL_A, &tpl);
    let proforma = template(DocKind::Proforma, Some(LAYOUT));
    assert_template_err(DocKind::Allotment, MODEL_A, &proforma);
}

#[test]
fn allot_xlsx_errors_layout() {
    for layout in [
        None,
        Some("not json"),
        Some(r#"{"columns":[]}"#),
        Some(r#"{}"#),
        Some(r#"{"columns":[{"header":"Bar No"}]}"#),
        Some(r#"{"columns":[{"field":"","header":"Bar No"}]}"#),
        Some(r#"{"columns":[{"field":"bar_no"}]}"#),
        Some(r#"{"columns":[{"field":"bar_no","header":7}]}"#),
    ] {
        assert_template_err(
            DocKind::Allotment,
            MODEL_A,
            &template(DocKind::Allotment, layout),
        );
    }
}

#[test]
fn allot_xlsx_errors_model() {
    let tpl = template(DocKind::Allotment, Some(LAYOUT));
    for model in [
        "not json",
        "",
        r#"{"bars":[{"party":"A","bar_no":"1","weight":"1"}]}"#,
        r#"{"party":"","bars":[{"party":"","bar_no":"1","weight":"1"}]}"#,
        r#"{"party":"A","bars":[]}"#,
        r#"{"party":"A"}"#,
        r#"{"party":"A","bars":["x"]}"#,
        r#"{"party":"A","bars":[{"bar_no":"1","weight":"1"}]}"#,
        r#"{"party":"A","bars":[{"party":"A","bar_no":"1","weight":"1"},{"party":"B","bar_no":"2","weight":"2"}]}"#,
        r#"{"party":"A","bars":[{"party":"A","bar_no":"1"}]}"#,
        r#"{"party":"A","bars":[{"party":"A","bar_no":"1","weight":12.3456}]}"#,
    ] {
        assert_template_err(DocKind::Allotment, model, &tpl);
    }
}

#[test]
fn allot_xlsx_errors_xlsx_writer() {
    let tpl = template(DocKind::Allotment, Some(LAYOUT));
    let long = "9".repeat(40_000);
    let model =
        format!(r#"{{"party":"A","bars":[{{"party":"A","bar_no":"{long}","weight":"1"}}]}}"#);
    assert_template_err(DocKind::Allotment, &model, &tpl);
}

#[test]
fn allot_xlsx_cap_boundary() {
    assert_eq!(MAX_BYTES, 10_485_760);
    assert_eq!(cap(vec![0; MAX_BYTES]).map(|b| b.len()), Ok(MAX_BYTES));
    assert_eq!(cap(vec![0; MAX_BYTES + 1]), Err(RenderErr::TooLarge));
    assert_eq!(cap(Vec::new()), Ok(Vec::new()));
}

fn model_text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        any::<String>(),
        "[ -~]{0,64}",
        Just(MODEL_A.to_owned()),
        (any::<String>(), 1..4usize).prop_map(|(s, n)| s.repeat(n * 512)),
    ]
}

/// A well-formed (model, layout) pair with arbitrary string values.
fn well_formed() -> impl Strategy<Value = (String, String)> {
    (
        any::<String>(),
        proptest::collection::vec((any::<String>(), any::<String>()), 1..4),
        proptest::collection::vec((any::<String>(), any::<String>()), 1..4),
    )
        .prop_map(|(party, cols, cells)| {
            let columns: Vec<_> = cols
                .iter()
                .enumerate()
                .map(|(i, (_, h))| serde_json::json!({"field": format!("f{i}"), "header": h}))
                .collect();
            let bars: Vec<_> = cells
                .iter()
                .map(|(x, y)| {
                    let mut bar = serde_json::Map::new();
                    bar.insert("party".into(), party.clone().into());
                    for i in 0..cols.len() {
                        let v = if i % 2 == 0 { x } else { y };
                        bar.insert(format!("f{i}"), v.clone().into());
                    }
                    serde_json::Value::Object(bar)
                })
                .collect();
            (
                serde_json::json!({"party": party, "bars": bars}).to_string(),
                serde_json::json!({"columns": columns}).to_string(),
            )
        })
}

fn check(kind: DocKind, model: &str, tpl: &Template) -> Result<(), TestCaseError> {
    match render_allotment(kind, model, tpl) {
        Ok(b) => prop_assert!(b.len() <= MAX_BYTES),
        Err(RenderErr::Template | RenderErr::TooLarge) => {}
        Err(RenderErr::Asset(_)) => prop_assert!(false, "Asset is never returned"),
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn allot_xlsx_proptest_no_panic(
        model in model_text(),
        kind in 0..5usize,
        t_kind in 0..5usize,
        layout in proptest::option::of(prop_oneof![any::<String>(), Just(LAYOUT.to_owned())]),
        (wf_model, wf_layout) in well_formed(),
    ) {
        let kind = KINDS.get(kind).copied().unwrap_or(DocKind::Do);
        let t_kind = KINDS.get(t_kind).copied().unwrap_or(DocKind::Do);
        check(kind, &model, &template(t_kind, layout.as_deref()))?;
        check(kind, &wf_model, &template(t_kind, Some(&wf_layout)))?;
        check(DocKind::Allotment, &wf_model, &template(DocKind::Allotment, Some(&wf_layout)))?;
    }
}
