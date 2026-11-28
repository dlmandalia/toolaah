//! U1.30 M15 DO document tests (FR-100, AT-FR-100-a; 03-hld-modules §2 M15).

mod sha256;

use std::sync::Arc;

use proptest::prelude::*;
use toolaah_ports::{DocKind, MockRender, Render, RenderErr, Template};
use toolaah_render::do_doc::{DoDoc, MAX_PDF_BYTES, cap_output};
use toolaah_types::TemplateId;

const FONT: &[u8] = include_bytes!("fixtures/LibertinusSerif-Regular.otf");
const STAMP: &[u8] = include_bytes!("fixtures/stamp.svg");
const FIXTURE_TEMPLATE: &str = include_str!("fixtures/do.typ");

/// sha256 of `fixtures/stamp.svg`.
const STAMP_SHA: [u8; 32] = [
    0xdc, 0x71, 0x68, 0x28, 0x1e, 0xf0, 0x9f, 0x2f, 0xc6, 0x48, 0x15, 0xd4, 0x96, 0x29, 0x6c, 0x58,
    0xe9, 0x37, 0x43, 0x80, 0x33, 0x07, 0xa0, 0xce, 0x6d, 0x61, 0x07, 0x69, 0xc0, 0xc6, 0x75, 0x28,
];

const FIXTURE_MODEL: &str = r#"{"invoice_no":"GST/26-27/77","party":"Acme Bullion"}"#;

const MISSING_A: [u8; 32] = [0xaa; 32];
const MISSING_B: [u8; 32] = [0xbb; 32];

fn do_doc() -> DoDoc {
    DoDoc::new(vec![FONT.to_vec()], vec![(STAMP_SHA, STAMP.to_vec())])
}

fn template(kind: DocKind, body: Option<&str>) -> Template {
    let mut t = Template::new(TemplateId::new(1), kind, 1);
    t.body_typst = body.map(str::to_owned);
    t
}

fn fixture_template() -> Template {
    let mut t = template(DocKind::Do, Some(FIXTURE_TEMPLATE));
    t.asset_shas = vec![STAMP_SHA];
    t
}

fn assert_body(do_no: &str, invoice_no: &str) -> String {
    format!(
        "#import \"/do_doc.typ\": do_no, invoice_no\n\
         #assert.eq(do_no, {})\n\
         #assert.eq(invoice_no, {})\n\
         DO #do_no for #invoice_no\n",
        typst_str(do_no),
        typst_str(invoice_no)
    )
}

/// A Typst string literal for `s` (test-side only; the renderer never builds source).
fn typst_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A JSON string literal for `s`.
fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn assert_pdf(out: &Result<Vec<u8>, RenderErr>) {
    match out {
        Ok(bytes) => assert!(bytes.starts_with(b"%PDF-"), "not a PDF"),
        Err(e) => panic!("expected Ok PDF, got {e:?}"),
    }
}

#[test]
fn do_doc_fixture_stamp_sha_matches() {
    assert_eq!(sha256::sha256(b"abc")[..4], [0xba, 0x78, 0x16, 0xbf]);
    assert_eq!(sha256::sha256(STAMP), STAMP_SHA);
    let hex: String = STAMP_SHA.iter().map(|b| format!("{b:02x}")).collect();
    assert!(FIXTURE_TEMPLATE.contains(&format!("/assets/{hex}")));
}

#[test]
fn do_doc_at_fr_100_a() {
    let r = do_doc();
    let model = r#"{"invoice_no":"GST/26-27/77"}"#;

    let ok = r.render(
        DocKind::Do,
        model,
        &template(DocKind::Do, Some(&assert_body("77", "GST/26-27/77"))),
    );
    assert_pdf(&ok);

    let wrong = r.render(
        DocKind::Do,
        model,
        &template(DocKind::Do, Some(&assert_body("78", "GST/26-27/77"))),
    );
    assert_eq!(wrong, Err(RenderErr::Template));

    // Format changed in Settings: the formatted DO no. arrives as `do_no` and is used as given.
    let formatted = r.render(
        DocKind::Do,
        r#"{"invoice_no":"GST/26-27/77","do_no":"DO-27/0077"}"#,
        &template(
            DocKind::Do,
            Some(&assert_body("DO-27/0077", "GST/26-27/77")),
        ),
    );
    assert_pdf(&formatted);

    // `do_no: null` falls back to the invoice's running number; no `/` keeps the whole value.
    assert_pdf(&r.render(
        DocKind::Do,
        r#"{"invoice_no":"GST/26-27/77","do_no":null}"#,
        &template(DocKind::Do, Some(&assert_body("77", "GST/26-27/77"))),
    ));
    assert_pdf(&r.render(
        DocKind::Do,
        r#"{"invoice_no":"INV77"}"#,
        &template(DocKind::Do, Some(&assert_body("INV77", "INV77"))),
    ));
}

#[test]
fn do_doc_implements_port_against_mock() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<DoDoc>();

    let real = Arc::new(do_doc());
    let delegate = Arc::clone(&real);
    let mut mock = MockRender::new();
    mock.expect_render()
        .returning(move |kind, model, t| delegate.render(kind, model, t));
    let port: &dyn Render = &mock;

    let good = fixture_template();
    let direct = real.render(DocKind::Do, FIXTURE_MODEL, &good);
    let via_port = port.render(DocKind::Do, FIXTURE_MODEL, &good);
    assert_pdf(&direct);
    assert_pdf(&via_port);
    assert_eq!(
        direct.as_ref().map(Vec::len),
        via_port.as_ref().map(Vec::len)
    );

    let bad = template(DocKind::Do, None);
    assert_eq!(
        real.render(DocKind::Do, FIXTURE_MODEL, &bad),
        port.render(DocKind::Do, FIXTURE_MODEL, &bad)
    );
    assert_eq!(
        port.render(DocKind::Do, FIXTURE_MODEL, &bad),
        Err(RenderErr::Template)
    );

    // Bytes that are not a font are skipped; missing glyphs are warnings, not errors.
    let junk_font = DoDoc::new(
        vec![b"not a font".to_vec()],
        vec![(STAMP_SHA, STAMP.to_vec())],
    );
    assert_pdf(&junk_font.render(DocKind::Do, FIXTURE_MODEL, &good));
}

#[test]
fn do_doc_errors_typed_zero_writes() {
    let r = do_doc();
    let good = fixture_template();
    let check = |kind: DocKind, model: &str, t: &Template, want: RenderErr| {
        assert_eq!(r.render(kind, model, t), Err(want), "model {model}");
        assert_pdf(&r.render(DocKind::Do, FIXTURE_MODEL, &good));
    };
    let body = Some(FIXTURE_TEMPLATE);

    check(DocKind::Proforma, FIXTURE_MODEL, &good, RenderErr::Template);
    let mut wrong_kind = good.clone();
    wrong_kind.kind = DocKind::Proforma;
    check(DocKind::Do, FIXTURE_MODEL, &wrong_kind, RenderErr::Template);
    check(
        DocKind::Do,
        FIXTURE_MODEL,
        &template(DocKind::Do, None),
        RenderErr::Template,
    );

    let mut one_missing = fixture_template();
    one_missing.asset_shas = vec![STAMP_SHA, MISSING_A];
    check(
        DocKind::Do,
        FIXTURE_MODEL,
        &one_missing,
        RenderErr::Asset(MISSING_A),
    );
    let mut two_missing = fixture_template();
    two_missing.asset_shas = vec![MISSING_B, STAMP_SHA, MISSING_A];
    check(
        DocKind::Do,
        FIXTURE_MODEL,
        &two_missing,
        RenderErr::Asset(MISSING_B),
    );

    check(
        DocKind::Do,
        FIXTURE_MODEL,
        &template(DocKind::Do, Some("#let x = (")),
        RenderErr::Template,
    );
    for path in ["/etc/passwd", "../x", "/model.jsonx", "/assets/00"] {
        let read = format!("#read(\"{path}\")");
        check(
            DocKind::Do,
            FIXTURE_MODEL,
            &template(DocKind::Do, Some(&read)),
            RenderErr::Template,
        );
    }
    // An asset the DoDoc holds but the template does not list is not served.
    let unlisted = template(DocKind::Do, body);
    check(DocKind::Do, FIXTURE_MODEL, &unlisted, RenderErr::Template);

    let bad_models = [
        "not json",
        "",
        r#"["GST/26-27/77"]"#,
        r#""GST/26-27/77""#,
        r#"{}"#,
        r#"{"invoice_no":""}"#,
        r#"{"invoice_no":"   "}"#,
        r#"{"invoice_no":77}"#,
        r#"{"invoice_no":null}"#,
        r#"{"invoice_no":"GST/26-27/"}"#,
        r#"{"invoice_no":"GST/26-27/77","do_no":""}"#,
        r#"{"invoice_no":"GST/26-27/77","do_no":5}"#,
    ];
    for model in bad_models {
        check(DocKind::Do, model, &good, RenderErr::Template);
        // The check runs even when the template never reads the model.
        check(
            DocKind::Do,
            model,
            &template(DocKind::Do, Some("Hello")),
            RenderErr::Template,
        );
    }

    assert_eq!(
        cap_output(vec![0; MAX_PDF_BYTES + 1]),
        Err(RenderErr::TooLarge)
    );
    assert_eq!(
        cap_output(vec![0; MAX_PDF_BYTES]).map(|v| v.len()),
        Ok(MAX_PDF_BYTES)
    );
    assert_eq!(MAX_PDF_BYTES, 10 * 1024 * 1024);
}

#[test]
fn do_doc_model_is_data_not_markup() {
    let r = do_doc();
    let invoice = "#panic(\"x\")]/77";
    let model = format!("{{\"invoice_no\":{}}}", json_str(invoice));
    let body = format!(
        "#import \"/do_doc.typ\": do_no, invoice_no\n\
         Invoice: #invoice_no\n\
         #assert.eq(do_no, \"77\")\n\
         #assert.eq(invoice_no, {})\n",
        typst_str(invoice)
    );
    assert_pdf(&r.render(DocKind::Do, &model, &template(DocKind::Do, Some(&body))));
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

fn any_model() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        (any::<String>(), proptest::option::of(any::<String>())).prop_map(|(inv, d)| match d {
            Some(d) => format!(
                "{{\"invoice_no\":{},\"do_no\":{}}}",
                json_str(&inv),
                json_str(&d)
            ),
            None => format!("{{\"invoice_no\":{}}}", json_str(&inv)),
        }),
    ]
}

fn is_typed(out: &Result<Vec<u8>, RenderErr>) -> bool {
    matches!(
        out,
        Ok(_) | Err(RenderErr::Template | RenderErr::Asset(_) | RenderErr::TooLarge)
    )
}

proptest! {
    // No regression file: it would land outside this unit's owned paths.
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn do_doc_proptest_no_panic(
        kind in any_kind(),
        body in proptest::option::of(any::<String>()),
        model in any_model(),
        shas in proptest::collection::vec(any::<[u8; 32]>(), 0..3),
        invoice in "[ -~]{1,24}",
    ) {
        let r = do_doc();
        let mut t = template(kind, body.as_deref());
        t.asset_shas = shas;
        prop_assert!(is_typed(&r.render(kind, &model, &t)));
        prop_assert!(is_typed(&r.render(DocKind::Do, &model, &t)));

        if !invoice.trim().is_empty() && !invoice.ends_with('/') {
            let expected = invoice.rsplit('/').next().unwrap_or(&invoice);
            let model = format!("{{\"invoice_no\":{}}}", json_str(&invoice));
            let t = template(DocKind::Do, Some(&assert_body(expected, &invoice)));
            let out = r.render(DocKind::Do, &model, &t);
            prop_assert!(out.is_ok(), "invoice {:?} gave {:?}", invoice, out.err());
        }
    }
}
