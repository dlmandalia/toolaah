//! U1.31 M15 `proforma` tests: `render_proforma` with fake `Compile` steps (AT-FR-93-a).

use std::cell::Cell;

use proptest::prelude::*;
use serde_json::{Map, Value, json};
use toolaah_ports::{DocKind, MockRender, Render, RenderErr, Template};
use toolaah_render::proforma::{Compile, MAX_OUTPUT_BYTES, render_proforma};
use toolaah_types::TemplateId;

/// Deterministic fake: `%PDF-` + source + model + one byte per asset.
struct Det;

impl Compile for Det {
    fn compile(
        &self,
        source: &str,
        model: &str,
        assets: &[[u8; 32]],
    ) -> Result<Vec<u8>, RenderErr> {
        let mut out = b"%PDF-".to_vec();
        out.extend_from_slice(source.as_bytes());
        out.extend_from_slice(model.as_bytes());
        out.extend(assets.iter().map(|a| a.iter().fold(0u8, |x, b| x ^ b)));
        Ok(out)
    }
}

/// Returns a chosen error.
struct Fails(RenderErr);

impl Compile for Fails {
    fn compile(&self, _: &str, _: &str, _: &[[u8; 32]]) -> Result<Vec<u8>, RenderErr> {
        Err(self.0)
    }
}

/// Returns a `Vec` of a chosen length.
struct Len(usize);

impl Compile for Len {
    fn compile(&self, _: &str, _: &str, _: &[[u8; 32]]) -> Result<Vec<u8>, RenderErr> {
        Ok(vec![b'x'; self.0])
    }
}

/// Counts calls and delegates to `Det`.
struct Counting(Cell<u32>);

impl Compile for Counting {
    fn compile(
        &self,
        source: &str,
        model: &str,
        assets: &[[u8; 32]],
    ) -> Result<Vec<u8>, RenderErr> {
        self.0.set(self.0.get() + 1);
        Det.compile(source, model, assets)
    }
}

const ONE_DATE: &str = r#"{"delivery_date":"2026-11-28","party":"Acme","lines":[{"delivery_date":"2026-11-28","bar":"B1","qty_g":1000,"rate_paise":745000},{"delivery_date":"2026-11-28","bar":"B2","qty_g":500}]}"#;
const TWO_DATES: &str = r#"{"delivery_date":"2026-11-28","lines":[{"delivery_date":"2026-11-28"},{"delivery_date":"2026-11-29"}]}"#;

fn template(kind: DocKind) -> Template {
    let mut t = Template::new(TemplateId::new(1), kind, 1);
    t.body_typst = Some("#let m = json.decode(sys.inputs.model)\n= Proforma".to_string());
    t.asset_shas = vec![[1; 32], [2; 32]];
    t
}

/// Runs `render_proforma` with a counting fake and checks the inputs are unchanged.
fn run_counted(kind: DocKind, model: &str, t: &Template) -> (Result<Vec<u8>, RenderErr>, u32) {
    let (model_before, t_before) = (model.to_string(), t.clone());
    let fake = Counting(Cell::new(0));
    let out = render_proforma(kind, model, t, &fake);
    assert_eq!(model, model_before);
    assert_eq!(t, &t_before);
    (out, fake.0.get())
}

#[test]
fn proforma_at_fr_93_a() {
    for kind in [DocKind::Proforma, DocKind::Allotment] {
        let t = template(kind);
        let first = render_proforma(kind, ONE_DATE, &t, &Det);
        let second = render_proforma(kind, ONE_DATE, &t, &Det);
        let bytes = match &first {
            Ok(b) => b.clone(),
            Err(e) => panic!("{kind:?}: expected Ok, got {e:?}"),
        };
        assert!(!bytes.is_empty());
        assert!(bytes.len() <= MAX_OUTPUT_BYTES);
        assert_eq!(first, second);
        assert_eq!(
            render_proforma(kind, TWO_DATES, &t, &Det),
            Err(RenderErr::Template)
        );
    }
}

#[test]
fn proforma_implements_port_against_mock() {
    for kind in [DocKind::Proforma, DocKind::Allotment] {
        let mut mock = MockRender::new();
        mock.expect_render()
            .returning(|k, m, t| render_proforma(k, m, t, &Det));
        let port: &dyn Render = &mock;
        let t = template(kind);
        let direct = render_proforma(kind, ONE_DATE, &t, &Det);
        assert!(direct.is_ok());
        assert_eq!(port.render(kind, ONE_DATE, &t), direct);
        assert_eq!(port.render(kind, TWO_DATES, &t), Err(RenderErr::Template));
    }
}

#[test]
fn proforma_errors_typed_zero_writes() {
    let pro = template(DocKind::Proforma);

    // a. Kinds this unit does not render.
    for kind in [DocKind::Do, DocKind::PackingList, DocKind::AuthorityLetter] {
        assert_eq!(
            run_counted(kind, ONE_DATE, &template(kind)),
            (Err(RenderErr::Template), 0)
        );
    }
    // b. Template kind mismatch, both ways.
    assert_eq!(
        run_counted(DocKind::Proforma, ONE_DATE, &template(DocKind::Allotment)),
        (Err(RenderErr::Template), 0)
    );
    assert_eq!(
        run_counted(DocKind::Allotment, ONE_DATE, &template(DocKind::Proforma)),
        (Err(RenderErr::Template), 0)
    );
    // c. Missing or blank body.
    for body in [None, Some("  ".to_string()), Some(String::new())] {
        let mut t = pro.clone();
        t.body_typst = body;
        assert_eq!(
            run_counted(DocKind::Proforma, ONE_DATE, &t),
            (Err(RenderErr::Template), 0)
        );
    }
    // d. Model is not the JSON shape; e. one-date rule.
    for model in [
        "",
        "not json",
        "[]",
        "{}",
        r#"{"lines":[{"delivery_date":"2026-11-28"}]}"#,
        r#"{"delivery_date":"2026-1-5","lines":[{"delivery_date":"2026-1-5"}]}"#,
        r#"{"delivery_date":20261128,"lines":[{"delivery_date":20261128}]}"#,
        r#"{"delivery_date":"2026-11-28"}"#,
        r#"{"delivery_date":"2026-11-28","lines":{}}"#,
        r#"{"delivery_date":"2026-11-28","lines":[]}"#,
        r#"{"delivery_date":"2026-11-28","lines":[{"bar":"B1"}]}"#,
        r#"{"delivery_date":"2026-11-28","lines":["2026-11-28"]}"#,
        r#"{"delivery_date":"2026-11-28","lines":[{"delivery_date":"2026-11-29"}]}"#,
        TWO_DATES,
    ] {
        assert_eq!(
            run_counted(DocKind::Proforma, model, &pro),
            (Err(RenderErr::Template), 0),
            "model {model:?}"
        );
    }
    // A valid call reaches compile exactly once.
    let (ok, calls) = run_counted(DocKind::Proforma, ONE_DATE, &pro);
    assert!(ok.is_ok());
    assert_eq!(calls, 1);

    // f. Compile errors pass through unchanged.
    for err in [
        RenderErr::Asset([7; 32]),
        RenderErr::Template,
        RenderErr::TooLarge,
    ] {
        assert_eq!(
            render_proforma(DocKind::Proforma, ONE_DATE, &pro, &Fails(err)),
            Err(err)
        );
    }
    // g. Output size.
    assert_eq!(
        render_proforma(DocKind::Proforma, ONE_DATE, &pro, &Len(0)),
        Err(RenderErr::Template)
    );
    assert_eq!(
        render_proforma(
            DocKind::Proforma,
            ONE_DATE,
            &pro,
            &Len(MAX_OUTPUT_BYTES + 1)
        ),
        Err(RenderErr::TooLarge)
    );
    let max = render_proforma(
        DocKind::Allotment,
        ONE_DATE,
        &template(DocKind::Allotment),
        &Len(MAX_OUTPUT_BYTES),
    );
    assert_eq!(max.map(|b| b.len()), Ok(MAX_OUTPUT_BYTES));
}

fn any_kind() -> impl Strategy<Value = DocKind> {
    prop_oneof![
        Just(DocKind::Do),
        Just(DocKind::Proforma),
        Just(DocKind::Allotment),
        Just(DocKind::PackingList),
        Just(DocKind::AuthorityLetter),
    ]
}

fn any_date() -> impl Strategy<Value = String> {
    "[0-9]{4}-[0-9]{2}-[0-9]{2}"
}

fn extras() -> impl Strategy<Value = Map<String, Value>> {
    prop::collection::btree_map(
        "x_[a-z]{1,8}",
        prop_oneof![
            any::<i64>().prop_map(Value::from),
            ".{0,12}".prop_map(Value::from),
            any::<bool>().prop_map(Value::from),
        ],
        0..4,
    )
    .prop_map(|m| m.into_iter().collect())
}

fn one_date_model() -> impl Strategy<Value = (String, Value)> {
    (any_date(), extras(), prop::collection::vec(extras(), 1..6)).prop_map(|(date, top, lines)| {
        let mut obj = top;
        obj.insert("delivery_date".into(), json!(date));
        let lines: Vec<Value> = lines
            .into_iter()
            .map(|mut l| {
                l.insert("delivery_date".into(), json!(date));
                Value::Object(l)
            })
            .collect();
        obj.insert("lines".into(), Value::Array(lines));
        (date, Value::Object(obj))
    })
}

proptest! {
    #[test]
    fn proforma_proptest_no_panic(
        model in prop_oneof![Just(String::new()), ".{0,64}", ".{0,4096}", one_date_model().prop_map(|(_, v)| v.to_string())],
        kind in any_kind(),
        tkind in any_kind(),
        body in proptest::option::of(".{0,64}"),
        assets in prop::collection::vec(any::<[u8; 32]>(), 0..4),
    ) {
        let mut t = Template::new(TemplateId::new(9), tkind, 1);
        t.body_typst = body;
        t.asset_shas = assets;
        match render_proforma(kind, &model, &t, &Det) {
            Ok(bytes) => prop_assert!(!bytes.is_empty() && bytes.len() <= MAX_OUTPUT_BYTES),
            Err(RenderErr::Template | RenderErr::Asset(_) | RenderErr::TooLarge) => {}
        }
    }

    #[test]
    fn proforma_proptest_one_date_ok_two_dates_refused(
        (date, model) in one_date_model(),
        other in any_date(),
        pick in any::<usize>(),
        allot in any::<bool>(),
    ) {
        let kind = if allot { DocKind::Allotment } else { DocKind::Proforma };
        let t = template(kind);
        let text = model.to_string();
        prop_assert_eq!(render_proforma(kind, &text, &t, &Det), Det.compile("#let m = json.decode(sys.inputs.model)\n= Proforma", &text, &t.asset_shas));
        prop_assume!(other != date);
        let mut two = model;
        if let Some(lines) = two.get_mut("lines").and_then(Value::as_array_mut) {
            let n = lines.len();
            if let Some(line) = lines.get_mut(pick % n) {
                line["delivery_date"] = json!(other);
            }
        }
        prop_assert_eq!(render_proforma(kind, &two.to_string(), &t, &Det), Err(RenderErr::Template));
    }
}
