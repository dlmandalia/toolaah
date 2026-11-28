//! U1.39 FR-122: Settings list of n vaults and each vault's DO entry.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock and fake
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::sync::Mutex;

use mockall::predicate::eq;
use toolaah_ports::{DeliveryMethod, DocKind, Error, ErrorCode, Template, TemplateStore};
use toolaah_types::{IssuerId, TemplateId, VaultId, Version};
use toolaah_vault::vaults::{NewVault, Vault, VaultStore, Vaults};

mockall::mock! {
    /// `TemplateStore` double. `toolaah-vault` does not enable `toolaah-ports/mock`, so the
    /// port is mocked here with the crate's own `mockall` dev-dependency.
    pub Templates {}
    impl TemplateStore for Templates {
        fn active(
            &self,
            kind: DocKind,
            vault_id: Option<VaultId>,
            issuer_id: Option<IssuerId>,
        ) -> Result<Template, Error>;
    }
}

/// In-memory `VaultStore` that counts `insert` calls and fails on demand.
#[derive(Default)]
struct FakeVaults {
    rows: Mutex<Vec<Vault>>,
    inserts: Mutex<Vec<NewVault>>,
    fail_list: bool,
    fail_get: bool,
    fail_insert: bool,
}

impl FakeVaults {
    fn with(rows: Vec<Vault>) -> FakeVaults {
        FakeVaults {
            rows: Mutex::new(rows),
            ..FakeVaults::default()
        }
    }

    fn insert_calls(&self) -> usize {
        self.inserts.lock().unwrap().len()
    }

    fn set_method(&self, id: VaultId, method: DeliveryMethod) {
        for v in self.rows.lock().unwrap().iter_mut() {
            if v.id == id {
                v.delivery_method = Some(method);
            }
        }
    }
}

impl VaultStore for &FakeVaults {
    fn list(&self) -> Result<Vec<Vault>, Error> {
        if self.fail_list {
            return Err(Error::new(ErrorCode::VersionStale, "db down"));
        }
        Ok(self.rows.lock().unwrap().clone())
    }

    fn get(&self, id: VaultId) -> Result<Option<Vault>, Error> {
        if self.fail_get {
            return Err(Error::new(ErrorCode::NotFound, "db said so"));
        }
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .find(|v| v.id == id)
            .cloned())
    }

    fn insert(&self, new: NewVault) -> Result<Vault, Error> {
        self.inserts.lock().unwrap().push(new.clone());
        if self.fail_insert {
            return Err(Error::new(ErrorCode::DuplicateHeld, "insert failed"));
        }
        let mut rows = self.rows.lock().unwrap();
        let next = rows.iter().map(|v| v.id.get()).max().unwrap_or(0) + 1;
        let row = Vault {
            id: VaultId::new(next),
            version: Version::INITIAL,
            name: new.name,
            active: new.active,
            delivery_method: None,
            method_cfg: "{}".to_owned(),
        };
        rows.push(row.clone());
        Ok(row)
    }
}

fn vault(id: i64, name: &str, active: bool) -> Vault {
    Vault {
        id: VaultId::new(id),
        version: Version::INITIAL,
        name: name.to_owned(),
        active,
        delivery_method: None,
        method_cfg: "{}".to_owned(),
    }
}

fn do_template(id: i64, vault_id: Option<VaultId>, body: &str) -> Template {
    let mut t = Template::new(TemplateId::new(id), DocKind::Do, 1);
    t.vault_id = vault_id;
    t.body_typst = Some(body.to_owned());
    t
}

/// Template store that returns each vault's own DO template.
fn templates_per_vault(templates: Vec<Template>) -> MockTemplates {
    let mut m = MockTemplates::new();
    m.expect_active().returning(move |kind, vault_id, _| {
        templates
            .iter()
            .find(|t| t.kind == kind && t.vault_id == vault_id)
            .cloned()
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no template"))
    });
    m
}

fn no_templates() -> MockTemplates {
    let mut m = MockTemplates::new();
    m.expect_active().never();
    m
}

/// AT-FR-122-a: add a 2nd vault; its DO uses its own template and method.
#[test]
fn vaults_at_fr_122_a() {
    let a = VaultId::new(1);
    let store = FakeVaults::with(vec![vault(1, "Vault A", true)]);
    store.set_method(a, DeliveryMethod::Email);
    let tpl_a = do_template(10, Some(a), "A body");
    let tpl_b = do_template(20, Some(VaultId::new(2)), "B body");
    let svc = Vaults::new(
        &store,
        templates_per_vault(vec![tpl_a.clone(), tpl_b.clone()]),
    );

    let before = svc.do_entry(a, None).unwrap();
    assert_eq!(before.template, tpl_a);
    assert_eq!(before.vault.delivery_method, Some(DeliveryMethod::Email));

    let added = svc.add("Vault B", true).unwrap();
    let b = added.id;
    assert_eq!(b, VaultId::new(2));
    store.set_method(b, DeliveryMethod::Whatsapp);

    let ids: Vec<VaultId> = svc.list().unwrap().iter().map(|v| v.id).collect();
    assert_eq!(ids, vec![a, b]);

    let entry_b = svc.do_entry(b, None).unwrap();
    assert_eq!(entry_b.vault.id, b);
    assert_eq!(entry_b.template, tpl_b);
    assert_eq!(
        entry_b.vault.delivery_method,
        Some(DeliveryMethod::Whatsapp)
    );

    let entry_a = svc.do_entry(a, None).unwrap();
    assert_eq!(entry_a, before);
    assert_eq!(entry_a.template, tpl_a);
    assert_eq!(entry_a.vault.delivery_method, Some(DeliveryMethod::Email));
}

#[test]
fn vaults_implements_port_against_mock() {
    // list sorts out-of-order rows by id and keeps inactive vaults.
    let store = FakeVaults::with(vec![
        vault(3, "C", true),
        vault(1, "A", false),
        vault(2, "B", true),
    ]);
    let svc = Vaults::new(&store, no_templates());
    let listed = svc.list().unwrap();
    let ids: Vec<i64> = listed.iter().map(|v| v.id.get()).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    assert!(listed.iter().any(|v| !v.active));

    // Empty store gives an empty list.
    let store = FakeVaults::default();
    let svc = Vaults::new(&store, no_templates());
    assert_eq!(svc.list().unwrap(), Vec::<Vault>::new());

    // add trims the name and inserts once.
    let added = svc.add("  New vault \t", false).unwrap();
    assert_eq!(added.name, "New vault");
    assert!(!added.active);
    assert_eq!(store.insert_calls(), 1);
    assert_eq!(
        store.inserts.lock().unwrap().first().cloned(),
        Some(NewVault {
            name: "New vault".to_owned(),
            active: false,
        })
    );
    // Duplicate names are allowed.
    svc.add("New vault", true).unwrap();
    assert_eq!(store.insert_calls(), 2);

    // do_entry asks TemplateStore once with (Do, Some(id), issuer); method unset stays None.
    let id = VaultId::new(7);
    let issuer = Some(IssuerId::new(4));
    let tpl = do_template(70, Some(id), "seven");
    let returned = tpl.clone();
    let mut templates = MockTemplates::new();
    templates
        .expect_active()
        .with(eq(DocKind::Do), eq(Some(id)), eq(issuer))
        .times(1)
        .returning(move |_, _, _| Ok(returned.clone()));
    let store = FakeVaults::with(vec![vault(7, "Seven", true)]);
    let svc = Vaults::new(&store, templates);
    let entry = svc.do_entry(id, issuer).unwrap();
    assert_eq!(entry.template, tpl);
    assert_eq!(entry.vault, vault(7, "Seven", true));
    assert_eq!(entry.vault.delivery_method, None);
    assert_eq!(store.insert_calls(), 0);
}

#[test]
fn vaults_errors_typed_zero_writes() {
    // Blank and whitespace-only names: VALIDATION at `name`, store not called.
    for name in ["", "   \t\n"] {
        let store = FakeVaults::default();
        let svc = Vaults::new(&store, no_templates());
        let err = svc.add(name, true).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields.len(), 1);
        assert_eq!(err.fields[0].path, "name");
        assert_eq!(store.insert_calls(), 0);
    }

    // Unknown id: NOT_FOUND.
    let store = FakeVaults::with(vec![vault(1, "A", true)]);
    let svc = Vaults::new(&store, no_templates());
    let err = svc.do_entry(VaultId::new(99), None).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(store.insert_calls(), 0);

    // Inactive vault: VALIDATION, TemplateStore never called.
    let store = FakeVaults::with(vec![vault(1, "A", false)]);
    let svc = Vaults::new(&store, no_templates());
    let err = svc.do_entry(VaultId::new(1), None).unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(store.insert_calls(), 0);

    // TemplateStore error passes through unchanged.
    let original = Error::new(ErrorCode::NotFound, "no DO template for vault");
    let given = original.clone();
    let mut templates = MockTemplates::new();
    templates
        .expect_active()
        .times(1)
        .returning(move |_, _, _| Err(given.clone()));
    let store = FakeVaults::with(vec![vault(1, "A", true)]);
    let svc = Vaults::new(&store, templates);
    let err = svc.do_entry(VaultId::new(1), None).unwrap_err();
    assert_eq!(err, original);
    assert_eq!(store.insert_calls(), 0);

    // Template tied to another vault, to no vault, or not a DO: VALIDATION.
    let mut proforma = do_template(5, Some(VaultId::new(1)), "p");
    proforma.kind = DocKind::Proforma;
    for wrong in [
        do_template(5, Some(VaultId::new(2)), "other vault"),
        do_template(5, None, "default"),
        proforma,
    ] {
        let mut templates = MockTemplates::new();
        templates
            .expect_active()
            .times(1)
            .returning(move |_, _, _| Ok(wrong.clone()));
        let store = FakeVaults::with(vec![vault(1, "A", true)]);
        let svc = Vaults::new(&store, templates);
        let err = svc.do_entry(VaultId::new(1), None).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(store.insert_calls(), 0);
    }

    // Store list failure: INTERNAL.
    let store = FakeVaults {
        fail_list: true,
        ..FakeVaults::default()
    };
    let svc = Vaults::new(&store, no_templates());
    assert_eq!(svc.list().unwrap_err().code, ErrorCode::Internal);
    assert_eq!(store.insert_calls(), 0);

    // Store get failure: INTERNAL, TemplateStore never called.
    let store = FakeVaults {
        fail_get: true,
        ..FakeVaults::default()
    };
    let svc = Vaults::new(&store, no_templates());
    assert_eq!(
        svc.do_entry(VaultId::new(1), None).unwrap_err().code,
        ErrorCode::Internal
    );
    assert_eq!(store.insert_calls(), 0);

    // Store insert failure: INTERNAL, exactly one attempt.
    let store = FakeVaults {
        fail_insert: true,
        ..FakeVaults::default()
    };
    let svc = Vaults::new(&store, no_templates());
    assert_eq!(svc.add("B", true).unwrap_err().code, ErrorCode::Internal);
    assert_eq!(store.insert_calls(), 1);
}
