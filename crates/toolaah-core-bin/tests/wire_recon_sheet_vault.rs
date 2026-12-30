//! CR-212 (ADR-051) `wire/recon_sheet_vault.rs` and `features_disabled.rs`: the `Sheet`, `Recon`
//! and `VaultDelivery` slots prod needs, with Sheet, EOD recon and vault email disabled.
//!
//! - Unit cases: the four `DisabledSheet` methods, `NightlyRecon` over a fake `NightlyStore`
//!   (the Sheet-mirror step skipped only on the Sheet not-enabled error), `eod` and `DisabledMail`.
//! - PostgreSQL cases (`full_db`, `SKIP db` without `TOOLAAH_TEST_DB_URL`): the slots after
//!   [`wire`] with `setting` rows read back through the production loader
//!   (`deps_prod::prod_deps_with` over `PgSettingRows`); the wired `PgVaultDelivery` per method;
//!   the `invoice_sheet_mirror` producer; `deliver_batch` on a disabled and a `BUSY` Sheet; and the
//!   registered `workers::outbox::spawn` retiring open `invoice_sheet_mirror` rows, with its retry
//!   after a lock timeout.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); fakes return it.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_core_bin::features_disabled::{
    DisabledMail, DisabledSheet, EMAIL_DETAIL, EOD_DETAIL, RECON_EOD, SHEET, SHEET_DETAIL,
    VAULT_EMAIL,
};
use toolaah_core_bin::wire::recon_sheet_vault::NightlyRecon;
use toolaah_ports::*;
use toolaah_recon::nightly::{ExcessFigures, ExcessKey, LotFigures, NightlyStore};
use toolaah_types::{CommodityId, LegalEntityId, Qty, VaultId};
use toolaah_vault::senders::{Mail, MailTransport};

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

/// `err` is 1001 `VALIDATION` with `detail` and exactly one field `path` / `not_enabled`.
fn assert_not_enabled(err: &Error, path: &str, detail: &str) {
    assert_eq!(err.code, ErrorCode::Validation, "{err:?}");
    assert_eq!(err.code.num(), 1001);
    assert_eq!(err.detail, detail);
    assert_eq!(err.fields.len(), 1, "{err:?}");
    assert_eq!(err.fields[0].path, path);
    assert_eq!(err.fields[0].rule, "not_enabled");
}

// ------------------------------------------------------------------ unit

/// 2.1: every `DisabledSheet` method is the Sheet not-enabled error; none is `Ok`.
#[tokio::test]
async fn cr212_disabled_sheet_methods_are_not_enabled() {
    let sheet: Arc<dyn Sheet> = Arc::new(DisabledSheet);
    assert_eq!(SHEET, "features.sheet");
    assert_eq!(SHEET_DETAIL, "not enabled: Sheet (M27) is disabled");
    let errs = [
        sheet.mirror("{}".to_owned()).await.unwrap_err(),
        sheet.import(&ctx()).await.unwrap_err(),
        sheet.shadow_diff().await.unwrap_err(),
        sheet.rollback(&ctx()).await.unwrap_err(),
    ];
    for e in &errs {
        assert_not_enabled(e, SHEET, SHEET_DETAIL);
    }
}

/// A store with one lot whose seq runs 1, 3 and one excess pair whose ledger differs.
struct OneBadEach;

#[async_trait]
impl NightlyStore for OneBadEach {
    async fn lots_after(&self, after: Option<&str>, _limit: u32) -> Result<Vec<LotFigures>, Error> {
        if after.is_some() {
            return Ok(Vec::new());
        }
        Ok(vec![LotFigures {
            lot: "L-GAP".to_owned(),
            recorded_count: 2,
            recorded_weight: Qty::from_e4(20_000),
            bar_count: 2,
            bar_weight: Qty::from_e4(20_000),
            min_seq: Some(1),
            max_seq: Some(3),
        }])
    }

    async fn excess_after(
        &self,
        after: Option<ExcessKey>,
        _limit: u32,
    ) -> Result<Vec<ExcessFigures>, Error> {
        if after.is_some() {
            return Ok(Vec::new());
        }
        Ok(vec![ExcessFigures {
            legal_entity_id: LegalEntityId::new(1),
            commodity_id: CommodityId::new(1),
            ledger_balance: Qty::from_e4(100),
            from_allocations: Qty::from_e4(50),
        }])
    }
}

/// A Sheet whose `shadow_diff` answers `diff` once; nothing else is called.
fn diff_sheet(diff: Result<u32, Error>) -> Arc<dyn Sheet> {
    let mut sheet = MockSheet::new();
    sheet
        .expect_shadow_diff()
        .times(1)
        .return_once(move || diff);
    Arc::new(sheet)
}

/// 2.2: on the Sheet not-enabled error the mirror step is skipped and the lot and excess flags
/// come back, with no `sheet_mirror` flag.
#[tokio::test]
async fn cr212_nightly_skips_only_the_sheet_step_when_disabled() {
    let recon = NightlyRecon::new(OneBadEach, Arc::new(DisabledSheet));
    let flags = recon.nightly().await.unwrap();
    assert_eq!(flags.len(), 2, "{flags:?}");
    assert!(flags.iter().all(|f| f.kind == ReconKind::Mismatch));
    assert!(
        flags[0].detail.starts_with("bars_lots lot=L-GAP"),
        "{flags:?}"
    );
    assert!(
        flags[1].detail.starts_with("excess legal_entity=1"),
        "{flags:?}"
    );
    assert!(!flags.iter().any(|f| f.detail.contains("sheet_mirror")));

    let recon = NightlyRecon::new(
        OneBadEach,
        diff_sheet(Err(toolaah_core_bin::features_disabled::not_enabled(
            SHEET,
            SHEET_DETAIL,
        ))),
    );
    assert_eq!(recon.nightly().await.unwrap(), flags);
}

/// 2.3: a `BUSY` or any other `shadow_diff` error comes back from `nightly` unchanged.
#[tokio::test]
async fn cr212_nightly_returns_other_shadow_diff_errors() {
    let busy = Error::new(ErrorCode::Busy, "sheet busy");
    let recon = NightlyRecon::new(OneBadEach, diff_sheet(Err(busy.clone())));
    let err = recon.nightly().await.unwrap_err();
    assert_eq!(err, busy);
    assert_eq!(err.code.num(), 3004);

    let internal = Error::new(ErrorCode::Internal, "sheet down");
    let recon = NightlyRecon::new(OneBadEach, diff_sheet(Err(internal.clone())));
    assert_eq!(recon.nightly().await.unwrap_err(), internal);

    // The not-enabled error of another path is not the Sheet's: returned unchanged.
    let other = toolaah_core_bin::features_disabled::not_enabled(RECON_EOD, EOD_DETAIL);
    let recon = NightlyRecon::new(OneBadEach, diff_sheet(Err(other.clone())));
    assert_eq!(recon.nightly().await.unwrap_err(), other);

    // A real diff count still flags.
    let recon = NightlyRecon::new(OneBadEach, diff_sheet(Ok(4)));
    let flags = recon.nightly().await.unwrap();
    assert_eq!(flags.len(), 3);
    assert_eq!(flags[2].detail, "sheet_mirror: 4 rows differ");
}

/// 2.4: `eod` is the EOD not-enabled error.
#[tokio::test]
async fn cr212_eod_is_not_enabled() {
    let recon = NightlyRecon::new(OneBadEach, Arc::new(DisabledSheet));
    let err = recon.eod(&ctx(), b"any,file".to_vec()).await.unwrap_err();
    assert_eq!(RECON_EOD, "features.recon_eod");
    assert_not_enabled(&err, RECON_EOD, EOD_DETAIL);
    assert_eq!(EOD_DETAIL, "not enabled: EOD recon upload is disabled");
}

/// 2.5 (unit half): `DisabledMail` sends nothing and is the vault email not-enabled error.
#[tokio::test]
async fn cr212_disabled_mail_is_not_enabled() {
    let mail = Mail {
        to: "vault@example.com".to_owned(),
        vault_id: VaultId::new(1),
        docs: Vec::new(),
    };
    let err = DisabledMail.send(mail).await.unwrap_err();
    assert_eq!(VAULT_EMAIL, "vault.email");
    assert_eq!(
        EMAIL_DETAIL,
        "not enabled: vault email delivery (no approved mail crate)"
    );
    assert_not_enabled(&err, VAULT_EMAIL, EMAIL_DETAIL);
}

// ----------------------------------------------------------- PostgreSQL

#[cfg(feature = "postgres")]
mod pg {
    use std::collections::HashMap;
    use std::time::Duration;

    use sqlx::PgConnection;
    use toolaah_clock::{FakeClock, UtcTime};
    use toolaah_core_bin::app;
    use toolaah_core_bin::deps_prod::prod_deps_with;
    use toolaah_core_bin::features_disabled::is_not_enabled;
    use toolaah_core_bin::state::{AppState, Deps, Mode, StateBuilder};
    use toolaah_core_bin::wire;
    use toolaah_core_bin::wire::invoice::{
        Actor, Channel, Confirm, Ingest, InvoiceApi, PgInvoiceApi,
    };
    use toolaah_core_bin::workers::holding::RECHECK;
    use toolaah_core_bin::workers::outbox::{self, KINDS, PortDelivery, SeqJitter};
    use toolaah_db::db::{DbConfig, PgDb};
    use toolaah_outbox::pg::PgOutboxStore;
    use toolaah_outbox::queue::Queue;
    use toolaah_types::DocVersionId;

    use super::*;
    use crate::common::*;

    /// Held by each DB test: parallel `full_db` applies race on cluster-wide grants, and the worker
    /// cases watch `pg_stat_activity` for their own cleanup statement.
    static DB: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// A `PgDb` on `db`'s schema with no standby needed (the test database has none).
    fn pg_db(db: &TestDb, clock: Arc<dyn toolaah_clock::Clock>) -> Arc<PgDb> {
        let mut cfg = DbConfig::new(scoped_url(&db.schema));
        cfg.standbys_needed = 0;
        Arc::new(PgDb::new(cfg, clock).unwrap())
    }

    /// Replaces every `features.*` row with `rows` `(key, ver, value)`.
    async fn set_features(c: &mut PgConnection, rows: &[(&str, i32, &str)]) {
        sqlx::query("DELETE FROM setting WHERE key LIKE 'features.%'")
            .execute(&mut *c)
            .await
            .unwrap();
        for (key, ver, value) in rows {
            sqlx::query(
                "INSERT INTO setting (key, ver, value, set_by) VALUES ($1, $2, $3::jsonb, 'ui')",
            )
            .bind(*key)
            .bind(*ver)
            .bind(*value)
            .execute(&mut *c)
            .await
            .unwrap();
        }
    }

    /// `Deps` from the production loader on `pg` (Settings over `PgSettingRows`, the M21 queue),
    /// with `pg: Some` when `with_pg`, else a `MockDb` and `pg: None`.
    async fn prod_loaded_deps(pg: &Arc<PgDb>, with_pg: bool) -> Deps {
        let clock: Arc<dyn toolaah_clock::Clock> = clock();
        let dp = prod_deps_with(pg, clock.clone(), Arc::new(SeqLedger::default()))
            .await
            .map_err(|e| e.to_string())
            .unwrap();
        Deps {
            db: if with_pg {
                pg.clone()
            } else {
                Arc::new(MockDb::new())
            },
            clock,
            settings: dp.settings,
            outbox: dp.outbox,
            ledger: dp.ledger,
            pg: with_pg.then(|| pg.clone()),
            units: None,
        }
    }

    /// The test state after [`wire::recon_sheet_vault::wire`] alone.
    fn wired(deps: &Deps) -> AppState {
        let mut b = StateBuilder::new(
            deps.clock.clone(),
            deps.db.clone(),
            Arc::new(FakeMon::healthy()),
        );
        wire::recon_sheet_vault::wire(&mut b, deps);
        b.build(Mode::Test).unwrap()
    }

    /// `(Sheet, Recon, VaultDelivery)` set after wiring `deps`.
    fn slots(deps: &Deps) -> (bool, bool, bool) {
        let s = wired(deps);
        (
            s.ports.sheet.is_some(),
            s.ports.recon.is_some(),
            s.ports.vault_delivery.is_some(),
        )
    }

    /// 3.1-3.5: the slots for each `setting` state, read back through the production loader.
    #[tokio::test]
    async fn cr212_config_slots_follow_the_setting_table() {
        let _db = DB.lock().await;
        let Some(db) = full_db("cr212_cfg").await else {
            return;
        };
        let mut c = db.connect().await;
        let pg = pg_db(&db, clock());
        let both = [(SHEET, 1, r#""disabled""#), (RECON_EOD, 1, r#""disabled""#)];

        // 3.1: both disabled: all three set; no I/O at wire time beyond the loader's.
        set_features(&mut c, &both).await;
        let deps = prod_loaded_deps(&pg, true).await;
        let disabled = deps.settings.get(SHEET).unwrap();
        assert_eq!(disabled.value, r#""disabled""#, "read back from the table");
        assert_eq!(slots(&deps), (true, true, true), "3.1 both disabled");
        let mut b = StateBuilder::new(clock(), pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_pg(pg.clone());
        app::wire_all(&mut b, &deps);
        if let Err(e) = b.build(Mode::Prod) {
            let text = e.to_string();
            for row in [
                "Sheet (unset)",
                "Recon (unset)",
                "VaultDelivery (unset)",
                "(mock)",
            ] {
                assert!(!text.contains(row), "{row} in: {text}");
            }
        }

        // 3.2: features.sheet missing: Sheet and Recon unset, VaultDelivery set.
        set_features(&mut c, &[(RECON_EOD, 1, r#""disabled""#)]).await;
        let deps = prod_loaded_deps(&pg, true).await;
        assert_eq!(slots(&deps), (false, false, true), "3.2 sheet missing");

        // 3.3: features.recon_eod missing: Recon unset, Sheet set.
        set_features(&mut c, &[(SHEET, 1, r#""disabled""#)]).await;
        let deps = prod_loaded_deps(&pg, true).await;
        assert_eq!(slots(&deps), (true, false, true), "3.3 recon_eod missing");

        // 3.4: any other value leaves the matching slot unset; the latest ver wins.
        for (label, rows, want) in [
            (
                "sheet enabled",
                vec![
                    (SHEET, 1, r#""disabled""#),
                    (SHEET, 2, r#""enabled""#),
                    (RECON_EOD, 1, r#""disabled""#),
                ],
                (false, false, true),
            ),
            (
                "sheet object",
                vec![
                    (SHEET, 1, r#"{"v": "disabled"}"#),
                    (RECON_EOD, 1, r#""disabled""#),
                ],
                (false, false, true),
            ),
            (
                "sheet DISABLED",
                vec![(SHEET, 1, r#""DISABLED""#), (RECON_EOD, 1, r#""disabled""#)],
                (false, false, true),
            ),
            (
                "recon_eod enabled",
                vec![(SHEET, 1, r#""disabled""#), (RECON_EOD, 1, r#""enabled""#)],
                (true, false, true),
            ),
            (
                "recon_eod true",
                vec![(SHEET, 1, r#""disabled""#), (RECON_EOD, 1, "true")],
                (true, false, true),
            ),
        ] {
            set_features(&mut c, &rows).await;
            let deps = prod_loaded_deps(&pg, true).await;
            assert_eq!(slots(&deps), want, "3.4 {label}");
        }

        // 3.5: no PgDb, both disabled: Sheet set, Recon and VaultDelivery unset.
        set_features(&mut c, &both).await;
        let deps = prod_loaded_deps(&pg, false).await;
        assert_eq!(slots(&deps), (true, false, false), "3.5 pg None");

        drop(c);
        db.drop_schema().await;
    }

    /// One `vault` row with `method` and `cfg`; its id.
    async fn vault(c: &mut PgConnection, method: &str, cfg: &str) -> VaultId {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO vault (name, delivery_method, method_cfg, active) \
             VALUES ($1, $2, $3::jsonb, true) RETURNING id",
        )
        .bind(format!("cr212 {method}"))
        .bind(method)
        .bind(cfg)
        .fetch_one(&mut *c)
        .await
        .unwrap();
        VaultId::new(id)
    }

    async fn count(c: &mut PgConnection, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&mut *c).await.unwrap()
    }

    /// 2.5 / 2.6: through the wired `PgVaultDelivery`, email is the unchanged vault email
    /// not-enabled error with no outbox row; whatsapp and manual each add one `wa_file` row.
    #[tokio::test]
    async fn cr212_wired_vault_delivery_per_method() {
        let _db = DB.lock().await;
        let Some(db) = full_db("cr212_vault").await else {
            return;
        };
        let mut c = db.connect().await;
        let pg = pg_db(&db, clock());
        let deps = prod_loaded_deps(&pg, true).await;
        let state = wired(&deps);
        let delivery = state
            .ports
            .vault_delivery
            .clone()
            .expect("VaultDelivery set");
        let docs = vec![DocVersionId::new(11), DocVersionId::new(12)];

        let email = vault(&mut c, "email", r#"{"to": "vault@example.com"}"#).await;
        let before = count(&mut c, "SELECT count(*) FROM outbox").await;
        let err = delivery
            .deliver(VaultPack::new(email, docs.clone()))
            .await
            .unwrap_err();
        assert_not_enabled(&err, VAULT_EMAIL, EMAIL_DETAIL);
        assert_ne!(err.code, ErrorCode::Internal);
        assert_eq!(
            count(&mut c, "SELECT count(*) FROM outbox").await,
            before,
            "email sends nothing and stages no row"
        );

        for (method, cfg, want) in [
            (
                "whatsapp",
                r#"{"chat": "919800000001@s.whatsapp.net"}"#,
                DeliveryMethod::Whatsapp,
            ),
            (
                "manual",
                r#"{"chat": "lks-vault@g.us"}"#,
                DeliveryMethod::Manual,
            ),
        ] {
            let id = vault(&mut c, method, cfg).await;
            let files = "SELECT count(*) FROM outbox WHERE kind = 'wa_file'";
            let before = count(&mut c, files).await;
            let all = count(&mut c, "SELECT count(*) FROM outbox").await;
            let receipt = delivery
                .deliver(VaultPack::new(id, docs.clone()))
                .await
                .unwrap();
            assert_eq!(receipt.method, want);
            assert_eq!(
                count(&mut c, files).await,
                before + 1,
                "{method}: one wa_file"
            );
            assert_eq!(
                count(&mut c, "SELECT count(*) FROM outbox").await,
                all + 1,
                "{method}: exactly one row"
            );
            let m: String = sqlx::query_scalar(
                "SELECT payload->>'method' FROM outbox WHERE kind = 'wa_file' ORDER BY id DESC LIMIT 1",
            )
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert_eq!(m, method);
        }

        drop(c);
        db.drop_schema().await;
    }

    fn ui() -> Actor {
        Actor::Ui {
            user: "Ravi".to_owned(),
            device_id: "desk-2".to_owned(),
        }
    }

    fn ingest(no: &str, net: i64) -> Ingest {
        Ingest {
            issuer_id: 1,
            invoice_no: no.to_owned(),
            fy: Some("2026-27".to_owned()),
            document_date: None,
            party_id: Some(7),
            booking_id: Some(9),
            do_id: None,
            payload: serde_json::json!({
                "net_paise": net,
                "sheet_posted": true,
                "bars": [{"bar_no": format!("{no}-bar"), "weight": 10_000}],
            })
            .to_string(),
            actor: ui(),
        }
    }

    /// Supersedes A (`sheet_posted = true`) by B through `PgInvoiceApi`; the
    /// `invoice_sheet_mirror` row count afterwards.
    async fn supersede(db: &TestDb, c: &mut PgConnection) -> i64 {
        let api = PgInvoiceApi::new(pg_db(db, clock()), clock(), Arc::new(SeqLedger::default()));
        let a = api.ingest(ingest("M-1", 1000)).await.unwrap().id;
        api.first_current(a, 1, ui()).await.unwrap();
        let b = api.ingest(ingest("M-2", 1250)).await.unwrap().id;
        let token = api.bind_prompt(a, b, ui()).await.unwrap().token;
        let done = api
            .confirm(Confirm {
                channel: Channel::Ui,
                old_invoice_id: a,
                new_invoice_id: b,
                bind_token: token,
                expected_old: 2,
                expected_new: 1,
                actor: ui(),
            })
            .await
            .unwrap();
        assert_eq!(
            format!("{:?}/{:?}", done.old, done.new),
            "Superseded/Current"
        );
        count(
            c,
            "SELECT count(*) FROM outbox WHERE kind = 'invoice_sheet_mirror'",
        )
        .await
    }

    /// 4.1: with `features.sheet = "disabled"` the supersede succeeds with no mirror row; without
    /// the setting it still adds exactly one.
    #[tokio::test]
    async fn cr212_invoice_supersede_mirror_row_follows_the_setting() {
        let _db = DB.lock().await;
        let Some(db) = full_db("cr212_inv_off").await else {
            return;
        };
        let mut c = db.connect().await;
        set_features(&mut c, &[(SHEET, 1, r#""disabled""#)]).await;
        assert_eq!(supersede(&db, &mut c).await, 0, "disabled: no mirror row");
        drop(c);
        db.drop_schema().await;

        let Some(db) = full_db("cr212_inv_on").await else {
            return;
        };
        let mut c = db.connect().await;
        assert_eq!(
            supersede(&db, &mut c).await,
            1,
            "no setting: one mirror row"
        );
        drop(c);
        db.drop_schema().await;
    }

    /// One outbox row of `kind` due `ago_ms` ago; its id.
    async fn row(c: &mut PgConnection, kind: &str, payload: &str, ago_ms: i64) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO outbox (kind, payload, due_at) \
             VALUES ($1, $2::jsonb, now() - $3 * interval '1 millisecond') RETURNING id",
        )
        .bind(kind)
        .bind(payload)
        .bind(ago_ms)
        .fetch_one(&mut *c)
        .await
        .unwrap()
    }

    async fn state_of(c: &mut PgConnection, id: i64) -> (String, i32) {
        sqlx::query_as("SELECT state, attempts FROM outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *c)
            .await
            .unwrap()
    }

    /// The outbox worker's parts on `pg`: a state whose `Sheet` slot is `sheet`, `Settings` holds
    /// the bullion jid and `Outbox` is the M21 queue; the kind-scoped claim queue; the delivery.
    fn worker_parts(pg: &Arc<PgDb>, sheet: Arc<dyn Sheet>) -> (AppState, Queue, PortDelivery) {
        let clock = clock();
        let mut b = StateBuilder::new(clock.clone(), pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_sheet(sheet);
        b.set_settings(Arc::new(MapSettings(HashMap::from([(
            "fr60_bullion_jid",
            "\"lks-bullion@g.us\"",
        )]))));
        b.set_outbox(toolaah_core_bin::deps_prod::prod_outbox(pg, clock.clone()).unwrap());
        let s = b.build(Mode::Test).unwrap();
        let store = PgOutboxStore::for_kinds(pg.outbox().clone(), &KINDS).unwrap();
        let queue = Queue::new(Arc::new(store), clock, Arc::new(SeqJitter::new(0)));
        let d = PortDelivery::with_db(s.ports.clone(), pg.clone());
        (s, queue, d)
    }

    /// 4.2: a claimed `sheet_mirror` row on `DisabledSheet` is `DEAD` after one attempt (never
    /// `DONE`), and the `reminder` row after it in the same batch is `DONE` with its `wa_reply`.
    #[tokio::test]
    async fn cr212_disabled_sheet_mirror_row_is_dead_and_the_batch_goes_on() {
        let _db = DB.lock().await;
        let Some(db) = full_db("cr212_dead").await else {
            return;
        };
        let mut c = db.connect().await;
        let pg = pg_db(&db, clock());
        let mirror = row(&mut c, "sheet_mirror", r#"{"row": 1}"#, 2000).await;
        let reminder = row(
            &mut c,
            "reminder",
            r#"{"trade_id": 7, "trade_ref": "S-212", "waited_min": 31}"#,
            1000,
        )
        .await;
        let (s, queue, d) = worker_parts(&pg, Arc::new(DisabledSheet));
        let mut batch = Vec::new();
        queue.claim_batch(&mut batch).await.unwrap();
        let ids: Vec<i64> = batch.iter().map(|r| r.id.get()).collect();
        assert_eq!(ids, [mirror, reminder], "mirror first, then the reminder");

        let handled = outbox::deliver_batch(&queue, &d, &batch, &s.shutdown()).await;
        assert_eq!(handled, 2);
        assert_eq!(state_of(&mut c, mirror).await, ("DEAD".to_owned(), 1));
        assert_eq!(state_of(&mut c, reminder).await, ("DONE".to_owned(), 0));
        let replies = count(
            &mut c,
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' \
             AND payload->>'chat_jid' = 'lks-bullion@g.us' AND payload->>'text' LIKE '%S-212%'",
        )
        .await;
        assert_eq!(replies, 1, "the reminder staged its wa_reply");

        drop(c);
        db.drop_schema().await;
    }

    /// A Sheet whose `mirror` is a real `BUSY`.
    struct BusySheet;

    #[async_trait]
    impl Sheet for BusySheet {
        async fn mirror(&self, _payload: String) -> Result<(), Error> {
            Err(Error::new(ErrorCode::Busy, "sheet busy"))
        }
        async fn import(&self, _ctx: &WriteCtx) -> Result<(), Error> {
            Err(Error::new(ErrorCode::Busy, "sheet busy"))
        }
        async fn shadow_diff(&self) -> Result<u32, Error> {
            Err(Error::new(ErrorCode::Busy, "sheet busy"))
        }
        async fn rollback(&self, _ctx: &WriteCtx) -> Result<(), Error> {
            Err(Error::new(ErrorCode::Busy, "sheet busy"))
        }
    }

    /// 4.3: a `sheet_mirror` row whose Sheet is `BUSY` backs off: `NEW`, attempts 1, later
    /// `due_at`, never `DEAD`.
    #[tokio::test]
    async fn cr212_busy_sheet_mirror_row_still_retries() {
        let _db = DB.lock().await;
        let Some(db) = full_db("cr212_busy").await else {
            return;
        };
        let mut c = db.connect().await;
        let pg = pg_db(&db, clock());
        let mirror = row(&mut c, "sheet_mirror", r#"{"row": 1}"#, 1000).await;
        let due = "SELECT (extract(epoch FROM due_at) * 1000000)::bigint FROM outbox WHERE id = $1";
        let before: i64 = sqlx::query_scalar(due)
            .bind(mirror)
            .fetch_one(&mut c)
            .await
            .unwrap();
        let (s, queue, d) = worker_parts(&pg, Arc::new(BusySheet));
        let mut batch = Vec::new();
        let handled = outbox::pass(&queue, &d, &mut batch, &s.shutdown())
            .await
            .unwrap();
        assert_eq!(handled, 1);
        assert_eq!(state_of(&mut c, mirror).await, ("NEW".to_owned(), 1));
        let after: i64 = sqlx::query_scalar(due)
            .bind(mirror)
            .fetch_one(&mut c)
            .await
            .unwrap();
        assert!(after > before, "due_at moved on: {before} -> {after}");
        assert!(!is_not_enabled(&Error::new(ErrorCode::Busy, "x"), SHEET));

        drop(c);
        db.drop_schema().await;
    }

    /// A clock well before the database's `now()`, so a backed-off row's `due_at` caps the
    /// worker's idle wait at `RECHECK` on this clock, which moves only when the test says so.
    fn early_clock() -> Arc<FakeClock> {
        Arc::new(FakeClock::new(UtcTime::from_unix_micros(
            1_600_000_000_000_000,
        )))
    }

    /// The registered outbox worker's state on `pg`: `PgDb` set, `Settings` with `features.sheet`
    /// as `sheet` (absent when `None`).
    fn spawn_state(pg: &Arc<PgDb>, clock: Arc<FakeClock>, sheet: Option<&'static str>) -> AppState {
        let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_pg(pg.clone());
        b.set_settings(Arc::new(MapSettings(
            sheet.map_or_else(HashMap::new, |v| HashMap::from([(SHEET, v)])),
        )));
        b.build(Mode::Test).unwrap()
    }

    /// Open `invoice_sheet_mirror` rows (one `NEW`, one `CLAIMED`), a `DONE` one, other-kind rows
    /// not in `KINDS`, and with `render` one `render` row whose failed delivery marks the worker's
    /// first claim.
    struct Seeded {
        open: [i64; 2],
        done: i64,
        others: [i64; 2],
        render: Option<i64>,
    }

    async fn seed_rows(c: &mut PgConnection, render: bool) -> Seeded {
        let inv = |state: &'static str, key: &'static str| {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO outbox (kind, idem_key, payload, state, claim_until) \
                 VALUES ('invoice_sheet_mirror', $1, '{}'::jsonb, $2, \
                 CASE WHEN $2 = 'CLAIMED' THEN now() + interval '1 hour' END) RETURNING id",
            )
            .bind(key)
            .bind(state)
        };
        let new = inv("NEW", "1:2").fetch_one(&mut *c).await.unwrap();
        let claimed = inv("CLAIMED", "3:4").fetch_one(&mut *c).await.unwrap();
        let done = inv("DONE", "5:6").fetch_one(&mut *c).await.unwrap();
        let reply = row(c, "wa_reply", r#"{"text": "hi"}"#, 1000).await;
        let held = sqlx::query_scalar(
            "INSERT INTO outbox (kind, payload, state, claim_until) \
             VALUES ('wa_file', '{}'::jsonb, 'CLAIMED', now() + interval '1 hour') RETURNING id",
        )
        .fetch_one(&mut *c)
        .await
        .unwrap();
        let render = if render {
            Some(row(c, "render", r#"{"doc": 1}"#, 1000).await)
        } else {
            None
        };
        Seeded {
            open: [new, claimed],
            done,
            others: [reply, held],
            render,
        }
    }

    async fn full_state(c: &mut PgConnection, id: i64) -> (String, bool) {
        sqlx::query_as("SELECT state, claim_until IS NULL FROM outbox WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *c)
            .await
            .unwrap()
    }

    /// Waits (wall time, at most 10 s) until `sql` (one bigint) returns `want`.
    async fn until(c: &mut PgConnection, sql: &'static str, bind: Option<i64>, want: i64) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let mut q = sqlx::query_scalar::<_, i64>(sql);
            if let Some(b) = bind {
                q = q.bind(b);
            }
            if q.fetch_one(&mut *c).await.unwrap() == want {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out on: {sql}"
            );
            tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(20)).await;
        }
    }

    const ATTEMPTS: &str = "SELECT attempts::bigint FROM outbox WHERE id = $1";

    /// 4.4: with Sheet disabled the registered worker retires the open `invoice_sheet_mirror`
    /// rows before its first claim and leaves every other row's state; without the setting it
    /// retires nothing.
    #[tokio::test]
    async fn cr212_outbox_worker_startup_retires_open_invoice_sheet_mirror_rows() {
        let _db = DB.lock().await;
        let Some(db) = full_db("cr212_retire").await else {
            return;
        };
        let mut c = db.connect().await;
        let clock = early_clock();
        let pg = pg_db(&db, clock.clone());
        let seeded = seed_rows(&mut c, true).await;
        let s = spawn_state(&pg, clock.clone(), Some(r#""disabled""#));
        let handle = outbox::spawn(&s, s.shutdown());
        // The render row failing once is the first claim; the cleanup ran before it.
        until(&mut c, ATTEMPTS, seeded.render, 1).await;
        for id in seeded.open {
            assert_eq!(full_state(&mut c, id).await, ("RETIRED".to_owned(), true));
        }
        assert_eq!(full_state(&mut c, seeded.done).await.0, "DONE");
        assert_eq!(full_state(&mut c, seeded.others[0]).await.0, "NEW");
        assert_eq!(full_state(&mut c, seeded.others[1]).await.0, "CLAIMED");
        s.trigger_shutdown();
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .unwrap()
            .unwrap();
        drop(c);
        db.drop_schema().await;

        let Some(db) = full_db("cr212_keep").await else {
            return;
        };
        let mut c = db.connect().await;
        let pg = pg_db(&db, clock.clone());
        let seeded = seed_rows(&mut c, true).await;
        let s = spawn_state(&pg, clock.clone(), None);
        let handle = outbox::spawn(&s, s.shutdown());
        until(&mut c, ATTEMPTS, seeded.render, 1).await;
        assert_eq!(
            full_state(&mut c, seeded.open[0]).await,
            ("NEW".to_owned(), true)
        );
        assert_eq!(
            full_state(&mut c, seeded.open[1]).await,
            ("CLAIMED".to_owned(), false)
        );
        s.trigger_shutdown();
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .unwrap()
            .unwrap();
        drop(c);
        db.drop_schema().await;
    }

    /// Sessions blocked on a lock inside the worker's retire statement.
    const RETIRE_WAITERS: &str = "SELECT count(*) FROM pg_stat_activity \
         WHERE wait_event_type = 'Lock' AND query LIKE 'UPDATE outbox SET state = ''RETIRED''%'";

    /// 4.5: a row lock held elsewhere makes the first cleanup fail on the 1 s lock timeout; the
    /// worker keeps delivering; after the lock is released an idle recheck retires the row; then
    /// shutdown stops the worker.
    #[tokio::test]
    async fn cr212_outbox_worker_retries_the_retire_after_a_lock_timeout() {
        let _db = DB.lock().await;
        let Some(db) = full_db("cr212_retry").await else {
            return;
        };
        let mut c = db.connect().await;
        let clock = early_clock();
        let pg = pg_db(&db, clock.clone());
        let seeded = seed_rows(&mut c, false).await;
        let mut locker = db.connect().await;
        sqlx::query("BEGIN").execute(&mut locker).await.unwrap();
        sqlx::query("SELECT id FROM outbox WHERE id = $1 FOR UPDATE")
            .bind(seeded.open[0])
            .execute(&mut locker)
            .await
            .unwrap();

        let s = spawn_state(&pg, clock.clone(), Some(r#""disabled""#));
        let handle = outbox::spawn(&s, s.shutdown());
        // The first cleanup waits on the lock and times out after 1 s; nothing is claimable, so
        // the worker then idles until its recheck on the (stopped) clock.
        until(&mut c, RETIRE_WAITERS, None, 1).await;
        until(&mut c, RETIRE_WAITERS, None, 0).await;
        for id in seeded.open {
            assert_ne!(full_state(&mut c, id).await.0, "RETIRED", "rolled back");
        }
        assert!(!handle.is_finished(), "the worker keeps running");

        sqlx::query("ROLLBACK").execute(&mut locker).await.unwrap();
        // No retry until the next pass: the worker is idle on its recheck.
        tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(300)).await;
        assert_eq!(full_state(&mut c, seeded.open[0]).await.0, "NEW");
        assert!(!handle.is_finished(), "the worker keeps running");
        let retired = "SELECT count(*) FROM outbox WHERE kind = 'invoice_sheet_mirror' \
                       AND state = 'RETIRED' AND claim_until IS NULL";
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            // An idle recheck is one pass: the cleanup runs again before its claim.
            clock.advance(RECHECK);
            tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(50)).await;
            if count(&mut c, retired).await == 2 {
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "never retired");
        }
        assert_eq!(full_state(&mut c, seeded.done).await.0, "DONE");
        assert_eq!(full_state(&mut c, seeded.others[0]).await.0, "NEW");

        s.trigger_shutdown();
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .unwrap()
            .unwrap();
        drop(locker);
        drop(c);
        db.drop_schema().await;
    }
}
