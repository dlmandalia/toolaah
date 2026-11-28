//! U1.33 (M15): DO pack: packing list, authority letter, four-part pack check (FR-118).
//! Every test name contains `pack`, so `-E 'test(/pack/)'` selects them all.
//! All names, digits and ID bytes below are invented.

use std::cell::{Cell, RefCell};

use proptest::prelude::*;
use toolaah_ports::{DocKind, MockRender, Render, RenderErr, Template};
use toolaah_render::pack::{
    AssetLookup, MAX_OUTPUT_BYTES, PackCompile, PackErr, PackInput, PackPart, PartRef,
    assemble_pack, render_pack_doc,
};
use toolaah_types::TemplateId;

const BODY: &str = "#let m = json(bytes(sys.inputs.model))\n= Doc #m.do_no\n";
const LETTERHEAD: [u8; 32] = [0x11; 32];
const DO_SHA: [u8; 32] = [0xd0; 32];
const PL_SHA: [u8; 32] = [0xa1; 32];
const AL_SHA: [u8; 32] = [0xa2; 32];
const ID_SHA: [u8; 32] = [0x1d; 32];
/// Made-up stand-in for a collector ID image: a few fixed bytes, not a document.
const FAKE_ID_IMAGE: &[u8] = b"FAKE-ID-IMAGE";

const PACKING_LIST: &str = r#"{"do_no":"DO-0001","invoice_no":"INV-0001","bars":[{"bar_no":"B-1","weight":"10000000"},{"bar_no":"B-2","weight":"-5"}]}"#;
const AUTHORITY: &str = r#"{"do_no":"DO-0001","party_name":"Example Traders","collector_name":"Test Collector","collector_id_last4":"0000"}"#;

/// Fake compile seam: counts calls, records the source and model it saw,
/// and returns `out_len` bytes or the configured error.
struct Fake {
    out_len: usize,
    err: Option<RenderErr>,
    calls: Cell<usize>,
    seen: RefCell<Option<(String, String)>>,
}

impl Fake {
    fn new(out_len: usize) -> Fake {
        Fake {
            out_len,
            err: None,
            calls: Cell::new(0),
            seen: RefCell::new(None),
        }
    }
}

impl PackCompile for Fake {
    fn compile(
        &self,
        source: &str,
        model: &str,
        assets: &[[u8; 32]],
    ) -> Result<Vec<u8>, RenderErr> {
        self.calls.set(self.calls.get() + 1);
        *self.seen.borrow_mut() = Some((source.to_owned(), model.to_owned()));
        if let Some(err) = self.err {
            return Err(err);
        }
        let seed = source.len() ^ model.len() ^ assets.len();
        Ok((0..self.out_len).map(|i| (i ^ seed) as u8).collect())
    }
}

/// Stateless seam for the mock test (the mock's closure must be `Send`).
struct Echo;

impl PackCompile for Echo {
    fn compile(
        &self,
        source: &str,
        model: &str,
        _assets: &[[u8; 32]],
    ) -> Result<Vec<u8>, RenderErr> {
        Ok([source.as_bytes(), model.as_bytes()].concat())
    }
}

/// Collector ID store: knows one sha.
struct Ids(Option<[u8; 32]>);

impl AssetLookup for Ids {
    fn lookup(&self, sha: &[u8; 32]) -> Option<&[u8]> {
        (self.0 == Some(*sha)).then_some(FAKE_ID_IMAGE)
    }
}

fn template(kind: DocKind) -> Template {
    let mut t = Template::new(TemplateId::new(7), kind, 1);
    t.body_typst = Some(BODY.to_owned());
    t.asset_shas = vec![LETTERHEAD];
    t
}

fn full_input() -> PackInput<'static> {
    PackInput {
        do_doc: Some(PartRef {
            sha: DO_SHA,
            bytes: Some(b"%PDF-do"),
        }),
        packing_list: Some(PartRef {
            sha: PL_SHA,
            bytes: Some(b"%PDF-pl"),
        }),
        authority_letter: Some(PartRef {
            sha: AL_SHA,
            bytes: None,
        }),
        collector_id: Some(PartRef {
            sha: ID_SHA,
            bytes: None,
        }),
    }
}

/// Renders and checks the inputs are unchanged afterwards (zero writes).
fn rendered(kind: DocKind, model: &str, t: &Template, seam: &Fake) -> Result<Vec<u8>, RenderErr> {
    let (model_before, t_before) = (model.to_owned(), t.clone());
    let out = render_pack_doc(kind, model, t, seam);
    assert_eq!(model, model_before, "render changed the model");
    assert_eq!(*t, t_before, "render changed the template");
    out
}

/// Assembles and checks the input is unchanged afterwards (zero writes).
fn assembled(input: &PackInput<'_>, ids: &Ids) -> Result<Vec<(PackPart, [u8; 32])>, PackErr> {
    let before = *input;
    let out =
        assemble_pack(input, ids).map(|p| p.parts().iter().map(|(k, r)| (*k, r.sha)).collect());
    assert_eq!(*input, before, "assemble changed its input");
    out
}

/// AT-FR-118-a: pack = 4 parts in fixed order; a missing part blocks.
#[test]
fn at_fr_118_a_pack() {
    let ids = Ids(Some(ID_SHA));
    assert_eq!(
        assembled(&full_input(), &ids),
        Ok(vec![
            (PackPart::Do, DO_SHA),
            (PackPart::PackingList, PL_SHA),
            (PackPart::AuthorityLetter, AL_SHA),
            (PackPart::CollectorId, ID_SHA),
        ])
    );
    let pack = assemble_pack(&full_input(), &ids);
    assert_eq!(pack.map(|p| p.parts().len()), Ok(4));

    let mut no_do = full_input();
    no_do.do_doc = None;
    assert_eq!(assembled(&no_do, &ids), Err(PackErr::Missing(PackPart::Do)));
    let mut no_pl = full_input();
    no_pl.packing_list = None;
    assert_eq!(
        assembled(&no_pl, &ids),
        Err(PackErr::Missing(PackPart::PackingList))
    );
    let mut no_al = full_input();
    no_al.authority_letter = None;
    assert_eq!(
        assembled(&no_al, &ids),
        Err(PackErr::Missing(PackPart::AuthorityLetter))
    );
    let mut no_id = full_input();
    no_id.collector_id = None;
    assert_eq!(
        assembled(&no_id, &ids),
        Err(PackErr::Missing(PackPart::CollectorId))
    );

    // Several missing: the first in the fixed order is named.
    assert_eq!(
        assembled(&PackInput::default(), &ids),
        Err(PackErr::Missing(PackPart::Do))
    );
}

#[test]
fn pack_implements_port_against_mock() {
    let mut mock = MockRender::new();
    mock.expect_render()
        .returning(|kind, model, t| render_pack_doc(kind, model, t, &Echo));
    let port: &dyn Render = &mock;

    let pl = template(DocKind::PackingList);
    let al = template(DocKind::AuthorityLetter);
    let cases = [
        (DocKind::PackingList, PACKING_LIST, &pl),
        (DocKind::AuthorityLetter, AUTHORITY, &al),
        (DocKind::PackingList, "{}", &pl),
    ];
    for (kind, model, t) in cases {
        let direct = render_pack_doc(kind, model, t, &Echo);
        assert_eq!(port.render(kind, model, t), direct);
    }
    assert!(render_pack_doc(DocKind::PackingList, PACKING_LIST, &pl, &Echo).is_ok());
    assert!(render_pack_doc(DocKind::AuthorityLetter, AUTHORITY, &al, &Echo).is_ok());
    assert_eq!(
        render_pack_doc(DocKind::PackingList, "{}", &pl, &Echo),
        Err(RenderErr::Template)
    );
}

#[test]
fn pack_errors_typed_zero_writes() {
    let pl = template(DocKind::PackingList);
    let al = template(DocKind::AuthorityLetter);

    // Req 4: kind and template checks never reach the seam.
    for kind in [DocKind::Do, DocKind::Proforma, DocKind::Allotment] {
        let seam = Fake::new(8);
        assert_eq!(
            rendered(kind, PACKING_LIST, &template(kind), &seam),
            Err(RenderErr::Template)
        );
        assert_eq!(seam.calls.get(), 0, "seam called for wrong kind");
    }
    let seam = Fake::new(8);
    assert_eq!(
        rendered(DocKind::PackingList, PACKING_LIST, &al, &seam),
        Err(RenderErr::Template)
    );
    assert_eq!(
        seam.calls.get(),
        0,
        "seam called for mismatched template.kind"
    );
    let mut no_body = template(DocKind::PackingList);
    no_body.body_typst = None;
    assert_eq!(
        rendered(DocKind::PackingList, PACKING_LIST, &no_body, &seam),
        Err(RenderErr::Template)
    );
    assert_eq!(seam.calls.get(), 0, "seam called for body_typst: None");

    // Req 5: strict model shapes.
    let bad_pl = [
        "not json",
        "",
        "[]",
        r#"{"invoice_no":"I","bars":[{"bar_no":"B","weight":"1"}]}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[{"bar_no":"B","weight":"1"}],"extra":"x"}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[{"bar_no":"B","weight":"1","note":"x"}]}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[]}"#,
        r#"{"do_no":"","invoice_no":"I","bars":[{"bar_no":"B","weight":"1"}]}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[{"bar_no":"","weight":"1"}]}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[{"bar_no":"B","weight":"1.5"}]}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[{"bar_no":"B","weight":"+1"}]}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[{"bar_no":"B","weight":""}]}"#,
        r#"{"do_no":"D","invoice_no":"I","bars":[{"bar_no":"B","weight":1}]}"#,
        r#"{"do_no":1,"invoice_no":"I","bars":[{"bar_no":"B","weight":"1"}]}"#,
    ];
    // A weight outside i64 (twenty nines).
    let overflow = format!(
        r#"{{"do_no":"D","invoice_no":"I","bars":[{{"bar_no":"B","weight":"{}"}}]}}"#,
        "9".repeat(20)
    );
    for model in bad_pl.iter().copied().chain([overflow.as_str()]) {
        let seam = Fake::new(8);
        assert_eq!(
            rendered(DocKind::PackingList, model, &pl, &seam),
            Err(RenderErr::Template),
            "{model}"
        );
        assert_eq!(seam.calls.get(), 0, "seam called for bad model {model}");
    }
    let bad_al = [
        // A full 12-digit number is refused (FR-90: Aadhaar last-4 only).
        r#"{"do_no":"D","party_name":"P","collector_name":"C","collector_id_last4":"123412341234"}"#,
        r#"{"do_no":"D","party_name":"P","collector_name":"C","collector_id_last4":"123"}"#,
        r#"{"do_no":"D","party_name":"P","collector_name":"C","collector_id_last4":"12a4"}"#,
        r#"{"do_no":"D","party_name":"P","collector_name":"C","collector_id_last4":1234}"#,
        r#"{"do_no":"D","party_name":"P","collector_name":"","collector_id_last4":"1234"}"#,
        r#"{"do_no":"D","party_name":"P","collector_name":"C"}"#,
        // Unknown key: a full ID cannot slip in under another name.
        r#"{"do_no":"D","party_name":"P","collector_name":"C","collector_id_last4":"1234","id_full":"123412341234"}"#,
    ];
    for model in bad_al {
        let seam = Fake::new(8);
        assert_eq!(
            rendered(DocKind::AuthorityLetter, model, &al, &seam),
            Err(RenderErr::Template),
            "{model}"
        );
        assert_eq!(seam.calls.get(), 0, "seam called for bad model {model}");
    }
    // A packing list model is not an authority letter model, and back.
    assert_eq!(
        rendered(DocKind::AuthorityLetter, PACKING_LIST, &al, &Fake::new(8)),
        Err(RenderErr::Template)
    );
    assert_eq!(
        rendered(DocKind::PackingList, AUTHORITY, &pl, &Fake::new(8)),
        Err(RenderErr::Template)
    );

    // Req 2: a missing template asset from the seam comes back unchanged.
    let mut seam = Fake::new(8);
    seam.err = Some(RenderErr::Asset(LETTERHEAD));
    assert_eq!(
        rendered(DocKind::PackingList, PACKING_LIST, &pl, &seam),
        Err(RenderErr::Asset(LETTERHEAD))
    );

    // Req 7: over the cap.
    let seam = Fake::new(MAX_OUTPUT_BYTES + 1);
    assert_eq!(
        rendered(DocKind::AuthorityLetter, AUTHORITY, &al, &seam),
        Err(RenderErr::TooLarge)
    );

    // Req 9: missing collector ID asset carries the same sha.
    let input = full_input();
    assert_eq!(
        assembled(&input, &Ids(None)),
        Err(PackErr::Render(RenderErr::Asset(ID_SHA)))
    );
    assert_eq!(
        assembled(&input, &Ids(Some(DO_SHA))),
        Err(PackErr::Render(RenderErr::Asset(ID_SHA)))
    );
    let mut no_pl = full_input();
    no_pl.packing_list = None;
    assert_eq!(
        assembled(&no_pl, &Ids(None)),
        Err(PackErr::Missing(PackPart::PackingList))
    );

    // Req 10: error Debug output names no identity data.
    let text = format!(
        "{:?} {:?} {:?}",
        PackErr::Render(RenderErr::Asset(ID_SHA)),
        PackErr::Missing(PackPart::CollectorId),
        render_pack_doc(
            DocKind::AuthorityLetter,
            AUTHORITY,
            &al,
            &Fake::new(MAX_OUTPUT_BYTES + 1)
        ),
    );
    for secret in ["Test Collector", "0000", "FAKE-ID-IMAGE"] {
        assert!(!text.contains(secret), "{secret} leaked into {text}");
    }
    // Part refs do not print the ID image bytes either.
    let id_ref = PartRef {
        sha: ID_SHA,
        bytes: Some(FAKE_ID_IMAGE),
    };
    assert!(!format!("{id_ref:?}").contains("70, 65, 75, 69"));
}

#[test]
fn pack_data_not_markup() {
    let model = r##"{"do_no":"#set page(width: 1pt)","party_name":"] #panic() [","collector_name":"\" + sys.inputs + \"","collector_id_last4":"4321"}"##;
    let al = template(DocKind::AuthorityLetter);
    let seam = Fake::new(8);
    assert!(rendered(DocKind::AuthorityLetter, model, &al, &seam).is_ok());
    let seen = seam.seen.borrow().clone();
    assert_eq!(seen, Some((BODY.to_owned(), model.to_owned())));

    let pl_model = r##"{"do_no":"]","invoice_no":"#import \"x.typ\"","bars":[{"bar_no":"#{1+1}","weight":"1"}]}"##;
    let pl = template(DocKind::PackingList);
    let seam = Fake::new(8);
    assert!(rendered(DocKind::PackingList, pl_model, &pl, &seam).is_ok());
    assert_eq!(
        seam.seen.borrow().as_ref().map(|(s, _)| s.as_str()),
        Some(BODY)
    );
}

#[test]
fn pack_size_cap_boundary() {
    assert_eq!(MAX_OUTPUT_BYTES, 10 * 1024 * 1024);
    let pl = template(DocKind::PackingList);
    let at_cap = rendered(
        DocKind::PackingList,
        PACKING_LIST,
        &pl,
        &Fake::new(MAX_OUTPUT_BYTES),
    );
    assert_eq!(at_cap.map(|b| b.len()), Ok(MAX_OUTPUT_BYTES));
    let over = rendered(
        DocKind::PackingList,
        PACKING_LIST,
        &pl,
        &Fake::new(MAX_OUTPUT_BYTES + 1),
    );
    assert_eq!(over, Err(RenderErr::TooLarge));
}

#[test]
fn pack_deterministic() {
    for (kind, model) in [
        (DocKind::PackingList, PACKING_LIST),
        (DocKind::AuthorityLetter, AUTHORITY),
        (DocKind::AuthorityLetter, "{"),
    ] {
        let t = template(kind);
        assert_eq!(
            render_pack_doc(kind, model, &t, &Fake::new(64)),
            render_pack_doc(kind, model, &t, &Fake::new(64))
        );
    }
    let ids = Ids(Some(ID_SHA));
    assert_eq!(
        assemble_pack(&full_input(), &ids),
        assemble_pack(&full_input(), &ids)
    );
    assert_eq!(
        assemble_pack(&full_input(), &Ids(None)),
        assemble_pack(&full_input(), &Ids(None))
    );
}

const KINDS: [DocKind; 5] = [
    DocKind::Do,
    DocKind::Proforma,
    DocKind::Allotment,
    DocKind::PackingList,
    DocKind::AuthorityLetter,
];

fn model_text() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        Just(PACKING_LIST.to_owned()),
        Just(AUTHORITY.to_owned()),
        ("[0-9]{0,13}", "[ -~]{0,8}").prop_map(|(id, name)| format!(
            r#"{{"do_no":"D","party_name":"P","collector_name":{name:?},"collector_id_last4":"{id}"}}"#
        )),
        ("-?[0-9]{0,21}", "[ -~]{0,8}").prop_map(|(w, bar)| format!(
            r#"{{"do_no":"D","invoice_no":"I","bars":[{{"bar_no":{bar:?},"weight":"{w}"}}]}}"#
        )),
    ]
}

fn out_len() -> impl Strategy<Value = usize> {
    prop_oneof![0..64usize, (MAX_OUTPUT_BYTES - 1)..=(MAX_OUTPUT_BYTES + 1)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn pack_proptest_no_panic(
        model in model_text(),
        kind in 0..5usize,
        t_kind in 0..5usize,
        body in proptest::option::of(any::<String>()),
        assets in proptest::collection::vec(any::<[u8; 32]>(), 0..4),
        len in out_len(),
        seam_err in proptest::option::of(prop_oneof![
            Just(RenderErr::Template),
            any::<[u8; 32]>().prop_map(RenderErr::Asset),
            Just(RenderErr::TooLarge),
        ]),
        present in proptest::array::uniform4(any::<bool>()),
        id_known in any::<bool>(),
    ) {
        let kind = KINDS.get(kind).copied().unwrap_or(DocKind::Do);
        let t_kind = KINDS.get(t_kind).copied().unwrap_or(DocKind::Do);
        let mut t = Template::new(TemplateId::new(1), t_kind, 1);
        t.body_typst = body;
        t.asset_shas = assets;
        let mut seam = Fake::new(len);
        seam.err = seam_err;
        match rendered(kind, &model, &t, &seam) {
            Ok(bytes) => prop_assert!(bytes.len() <= MAX_OUTPUT_BYTES),
            Err(RenderErr::Template | RenderErr::TooLarge | RenderErr::Asset(_)) => {}
        }

        let part = |on: bool, sha| on.then_some(PartRef { sha, bytes: None });
        let input = PackInput {
            do_doc: part(present[0], DO_SHA),
            packing_list: part(present[1], PL_SHA),
            authority_letter: part(present[2], AL_SHA),
            collector_id: part(present[3], ID_SHA),
        };
        let ids = Ids(id_known.then_some(ID_SHA));
        match assembled(&input, &ids) {
            Ok(parts) => prop_assert_eq!(parts.len(), 4),
            Err(PackErr::Missing(_)) => prop_assert!(present.contains(&false)),
            Err(PackErr::Render(err)) => prop_assert_eq!(err, RenderErr::Asset(ID_SHA)),
        }
    }
}
