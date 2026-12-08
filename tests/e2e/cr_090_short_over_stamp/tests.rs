//! CR-090 holdout rows. R = Requirement n, AC = acceptance criterion n of
//! `factory/jobs/329-cr-090-db-guard/spec.md`. Quantities are the schema's
//! 1e-4 kg unit (qty 50000 = 5.0 kg). Test ids:
//!
//! - `cr090_h01_exact_short_commits_as_app`        R4 / AC3a
//! - `cr090_h02_one_unit_over_is_rejected`         R4 / AC3b
//! - `cr090_h03_g61_12_numbers`                    R3, R4, R7 / AC2 (issue Acceptance 1)
//! - `cr090_h04_only_released_received_count`      R3
//! - `cr090_h05_no_allocations_coalesces_to_zero`  R3 (coalesce) / R4 equality
//! - `cr090_h06_over_delivered_plain_update_ok`    R2 (WHEN) / AC3c
//! - `cr090_h07_over_delivered_any_stamp_rejected` R4
//! - `cr090_h08_detail_names_the_numbers`          R4 (DETAIL)
//! - `cr090_h09_reject_then_real_stamp_identity`   R4, FR-17 identity after reject
//! - `cr090_h10_migration_idempotent`              R5 / AC4
//! - `cr090_h11_trigger_shape`                     R2, R6
//! - `cr090_h12_grants_unchanged`                  R6 / AC5
//! - `cr090_h13_file_text_rules`                   R1, R3, R5, R6 / AC1, AC5
//! - `cr090_h14_sees_bar_committed_while_waiting`  R3 + Context (lock wait, fresh snapshot)
//! - `cr090_h15_no_change_and_clear_skip_check`    R2 (IS DISTINCT, > 0)
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::time::Duration;

use sqlx::{AssertSqlSafe, Row};

use super::db::{
    Apply, Db, MESSAGE, TRIGGER, assert_over_stamp, bar_on, code_only, guard_file, stamp,
};

const QTY: i64 = 50_000;

/// A trade of qty 50000 with RELEASED bars weighing 48000 (AC3 fixture).
async fn short_0_2(db: &Db) -> i64 {
    let t = db.trade(QTY).await;
    db.bar(t, 30_000, "RELEASED").await;
    db.bar(t, 18_000, "RELEASED").await;
    t
}

fn assert_unstamped(row: &super::db::TradeRow, version: i32, what: &str) {
    assert!(
        !row.stamped,
        "{what}: closed_short_at must stay NULL, got {row:?}"
    );
    assert_eq!(
        row.short_closed_qty, 0,
        "{what}: short_closed_qty must stay 0"
    );
    assert_eq!(row.version, version, "{what}: version must not move");
}

// ---------------------------------------------------------------- behaviour

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h01_exact_short_commits_as_app() {
    let db = Db::new("h01", Apply::All).await;
    let t = short_0_2(&db).await;
    let mut app = db.app().await;
    let n = stamp(&mut app, t, 2_000)
        .await
        .unwrap_or_else(|e| panic!("stamp of the real short (2000) must commit: {e}"));
    assert_eq!(n, 1);
    let row = db.row(t).await;
    assert!(row.stamped);
    assert_eq!(row.short_closed_qty, 2_000);
    let d = db.delivery(t).await;
    assert_eq!(
        d.delivered_qty + d.pending + d.short_closed_qty,
        QTY,
        "FR-17 identity after the real stamp: {d:?}"
    );
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h02_one_unit_over_is_rejected() {
    let db = Db::new("h02", Apply::All).await;
    let t = short_0_2(&db).await;
    let v0 = db.row(t).await.version;
    let mut app = db.app().await;
    assert_over_stamp(
        stamp(&mut app, t, 2_001).await,
        "stamp 2001 on a 2000 short",
    );
    assert_unstamped(&db.row(t).await, v0, "after the rejected 2001");
    // Far over, too.
    assert_over_stamp(
        stamp(&mut app, t, 50_000).await,
        "stamp 50000 on a 2000 short",
    );
    // i64::MAX must not commit; the error may be the guard or a bigint overflow in it.
    let huge = stamp(&mut app, t, i64::MAX).await;
    assert!(huge.is_err(), "stamp i64::MAX must not commit: {huge:?}");
    assert_unstamped(&db.row(t).await, v0, "after every rejected stamp");
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h03_g61_12_numbers() {
    // T2: qty 5.0, 4.7 delivered plus a 0.1 receipt counted as delivered = 4.8, short 0.2.
    let db = Db::new("h03", Apply::All).await;
    let t2 = db.trade(QTY).await;
    db.bar(t2, 47_000, "RELEASED").await;
    db.bar(t2, 1_000, "RECEIVED").await;
    let v0 = db.row(t2).await.version;
    let mut app = db.app().await;
    assert_over_stamp(
        stamp(&mut app, t2, 3_000).await,
        "over-stamp 0.3 on a 0.2 short",
    );
    assert_unstamped(&db.row(t2).await, v0, "T2 after the 0.3 over-stamp");
    let d = db.delivery(t2).await;
    assert_eq!(
        d.delivered_qty, 48_000,
        "RECEIVED counts as delivered: {d:?}"
    );
    assert_eq!(
        d.delivered_qty + d.pending + d.short_closed_qty,
        QTY,
        "{d:?}"
    );

    let n = stamp(&mut app, t2, 2_000)
        .await
        .unwrap_or_else(|e| panic!("positive control: stamp 0.2 must commit: {e}"));
    assert_eq!(n, 1);
    assert_eq!(db.row(t2).await.short_closed_qty, 2_000);
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h04_only_released_received_count() {
    // Delivered = 30000 RELEASED; PREVIEW / COMMITTED / BILLED / REVERSED are not delivered.
    let db = Db::new("h04", Apply::All).await;
    let mut trades = Vec::new();
    for _ in 0..2 {
        let t = db.trade(QTY).await;
        db.bar(t, 30_000, "RELEASED").await;
        for state in ["PREVIEW", "COMMITTED", "BILLED", "REVERSED"] {
            db.bar(t, 5_000, state).await;
        }
        trades.push(t);
    }
    let mut app = db.app().await;
    let n = stamp(&mut app, trades[0], 20_000)
        .await
        .unwrap_or_else(|e| {
            panic!("stamp 20000 = qty - RELEASED/RECEIVED weight must commit: {e}")
        });
    assert_eq!(n, 1);
    let v1 = db.row(trades[1]).await.version;
    assert_over_stamp(
        stamp(&mut app, trades[1], 20_001).await,
        "stamp 20001 with 30000 delivered on 50000",
    );
    assert_unstamped(&db.row(trades[1]).await, v1, "twin after 20001");
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h05_no_allocations_coalesces_to_zero() {
    let db = Db::new("h05", Apply::All).await;
    let a = db.trade(QTY).await;
    let b = db.trade(QTY).await;
    let mut app = db.app().await;
    let n = stamp(&mut app, a, QTY).await.unwrap_or_else(|e| {
        panic!("no allocations: stamp = qty must commit (equality passes): {e}")
    });
    assert_eq!(n, 1);
    let vb = db.row(b).await.version;
    assert_over_stamp(
        stamp(&mut app, b, QTY + 1).await,
        "no allocations: stamp qty+1",
    );
    assert_unstamped(&db.row(b).await, vb, "no-allocation twin");
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h06_over_delivered_plain_update_ok() {
    // FR-55 extra: delivered 52000 > qty 50000. Ordinary updates must not be blocked.
    let db = Db::new("h06", Apply::All).await;
    let t = db.trade(QTY).await;
    db.bar(t, 52_000, "RELEASED").await;
    let exact = db.trade(QTY).await;
    db.bar(exact, QTY, "RECEIVED").await;
    let mut app = db.app().await;
    for id in [t, exact] {
        let v0 = db.row(id).await.version;
        let r = sqlx::query("update trade set version = version + 1 where id = $1")
            .bind(id)
            .execute(&mut app)
            .await
            .unwrap_or_else(|e| panic!("plain version bump on trade {id} must commit: {e}"));
        assert_eq!(r.rows_affected(), 1);
        sqlx::query(
            "update trade set promised_date = current_date + 1, version = version + 1 where id = $1",
        )
        .bind(id)
        .execute(&mut app)
        .await
        .unwrap_or_else(|e| panic!("promised_date update on trade {id} must commit: {e}"));
        assert_eq!(db.row(id).await.version, v0 + 2);
    }
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h07_over_delivered_any_stamp_rejected() {
    let db = Db::new("h07", Apply::All).await;
    let extra = db.trade(QTY).await;
    db.bar(extra, 52_000, "RELEASED").await;
    let full = db.trade(QTY).await;
    db.bar(full, 25_000, "RELEASED").await;
    db.bar(full, 25_000, "RECEIVED").await;
    let mut app = db.app().await;
    for (id, what) in [(extra, "over-delivered"), (full, "fully delivered")] {
        let v0 = db.row(id).await.version;
        assert_over_stamp(stamp(&mut app, id, 1).await, &format!("{what}: stamp 1"));
        assert_unstamped(&db.row(id).await, v0, what);
    }
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h08_detail_names_the_numbers() {
    let db = Db::new("h08", Apply::All).await;
    let t = short_0_2(&db).await;
    let mut app = db.app().await;
    let pe = assert_over_stamp(stamp(&mut app, t, 2_001).await, "stamp 2001");
    let detail = pe.detail.unwrap_or_else(|| {
        panic!("R4: DETAIL must carry trade id, qty, delivered, short_closed_qty")
    });
    let tokens: Vec<&str> = detail
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .collect();
    for (what, n) in [
        ("trade id", t),
        ("qty", QTY),
        ("delivered", 48_000),
        ("short_closed_qty", 2_001),
    ] {
        assert!(
            tokens.contains(&n.to_string().as_str()),
            "DETAIL lacks {what} {n}: {detail:?}"
        );
    }
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h09_reject_then_real_stamp_identity() {
    let db = Db::new("h09", Apply::All).await;
    let t = short_0_2(&db).await;
    let v0 = db.row(t).await.version;
    let mut app = db.app().await;

    sqlx::query("begin").execute(&mut app).await.unwrap();
    assert_over_stamp(stamp(&mut app, t, 2_001).await, "2001 inside a txn");
    sqlx::query("rollback").execute(&mut app).await.unwrap();
    assert_unstamped(&db.row(t).await, v0, "after rollback");
    let d = db.delivery(t).await;
    assert!(!d.closed_short, "{d:?}");
    assert_eq!(d.status, "PART_DELIVERED", "{d:?}");
    assert_eq!(
        (d.delivered_qty, d.pending, d.short_closed_qty),
        (48_000, 2_000, 0),
        "FR-17 terms after the rejected stamp"
    );

    sqlx::query("begin").execute(&mut app).await.unwrap();
    assert_eq!(stamp(&mut app, t, 2_000).await.unwrap(), 1);
    sqlx::query("commit").execute(&mut app).await.unwrap();
    let d = db.delivery(t).await;
    assert!(d.closed_short, "{d:?}");
    assert_eq!(
        d.delivered_qty + d.pending + d.short_closed_qty,
        QTY,
        "{d:?}"
    );
    assert_eq!(db.row(t).await.version, v0 + 1);
    db.drop_db().await;
}

// ---------------------------------------------------------------- migration

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h10_migration_idempotent() {
    let db = Db::new("h10", Apply::All).await;
    let (file, text) = guard_file();
    db.apply_text(&text)
        .await
        .unwrap_or_else(|e| panic!("second apply of {file} must succeed: {e}"));
    db.apply_text(&text)
        .await
        .unwrap_or_else(|e| panic!("third apply of {file} must succeed: {e}"));
    let n: i64 = sqlx::query_scalar(
        "select count(*) from pg_trigger where tgrelid = 'trade'::regclass and tgname = $1",
    )
    .bind(TRIGGER)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(n, 1, "exactly one {TRIGGER} after re-apply");
    // Exactly one trigger on trade calls the guard function (no stray duplicate under another name).
    let callers: i64 = sqlx::query_scalar(
        "select count(*) from pg_trigger t where t.tgrelid = 'trade'::regclass and not t.tgisinternal \
           and t.tgfoid = (select tgfoid from pg_trigger where tgrelid = 'trade'::regclass and tgname = $1)",
    )
    .bind(TRIGGER)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(callers, 1);

    let t = short_0_2(&db).await;
    let mut app = db.app().await;
    assert_over_stamp(stamp(&mut app, t, 2_001).await, "after re-apply: 2001");
    assert_eq!(
        stamp(&mut app, t, 2_000).await.unwrap(),
        1,
        "after re-apply: 2000"
    );
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h11_trigger_shape() {
    let db = Db::new("h11", Apply::All).await;
    let r = sqlx::query(
        "select t.tgtype::int as tgtype, t.tgenabled::text as en, t.tgqual is not null as has_when, \
                pg_get_triggerdef(t.oid) as def, p.prosecdef, l.lanname::text as lang, \
                array(select a.attname::text from unnest(t.tgattr::int2[]) k \
                      join pg_attribute a on a.attrelid = t.tgrelid and a.attnum = k) as cols \
         from pg_trigger t join pg_proc p on p.oid = t.tgfoid join pg_language l on l.oid = p.prolang \
         where t.tgrelid = 'trade'::regclass and t.tgname = $1",
    )
    .bind(TRIGGER)
    .fetch_optional(&db.admin)
    .await
    .unwrap()
    .unwrap_or_else(|| panic!("{TRIGGER} not found on trade"));
    let tgtype: i32 = r.get("tgtype");
    // ROW(1) | BEFORE(2) | UPDATE(16); no INSERT / DELETE / TRUNCATE / INSTEAD.
    assert_eq!(tgtype, 1 | 2 | 16, "BEFORE UPDATE FOR EACH ROW only");
    assert_eq!(r.get::<String, _>("en"), "O", "trigger enabled");
    assert_eq!(
        r.get::<Vec<String>, _>("cols"),
        vec!["short_closed_qty".to_string()],
        "UPDATE OF short_closed_qty"
    );
    assert!(r.get::<bool, _>("has_when"), "R2: a WHEN clause");
    let def = r.get::<String, _>("def").to_lowercase();
    assert!(
        def.contains("is distinct from") && def.contains("> 0"),
        "R2 WHEN: IS DISTINCT FROM and > 0: {def}"
    );
    assert!(!r.get::<bool, _>("prosecdef"), "security invoker");
    assert_eq!(r.get::<String, _>("lang"), "plpgsql");

    // R6: 0209's guard and CHECK are still there and on.
    let immut: Option<String> = sqlx::query_scalar(
        "select tgenabled::text from pg_trigger where tgrelid = 'trade'::regclass \
           and tgname = 'trg_trade_closed_short_immut'",
    )
    .fetch_optional(&db.admin)
    .await
    .unwrap();
    assert_eq!(
        immut.as_deref(),
        Some("O"),
        "trg_trade_closed_short_immut kept and enabled"
    );
    let ck: i64 = sqlx::query_scalar(
        "select count(*) from pg_constraint where conrelid = 'trade'::regclass \
           and conname = 'trade_closed_short_pair_ck'",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(ck, 1);
    db.drop_db().await;
}

/// Relation / column / function ACLs, default ACLs and role attributes.
async fn privileges(db: &Db, skip_fn: Option<u32>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let q = [
        "select 'rel:' || c.relname, coalesce(c.relacl::text, '') from pg_class c \
           join pg_namespace n on n.oid = c.relnamespace where n.nspname = 'public'",
        "select 'col:' || c.relname || '.' || a.attname, a.attacl::text from pg_attribute a \
           join pg_class c on c.oid = a.attrelid join pg_namespace n on n.oid = c.relnamespace \
           where n.nspname = 'public' and a.attacl is not null",
        "select 'defacl:' || d.oid::text, d.defaclacl::text from pg_default_acl d",
        "select 'role:' || rolname, rolsuper::text || rolinherit::text || rolcreaterole::text || \
                rolcreatedb::text || rolcanlogin::text || rolreplication::text || \
                rolbypassrls::text || coalesce(rolconfig::text, '') \
           from pg_roles where rolname like 'toolaah%' or rolname = 'replicator'",
        "select 'member:' || r.rolname || '>' || m.rolname, '1' from pg_auth_members am \
           join pg_roles r on r.oid = am.roleid join pg_roles m on m.oid = am.member",
        "select 'nsp:' || nspname, coalesce(nspacl::text, '') from pg_namespace where nspname = 'public'",
    ];
    for sql in q {
        for r in sqlx::query(sql).fetch_all(&db.admin).await.unwrap() {
            out.insert(r.get::<String, _>(0), r.get::<String, _>(1));
        }
    }
    let skip = skip_fn.map(i64::from).unwrap_or(-1);
    for r in sqlx::query(
        "select 'fn:' || p.oid::regprocedure::text, coalesce(p.proacl::text, '') from pg_proc p \
           where p.pronamespace = 'public'::regnamespace and p.oid::bigint <> $1",
    )
    .bind(skip)
    .fetch_all(&db.admin)
    .await
    .unwrap()
    {
        out.insert(r.get::<String, _>(0), r.get::<String, _>(1));
    }
    out
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h12_grants_unchanged() {
    let db = Db::new("h12", Apply::AllButGuard).await;
    let before = privileges(&db, None).await;
    let (file, text) = guard_file();
    db.apply_text(&text)
        .await
        .unwrap_or_else(|e| panic!("apply {file} last: {e}"));
    let new_fn: i64 = sqlx::query_scalar(
        "select tgfoid::bigint from pg_trigger where tgrelid = 'trade'::regclass and tgname = $1",
    )
    .bind(TRIGGER)
    .fetch_one(&db.admin)
    .await
    .unwrap_or_else(|e| panic!("{TRIGGER} after applying {file}: {e}"));
    let after = privileges(&db, Some(u32::try_from(new_fn).unwrap())).await;
    let changed: Vec<String> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .map(|k| format!("{k}: {:?} -> {:?}", before.get(k), after.get(k)))
        .collect();
    assert!(
        changed.is_empty(),
        "{file} changed privileges or roles: {changed:#?}"
    );
    db.drop_db().await;
}

#[test]
fn cr090_h13_file_text_rules() {
    let (file, text) = guard_file();
    // R1: 0224 or the next free number (0222 / 0223 are taken or reserved).
    let num: u32 = file
        .get(..4)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("{file}: no 4-digit migration number"));
    assert!(num >= 224, "{file}: must be 0224 or later");
    let later_dupes: Vec<String> = super::db::migrations()
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| n != &file && n.starts_with(&file[..4]))
        .collect();
    assert!(
        later_dupes.is_empty(),
        "{file} shares its number with {later_dupes:?}"
    );

    // R1: header comment.
    let header: String = text
        .lines()
        .take_while(|l| l.trim().is_empty() || l.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    for needle in ["CR-090", "G-61-12", "D2", "FR-17"] {
        assert!(
            header.contains(needle),
            "{file}: header lacks {needle:?}:\n{header}"
        );
    }
    let lh = header.to_lowercase();
    assert!(
        lh.contains("owner") || lh.contains("superuser"),
        "header: applied by owner/superuser"
    );
    assert!(lh.contains("grant"), "header: says grants do not change");

    // AC5 / R3 / R6: nothing outside comments.
    let code = code_only(&text);
    let lc = code.to_lowercase();
    for bad in ["grant", "revoke", "role", "for update", "for share"] {
        assert!(!lc.contains(bad), "{file}: {bad:?} outside comments");
    }
    for bad in [
        "alter table",
        "create view",
        "create or replace view",
        "drop view",
        "trade_closed_short_immut",
        "trade_closed_short_pair_ck",
        "disable trigger",
        "create index",
        "create table",
    ] {
        assert!(!lc.contains(bad), "{file}: R6 forbids {bad:?}");
    }
    // R3 / R4.
    for need in [
        MESSAGE,
        "p0001",
        "released",
        "received",
        "coalesce",
        "allocation",
        "bar",
    ] {
        assert!(lc.contains(&need.to_lowercase()), "{file}: lacks {need:?}");
    }
    assert!(
        !lc.contains("security definer"),
        "{file}: security invoker only"
    );
    // R5: inside BEGIN; ... COMMIT;
    let stmts: Vec<&str> = lc
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    assert!(
        stmts
            .first()
            .is_some_and(|l| l.starts_with("begin") && l.ends_with(';')),
        "{file}: first statement must be BEGIN;"
    );
    assert_eq!(
        stmts.last().copied(),
        Some("commit;"),
        "{file}: last statement must be COMMIT;"
    );
}

// ---------------------------------------------------------------- concurrency and skips

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h14_sees_bar_committed_while_waiting() {
    let db = Db::new("h14", Apply::All).await;
    let t = short_0_2(&db).await; // 48000 delivered, short 2000
    let v0 = db.row(t).await.version;

    // Allocation writer: holds trade FOR SHARE and releases one more 2000 bar.
    let mut writer = db.owner_conn().await;
    sqlx::query("begin").execute(&mut writer).await.unwrap();
    sqlx::query("select 1 from trade where id = $1 for share")
        .bind(t)
        .execute(&mut writer)
        .await
        .unwrap();
    bar_on(
        &mut writer,
        db.commodity(),
        db.party(),
        t,
        2_000,
        "RELEASED",
    )
    .await;

    // Settle stamps the old short (2000) and must wait for the writer.
    let mut app = db.app().await;
    let pid: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&mut app)
        .await
        .unwrap();
    let task = tokio::spawn(async move {
        let r = stamp(&mut app, t, 2_000).await;
        (r, app)
    });
    let mut waited = false;
    for _ in 0..200 {
        let w: Option<String> =
            sqlx::query_scalar("select wait_event_type::text from pg_stat_activity where pid = $1")
                .bind(pid)
                .fetch_one(&db.admin)
                .await
                .unwrap();
        if w.as_deref() == Some("Lock") {
            waited = true;
            break;
        }
        // Pause on the server (the clippy config bans tokio::time::sleep).
        sqlx::query("select pg_sleep(0.05)")
            .execute(&db.admin)
            .await
            .unwrap();
    }
    assert!(
        waited,
        "stamp UPDATE never waited on the writer's FOR SHARE"
    );
    sqlx::query("commit").execute(&mut writer).await.unwrap();

    let (r, _app) = tokio::time::timeout(Duration::from_secs(20), task)
        .await
        .expect("stamp finished")
        .unwrap();
    assert_over_stamp(
        r,
        "stamp 2000 after a committed 2000 bar made delivery 50000 (guard must see it)",
    );
    assert_unstamped(&db.row(t).await, v0, "after the waited-out over-stamp");
    let d = db.delivery(t).await;
    assert_eq!((d.delivered_qty, d.short_closed_qty), (QTY, 0), "{d:?}");
    db.drop_db().await;
}

#[tokio::test]
#[ignore = "needs TOOLAAH_TEST_PG_URL"]
async fn cr090_h15_no_change_and_clear_skip_check() {
    let db = Db::new("h15", Apply::All).await;
    let t = db.trade(QTY).await;
    let bar = db.bar(t, 48_000, "RELEASED").await;
    let mut app = db.app().await;
    assert_eq!(stamp(&mut app, t, 2_000).await.unwrap(), 1);

    // Owner corrects the bar weight up: delivered 49000 + stamp 2000 > qty now.
    sqlx::query("update bar set weight = 49000 where id = $1")
        .bind(bar)
        .execute(&db.admin)
        .await
        .unwrap();

    // short_closed_qty named in SET but unchanged: the WHEN clause skips the check.
    let v = db.row(t).await.version;
    sqlx::query(
        "update trade set short_closed_qty = short_closed_qty, version = version + 1 where id = $1",
    )
    .bind(t)
    .execute(&mut app)
    .await
    .unwrap_or_else(|e| panic!("unchanged short_closed_qty must not run the check: {e}"));
    assert_eq!(db.row(t).await.version, v + 1);

    // 0213-style clear by the owner (immut trigger off): a clear to 0 never runs the check.
    let mut owner = db.owner_conn().await;
    let clear = sqlx::raw_sql(AssertSqlSafe(format!(
        "begin; \
         alter table trade disable trigger trg_trade_closed_short_immut; \
         update trade set closed_short_at = null, short_closed_qty = 0, version = version + 1 where id = {t}; \
         alter table trade enable trigger trg_trade_closed_short_immut; \
         commit;"
    )))
    .execute(&mut owner)
    .await;
    if let Err(e) = clear {
        let _ = sqlx::query("rollback").execute(&mut owner).await;
        panic!("clear of the stamp to 0 must not run the check: {e}");
    }
    let row = db.row(t).await;
    assert!(!row.stamped && row.short_closed_qty == 0, "{row:?}");
    assert_eq!(row.qty, QTY);
    db.drop_db().await;
}
