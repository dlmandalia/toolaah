//! U1.29 tests for the sealed Typst world (M15). Everything sits in `mod
//! world` so `cargo nextest run -p toolaah-render -E 'test(/world/)'` selects
//! every test here.

mod world {
    use std::collections::HashMap;

    use proptest::prelude::*;
    use toolaah_ports::{DocKind, MockRender, Render, RenderErr, Template};
    use toolaah_render::world::{MAX_PDF_BYTES, TypstRenderer, check_size};
    use toolaah_types::TemplateId;

    const FONT: &[u8] = include_bytes!("fixtures/DejaVuSansMono.ttf");
    const LOGO: &[u8] = include_bytes!("fixtures/logo.svg");
    const LETTERHEAD: &[u8] = include_bytes!("fixtures/letterhead.png");
    const STAMP: &[u8] = include_bytes!("fixtures/stamp.jpg");
    const SIGNATURE: &[u8] = include_bytes!("fixtures/signature.png");
    const SIGNATURE_V2: &[u8] = include_bytes!("fixtures/signature_v2.png");

    // Asset set keys are trusted shas; the tests use fixed stand-ins.
    const SHA_LOGO: [u8; 32] = [1; 32];
    const SHA_LETTERHEAD: [u8; 32] = [2; 32];
    const SHA_STAMP: [u8; 32] = [3; 32];
    const SHA_SIGNATURE: [u8; 32] = [4; 32];
    const SHA_SIGNATURE_V2: [u8; 32] = [5; 32];
    const SHA_JUNK: [u8; 32] = [6; 32];
    const SHA_ABSENT: [u8; 32] = [7; 32];

    const LETTER_BODY: &str = "#set page(width: 120mm, height: 80mm)\n\
        #image(\"/assets/0\", width: 20mm)\n\
        #image(\"/assets/1\", width: 60mm)\n\
        #image(\"/assets/2\", width: 10mm)\n\
        #image(\"/assets/3\", width: 20mm)\n";

    const MODEL_BODY: &str = "#set text(font: \"DejaVu Sans Mono\")\n\
        #let m = json(\"/model.json\")\n\
        Vault: #m.vault";

    const MODEL: &str = r#"{"vault":"ZAVERI-01"}"#;

    fn assets() -> HashMap<[u8; 32], Vec<u8>> {
        HashMap::from([
            (SHA_LOGO, LOGO.to_vec()),
            (SHA_LETTERHEAD, LETTERHEAD.to_vec()),
            (SHA_STAMP, STAMP.to_vec()),
            (SHA_SIGNATURE, SIGNATURE.to_vec()),
            (SHA_SIGNATURE_V2, SIGNATURE_V2.to_vec()),
            (SHA_JUNK, b"not an image, just some bytes".to_vec()),
        ])
    }

    fn renderer() -> TypstRenderer {
        TypstRenderer::new(vec![FONT.to_vec()], assets())
    }

    fn template(ver: i32, body: Option<&str>, shas: &[[u8; 32]]) -> Template {
        let mut t = Template::new(TemplateId::new(1), DocKind::Do, ver);
        t.body_typst = body.map(str::to_owned);
        t.asset_shas = shas.to_vec();
        t
    }

    fn letter(ver: i32, signature: [u8; 32]) -> Template {
        template(
            ver,
            Some(LETTER_BODY),
            &[SHA_LOGO, SHA_LETTERHEAD, SHA_STAMP, signature],
        )
    }

    fn render_via<R: Render + ?Sized>(
        r: &R,
        model: &str,
        t: &Template,
    ) -> Result<Vec<u8>, RenderErr> {
        r.render(DocKind::Do, model, t)
    }

    #[test]
    fn at_fr_121_a() {
        let r = renderer();
        let port: &dyn Render = &r;
        let v1 = letter(1, SHA_SIGNATURE);

        let first = render_via(port, "{}", &v1).expect("v1 renders");
        assert!(first.starts_with(b"%PDF-"));
        let placed = r.placed_images("{}", &v1).expect("v1 compiles");
        assert_eq!(
            placed,
            vec![
                LOGO.to_vec(),
                LETTERHEAD.to_vec(),
                STAMP.to_vec(),
                SIGNATURE.to_vec()
            ]
        );

        // New version: same body, only the signature sha changes.
        let v2 = letter(v1.ver + 1, SHA_SIGNATURE_V2);
        assert_eq!(v2.body_typst, v1.body_typst);
        let second = render_via(port, "{}", &v2).expect("v2 renders");
        assert!(second.starts_with(b"%PDF-"));
        assert_ne!(second, first);
        let placed = r.placed_images("{}", &v2).expect("v2 compiles");
        assert_eq!(placed.len(), 4);
        assert_eq!(placed.last(), Some(&SIGNATURE_V2.to_vec()));

        // The old version still renders the old signature, byte for byte.
        let again = render_via(port, "{}", &v1).expect("v1 renders again");
        assert_eq!(again, first);
        let placed = r.placed_images("{}", &v1).expect("v1 compiles again");
        assert_eq!(placed.last(), Some(&SIGNATURE.to_vec()));
    }

    #[test]
    fn world_implements_port_against_mock() {
        let t = template(1, Some(MODEL_BODY), &[SHA_LOGO]);

        let mut mock = MockRender::new();
        mock.expect_render()
            .returning(|_, _, _| Ok(b"%PDF-mock".to_vec()));
        let ports: [&dyn Render; 2] = [&mock, &renderer()];
        for port in ports {
            let pdf = render_via(port, MODEL, &t).expect("renders through the port");
            assert!(pdf.starts_with(b"%PDF-"));
        }

        let r = renderer();
        let port: &dyn Render = &r;
        let pdf = render_via(port, MODEL, &t).expect("renders");
        // The fixture font is embedded, and output is deterministic.
        assert!(
            pdf.windows(b"DejaVuSansMono".len())
                .any(|w| w == b"DejaVuSansMono")
        );
        assert_eq!(render_via(port, MODEL, &t), Ok(pdf.clone()));
        assert_eq!(render_via(&renderer(), MODEL, &t), Ok(pdf));
        // The model field is what the body prints.
        let other = render_via(port, r#"{"vault":"OTHER-99"}"#, &t).expect("renders");
        assert_ne!(other, render_via(port, MODEL, &t).expect("renders"));
    }

    #[test]
    fn world_renderer_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TypstRenderer>();
    }

    #[test]
    fn world_errors_typed_zero_writes() {
        let tmp = std::env::temp_dir().join(format!("u1_29_world_{}.png", std::process::id()));
        std::fs::write(&tmp, LETTERHEAD).expect("temp file");
        let tmp_path = tmp.to_string_lossy().replace('\\', "/");

        let good = template(1, Some(MODEL_BODY), &[SHA_LOGO]);
        let fresh = renderer()
            .render(DocKind::Do, MODEL, &good)
            .expect("fresh good render");

        let three = [SHA_LOGO, SHA_LETTERHEAD, SHA_STAMP];
        let cases: Vec<(&str, String, Template, RenderErr)> = vec![
            (
                "no body",
                MODEL.into(),
                template(1, None, &[]),
                RenderErr::Template,
            ),
            (
                "syntax error",
                MODEL.into(),
                template(1, Some("#let = ("), &[]),
                RenderErr::Template,
            ),
            (
                "invalid model json",
                "{not json".into(),
                template(1, Some("#json(\"/model.json\")"), &[]),
                RenderErr::Template,
            ),
            (
                "asset index out of range",
                MODEL.into(),
                template(1, Some("#image(\"/assets/9\")"), &three),
                RenderErr::Template,
            ),
            (
                "package import",
                MODEL.into(),
                template(1, Some("#import \"@preview/x:0.1.0\": *"), &[]),
                RenderErr::Template,
            ),
            (
                "disk path",
                MODEL.into(),
                template(1, Some(&format!("#image(\"{tmp_path}\")")), &[]),
                RenderErr::Template,
            ),
            (
                "absent sha",
                MODEL.into(),
                template(1, Some("x"), &[SHA_LOGO, SHA_ABSENT, SHA_JUNK]),
                RenderErr::Asset(SHA_ABSENT),
            ),
            (
                "non-image bytes",
                MODEL.into(),
                template(1, Some("x"), &[SHA_LOGO, SHA_JUNK, SHA_ABSENT]),
                RenderErr::Asset(SHA_JUNK),
            ),
        ];

        let r = renderer();
        for (name, model, t, want) in cases {
            assert_eq!(r.render(DocKind::Do, &model, &t), Err(want), "case: {name}");
            assert_eq!(
                r.render(DocKind::Do, MODEL, &good),
                Ok(fresh.clone()),
                "after: {name}"
            );
        }
        std::fs::remove_file(&tmp).expect("remove temp file");

        assert_eq!(
            check_size(vec![0; MAX_PDF_BYTES + 1]),
            Err(RenderErr::TooLarge)
        );
        assert_eq!(
            check_size(vec![0; MAX_PDF_BYTES - 1]).map(|b| b.len()),
            Ok(MAX_PDF_BYTES - 1)
        );
        assert_eq!(MAX_PDF_BYTES, 10 * 1024 * 1024);
        assert_eq!(r.render(DocKind::Do, MODEL, &good), Ok(fresh));
    }

    fn body() -> impl Strategy<Value = String> {
        prop_oneof![
            any::<String>(),
            "#image\\(\"/assets/[0-9]\"\\)",
            "#json\\(\"/model.json\"\\)",
            "#read\\(\"/[a-z.]{0,12}\"\\)",
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]
        #[test]
        fn world_proptest_no_panic(
            body in body(),
            model in any::<String>(),
            bytes in proptest::collection::vec(any::<u8>(), 0..256),
            listed in proptest::collection::vec(0u8..3, 0..4),
        ) {
            let shas = [SHA_LOGO, [9; 32], SHA_ABSENT];
            let set = HashMap::from([(SHA_LOGO, LOGO.to_vec()), ([9; 32], bytes)]);
            let r = TypstRenderer::new(vec![FONT.to_vec()], set);
            let listed: Vec<[u8; 32]> = listed.iter().filter_map(|&i| shas.get(usize::from(i)).copied()).collect();
            let t = template(1, Some(&body), &listed);
            match r.render(DocKind::Do, &model, &t) {
                Ok(pdf) => prop_assert!(pdf.starts_with(b"%PDF-")),
                Err(RenderErr::Template | RenderErr::Asset(_) | RenderErr::TooLarge) => {}
            }
        }
    }
}
