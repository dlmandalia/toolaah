//! U1.38 M17 `TemplateStore` tests: AT-FR-119-a, AT-FR-121-a, port and error paths.
//! Every test sits in `mod templates` so `cargo nextest -E 'test(/templates/)'` selects it.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so the mock fires
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod templates {
    use std::sync::Arc;

    use toolaah_ports::{DocKind, ErrorCode, Template, TemplateStore};
    use toolaah_types::{IssuerId, TemplateId, VaultId};
    use toolaah_vault::templates::{TemplateDraft, TemplateRepo};

    /// Stands in for the SHA-256 of `inputs/Religo-Logo.svg`, which is not in the
    /// repo yet; the real hash is pinned when the file is seeded (U1.93).
    const RELIGO_LOGO_SHA256: [u8; 32] = [0x11; 32];
    const LETTERHEAD_SHA256: [u8; 32] = [0x22; 32];
    const STAMP_SHA256: [u8; 32] = [0x33; 32];
    const STAMP_V2_SHA256: [u8; 32] = [0x34; 32];
    const SIGNATURE_SHA256: [u8; 32] = [0x44; 32];

    const RELIGO: IssuerId = IssuerId::new(1);

    fn draft(vault: Option<VaultId>, issuer: Option<IssuerId>, body: &str) -> TemplateDraft {
        let mut d = TemplateDraft::new(DocKind::Do, vault, issuer);
        d.body_typst = Some(body.to_owned());
        d
    }

    fn ok<T>(r: Result<T, toolaah_ports::Error>) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("unexpected error: {e}"),
        }
    }

    fn err_code<T: std::fmt::Debug>(r: Result<T, toolaah_ports::Error>) -> ErrorCode {
        match r {
            Ok(v) => panic!("expected an error, got {v:?}"),
            Err(e) => e.code,
        }
    }

    #[test]
    fn at_fr_119_a() {
        let repo = TemplateRepo::new();
        let v1 = Some(VaultId::new(1));
        let v2 = Some(VaultId::new(2));
        let issuer = Some(RELIGO);

        let a = ok(repo.append(draft(v1, issuer, "vault-1 body"), None));
        let b = ok(repo.append(draft(v2, issuer, "vault-2 body"), None));
        assert_eq!((a.ver, b.ver), (1, 1));
        assert_ne!(a.id, b.id);

        let got1 = ok(repo.active(DocKind::Do, v1, issuer));
        let got2 = ok(repo.active(DocKind::Do, v2, issuer));
        assert_eq!(got1.body_typst.as_deref(), Some("vault-1 body"));
        assert_eq!(got2.body_typst.as_deref(), Some("vault-2 body"));

        let edited = ok(repo.append(draft(v1, issuer, "vault-1 body edited"), Some(1)));
        assert_eq!(edited.ver, 2);
        let active1 = ok(repo.active(DocKind::Do, v1, issuer));
        assert_eq!(active1.ver, 2);
        assert_eq!(active1.body_typst.as_deref(), Some("vault-1 body edited"));

        let old1 = ok(repo.version(DocKind::Do, v1, issuer, 1));
        assert_eq!(old1, a);
        assert_eq!(old1.body_typst.as_deref(), Some("vault-1 body"));

        assert_eq!(ok(repo.active(DocKind::Do, v2, issuer)), b);
        assert_eq!(
            err_code(repo.version(DocKind::Do, v2, issuer, 2)),
            ErrorCode::NotFound
        );
    }

    #[test]
    fn at_fr_121_a() {
        // Issuer "Religo Ventures LLP", id 1.
        let repo = TemplateRepo::new();
        let issuer = Some(RELIGO);
        let assets = vec![
            RELIGO_LOGO_SHA256,
            LETTERHEAD_SHA256,
            STAMP_SHA256,
            SIGNATURE_SHA256,
        ];

        let mut d1 = draft(None, issuer, "religo do");
        d1.asset_shas = assets.clone();
        let t1 = ok(repo.append(d1, None));
        assert_eq!(t1.ver, 1);
        assert_eq!(
            ok(repo.active(DocKind::Do, None, issuer)).asset_shas,
            assets
        );

        let assets_v2 = vec![
            RELIGO_LOGO_SHA256,
            LETTERHEAD_SHA256,
            STAMP_V2_SHA256,
            SIGNATURE_SHA256,
        ];
        let mut d2 = draft(None, issuer, "religo do");
        d2.asset_shas = assets_v2.clone();
        let t2 = ok(repo.append(d2, Some(1)));
        assert_eq!(t2.ver, 2);

        let active = ok(repo.active(DocKind::Do, None, issuer));
        assert_eq!(active.ver, 2);
        assert_eq!(active.asset_shas, assets_v2);

        // An old DO pinned to ver 1 still resolves the original four assets.
        let pinned = ok(repo.version(DocKind::Do, None, issuer, 1));
        assert_eq!(pinned.asset_shas, assets);
        assert_eq!(pinned, t1);
    }

    mockall::mock! {
        pub TemplateStore {}
        impl TemplateStore for TemplateStore {
            fn active(
                &self,
                kind: DocKind,
                vault_id: Option<VaultId>,
                issuer_id: Option<IssuerId>,
            ) -> Result<Template, toolaah_ports::Error>;
        }
    }

    /// A caller that only knows the port.
    fn active_ver_and_body(
        store: &dyn TemplateStore,
        vault: Option<VaultId>,
    ) -> Result<(i32, Option<String>), ErrorCode> {
        store
            .active(DocKind::Do, vault, Some(RELIGO))
            .map(|t| (t.ver, t.body_typst))
            .map_err(|e| e.code)
    }

    #[test]
    fn templates_implements_port_against_mock() {
        let vault = Some(VaultId::new(1));
        let repo = TemplateRepo::new();
        let stored = ok(repo.append(draft(vault, Some(RELIGO), "port body"), None));
        let real: Arc<dyn TemplateStore> = Arc::new(repo);

        let mut mock = MockTemplateStore::new();
        let expected = stored.clone();
        mock.expect_active()
            .withf(move |k, v, i| *k == DocKind::Do && *v == vault && *i == Some(RELIGO))
            .returning(move |_, _, _| Ok(expected.clone()));

        assert_eq!(ok(real.active(DocKind::Do, vault, Some(RELIGO))), stored);
        assert_eq!(
            active_ver_and_body(real.as_ref(), vault),
            active_ver_and_body(&mock, vault)
        );
        assert_eq!(
            active_ver_and_body(real.as_ref(), vault),
            Ok((1, Some("port body".to_owned())))
        );

        let mut missing = MockTemplateStore::new();
        missing.expect_active().returning(|_, _, _| {
            Err(toolaah_ports::Error::new(
                ErrorCode::NotFound,
                "no template",
            ))
        });
        let other = Some(VaultId::new(9));
        assert_eq!(
            active_ver_and_body(real.as_ref(), other),
            active_ver_and_body(&missing, other)
        );
    }

    /// Every `active` and `version` result a test can observe.
    fn snapshot(repo: &TemplateRepo, keys: &[(Option<VaultId>, Option<IssuerId>)]) -> Vec<String> {
        let mut out = Vec::new();
        for &(v, i) in keys {
            out.push(format!("{:?}", repo.active(DocKind::Do, v, i)));
            for ver in 0..=4 {
                out.push(format!("{:?}", repo.version(DocKind::Do, v, i, ver)));
            }
        }
        out
    }

    #[test]
    fn templates_errors_typed_zero_writes() {
        let repo = TemplateRepo::new();
        let key_a = (Some(VaultId::new(1)), Some(RELIGO));
        let key_b = (None, None);
        let keys = [key_a, key_b];

        // Empty store: reads are NOT_FOUND.
        assert_eq!(
            err_code(repo.active(DocKind::Do, key_a.0, key_a.1)),
            ErrorCode::NotFound
        );
        assert_eq!(
            err_code(repo.version(DocKind::Do, key_a.0, key_a.1, 1)),
            ErrorCode::NotFound
        );

        // A stale write on an empty key writes nothing.
        let before = snapshot(&repo, &keys);
        assert_eq!(
            err_code(repo.append(draft(key_a.0, key_a.1, "x"), Some(1))),
            ErrorCode::VersionStale
        );
        assert_eq!(snapshot(&repo, &keys), before);

        let first = ok(repo.append(draft(key_a.0, key_a.1, "a1"), None));
        assert_eq!(first.ver, 1);

        // `None` on an existing key and a stale `Some(v)` are VERSION_STALE, zero writes.
        let before = snapshot(&repo, &keys);
        assert_eq!(
            err_code(repo.append(draft(key_a.0, key_a.1, "x"), None)),
            ErrorCode::VersionStale
        );
        assert_eq!(snapshot(&repo, &keys), before);
        assert_eq!(
            err_code(repo.append(draft(key_a.0, key_a.1, "x"), Some(0))),
            ErrorCode::VersionStale
        );
        assert_eq!(snapshot(&repo, &keys), before);
        assert_eq!(
            err_code(repo.append(draft(key_a.0, key_a.1, "x"), Some(2))),
            ErrorCode::VersionStale
        );
        assert_eq!(snapshot(&repo, &keys), before);

        // Unknown key and unknown ver are NOT_FOUND; `None` is an exact key, not a wildcard.
        assert_eq!(
            err_code(repo.active(DocKind::Do, key_b.0, key_b.1)),
            ErrorCode::NotFound
        );
        assert_eq!(
            err_code(repo.active(DocKind::Do, key_a.0, None)),
            ErrorCode::NotFound
        );
        assert_eq!(
            err_code(repo.active(DocKind::Proforma, key_a.0, key_a.1)),
            ErrorCode::NotFound
        );
        assert_eq!(
            err_code(repo.version(DocKind::Do, key_a.0, key_a.1, 2)),
            ErrorCode::NotFound
        );
        assert_eq!(
            err_code(repo.version(DocKind::Do, key_a.0, key_a.1, 0)),
            ErrorCode::NotFound
        );
        assert_eq!(snapshot(&repo, &keys), before);

        // The next good append gets the expected ver and the next id (no id skipped).
        let second = ok(repo.append(draft(key_a.0, key_a.1, "a2"), Some(1)));
        assert_eq!(second.ver, 2);
        assert_eq!(second.id, TemplateId::new(first.id.get() + 1));
        let other = ok(repo.append(draft(key_b.0, key_b.1, "b1"), None));
        assert_eq!(other.ver, 1);
        assert_eq!(other.id, TemplateId::new(second.id.get() + 1));
        assert_eq!(ok(repo.version(DocKind::Do, key_a.0, key_a.1, 1)), first);
    }
}
