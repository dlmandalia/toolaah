#![cfg(feature = "postgres")]
//! CR-197 (D-677, G7 F-4): `contracts/sql/0213_revert_auto_closed_short.sql` with n = 3 on real
//! PG16. A fresh `cr197_m0213_<pid>` schema gets every migration before 0213, then the fixture:
//! three auto-stamped trades A-1..A-3 (no settlement event), an unstamped U-1 and an FR-162
//! settled S-1 with a chained SHORT_PRICE_DIFF event. 0213 is applied once (reverts, events, hash
//! chain, asks, posts, controls, trigger) and again (a clean no-op).
//!
//! The chain is checked with this test's own canonical payload v1 helper (`pg_temp`, a name other
//! than the migration's, on a connection that never runs 0213), pinned by the ledger golden
//! vector. Without `TOOLAAH_TEST_DB_URL` the test prints `SKIP db: TOOLAAH_TEST_DB_URL unset` and
//! returns (or panics under `TOOLAAH_REQUIRE_PG=1`).

mod support;

use std::collections::BTreeMap;

use sqlx::PgConnection;

const M0213_SQL: &str = include_str!("../../../../contracts/sql/0213_revert_auto_closed_short.sql");

/// `DIGEST_MINIMAL_GENESIS` of `crates/toolaah-ledger/tests/append/append_payload.rs`.
const GOLDEN: &str = "2eb2cd93049a8be61d4152e9f1fbf70042d17154618aef37508626925ad612ce";

const JID: &str = "120363000000000001@g.us";
const SETTLED_AFTER: &str = r#"{"kind":"SHORT_PRICE_DIFF","rate_paise":9050000,"short_qty_e4":2000,"sign_rule":"deliverer_pays"}"#;

/// Canonical payload v1 field by field, as `crates/toolaah-ledger/src/append/payload.rs`:
/// `str` is a u64 BE byte length then UTF-8, `opt(x)` is `0x00` or `0x01` then x. `parse`,
/// `unit_snapshot` and `asset_sha256` are encoded absent; the chain walk asserts they are NULL.
const HASH_HELPER: &str = r"
CREATE FUNCTION pg_temp.cr197_str(s text) RETURNS bytea LANGUAGE sql IMMUTABLE AS $f$
    SELECT int8send(octet_length(convert_to(s, 'UTF8'))::bigint) || convert_to(s, 'UTF8')
$f$;
CREATE FUNCTION pg_temp.cr197_opt_str(s text) RETURNS bytea LANGUAGE sql IMMUTABLE AS $f$
    SELECT CASE WHEN s IS NULL THEN '\x00'::bytea ELSE '\x01'::bytea || pg_temp.cr197_str(s) END
$f$;
CREATE FUNCTION pg_temp.cr197_event_hash(
    p_prev bytea, p_seq bigint, p_reverses bigint, p_at_us bigint, p_actor text, p_source text,
    p_action text, p_object_type text, p_object_id text, p_before text, p_after text,
    p_version int, p_msg_id text
) RETURNS bytea LANGUAGE sql IMMUTABLE AS $f$
    SELECT sha256(
        p_prev
        || '\x746f6f6c6161682e6576656e742e7631'::bytea
        || int8send(p_seq)
        || CASE WHEN p_reverses IS NULL THEN '\x00'::bytea ELSE '\x01'::bytea || int8send(p_reverses) END
        || int8send(p_at_us)
        || pg_temp.cr197_str(p_actor)
        || pg_temp.cr197_str(p_source)
        || pg_temp.cr197_str(p_action)
        || pg_temp.cr197_str(p_object_type)
        || pg_temp.cr197_str(p_object_id)
        || pg_temp.cr197_opt_str(p_before)
        || pg_temp.cr197_opt_str(p_after)
        || int4send(p_version)
        || pg_temp.cr197_opt_str(p_msg_id)
        || '\x00'::bytea
        || '\x00'::bytea
        || '\x00'::bytea
    )
$f$;
";

/// The `minimal_event()` digest from the genesis head, hex.
const GOLDEN_SQL: &str = "SELECT encode(pg_temp.cr197_event_hash(decode(repeat('00', 32), 'hex'), \
     1, NULL, 1764000000000000, 'op1', 'ui', 'trade.create', 'trade', '42', NULL, NULL, 1, NULL), 'hex')";

/// One open silver sell trade of party `$1`, as `evidence/U2.56/sql/00_prelude.sql`'s `u256_trade`.
const TRADE_SQL: &str = "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, \
     commodity_id, qty, tax_profile, price_state, serial, ref, source, trade_day) \
     VALUES ('sell', 'normal', 'FIXED_MCX', $1, (SELECT id FROM commodity WHERE code = 'silver'), \
     $2, '{}', 'OPEN_PRICED', $3, $4, 'ui', DATE '2026-12-01') RETURNING id";

/// The auto-stamp the old path wrote.
const STAMP_SQL: &str = "UPDATE trade SET closed_short_at = clock_timestamp(), \
     short_closed_qty = $2, version = version + 1 WHERE id = $1";

/// Every event with this test's own hash recomputed; `at` in unix microseconds, `before` /
/// `after` as `jsonb::text`.
const CHAIN_SQL: &str = "SELECT seq, prev_hash, hash, \
     pg_temp.cr197_event_hash(prev_hash, seq, reverses_seq, \
     (extract(epoch FROM at) * 1000000)::bigint, actor, source, action, object_type, object_id, \
     before::text, after::text, version, msg_id), \
     parse IS NULL AND unit_snapshot IS NULL AND asset_sha256 IS NULL \
     FROM event ORDER BY seq";

/// Rows the test compares before and after each apply.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    /// `to_jsonb(t)::text` by trade id.
    trades: BTreeMap<i64, String>,
    events: i64,
    asks: i64,
    outbox: i64,
    max_ask: i64,
    max_outbox: i64,
    head: (i64, Vec<u8>),
    /// `to_jsonb(s)::text` of the `ASK` series of the issuer, if any.
    series: Option<String>,
}

async fn snapshot(c: &mut PgConnection, issuer: i64) -> Snapshot {
    let trades: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, to_jsonb(t)::text FROM trade t ORDER BY id")
            .fetch_all(&mut *c)
            .await
            .unwrap();
    let (events, asks, outbox, max_ask, max_outbox): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM event), (SELECT count(*) FROM ask), \
         (SELECT count(*) FROM outbox), (SELECT coalesce(max(id), 0) FROM ask), \
         (SELECT coalesce(max(id), 0) FROM outbox)",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let head = sqlx::query_as("SELECT last_seq, last_hash FROM ledger_head WHERE id = 1")
        .fetch_one(&mut *c)
        .await
        .unwrap();
    let series = sqlx::query_scalar(
        "SELECT to_jsonb(s)::text FROM series s WHERE issuer_id = $1 AND kind = 'ASK'",
    )
    .bind(issuer)
    .fetch_optional(&mut *c)
    .await
    .unwrap();
    Snapshot {
        trades: trades.into_iter().collect(),
        events,
        asks,
        outbox,
        max_ask,
        max_outbox,
        head,
        series,
    }
}

/// `(version, short_closed_qty, to_jsonb(closed_short_at)::text)` of each trade by id.
async fn stamps(c: &mut PgConnection) -> BTreeMap<i64, (i32, i64, String)> {
    let rows: Vec<(i64, i32, i64, String)> = sqlx::query_as(
        "SELECT id, version, short_closed_qty, \
         coalesce(to_jsonb(closed_short_at), 'null'::jsonb)::text FROM trade",
    )
    .fetch_all(&mut *c)
    .await
    .unwrap();
    rows.into_iter().map(|r| (r.0, (r.1, r.2, r.3))).collect()
}

/// `(next_no, version)` of the `ASK` series of `issuer`.
async fn series_no(c: &mut PgConnection, issuer: i64) -> Option<(i32, i32)> {
    sqlx::query_as("SELECT next_no, version FROM series WHERE issuer_id = $1 AND kind = 'ASK'")
        .bind(issuer)
        .fetch_optional(&mut *c)
        .await
        .unwrap()
}

async fn apply_0213(c: &mut PgConnection, round: &str) {
    if let Err(e) = sqlx::raw_sql(M0213_SQL).execute(&mut *c).await {
        panic!("0213 {round} apply failed: {e}");
    }
}

/// `(seq, prev_hash, hash, recomputed hash, parse / unit_snapshot / asset_sha256 all NULL)`.
type ChainRow = (i64, Vec<u8>, Vec<u8>, Vec<u8>, bool);

/// Walks the whole chain from the genesis hash with the test's helper; returns the event count.
async fn verify_chain(c: &mut PgConnection) -> usize {
    let rows: Vec<ChainRow> = sqlx::query_as(CHAIN_SQL).fetch_all(&mut *c).await.unwrap();
    let mut prev = vec![0u8; 32];
    let mut prev_seq = 0;
    for (seq, prev_hash, hash, recomputed, plain) in &rows {
        assert_eq!(*seq, prev_seq + 1, "event seq {seq} follows seq {prev_seq}");
        assert!(
            *plain,
            "event {seq}: parse / unit_snapshot / asset_sha256 set; the helper encodes them absent"
        );
        assert_eq!(
            hex(prev_hash),
            hex(&prev),
            "event {seq}: prev_hash is not the previous row's hash"
        );
        assert_eq!(
            hex(hash),
            hex(recomputed),
            "event {seq}: stored hash vs the test helper's recompute"
        );
        prev.clone_from(hash);
        prev_seq = *seq;
    }
    let (head_seq, head_hash): (i64, Vec<u8>) =
        sqlx::query_as("SELECT last_seq, last_hash FROM ledger_head WHERE id = 1")
            .fetch_one(&mut *c)
            .await
            .unwrap();
    assert_eq!(
        (head_seq, hex(&head_hash)),
        (prev_seq, hex(&prev)),
        "ledger_head vs the last event (seq, hash)"
    );
    rows.len()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// One fixture trade: its ref, id and the auto-stamp qty (0 for U-1).
struct Fixture {
    reference: &'static str,
    id: i64,
    qty: i64,
}

#[tokio::test]
async fn m0213_nonzero_reverts_three_and_rerun_is_noop() {
    let Some(db) = support::test_db().await else {
        return;
    };
    // `h` seeds and verifies with the test's hash helper; `m` only applies 0213.
    let mut h = db.conn().await;
    let mut m = db.conn().await;
    sqlx::raw_sql(HASH_HELPER).execute(&mut h).await.unwrap();
    let golden: String = sqlx::query_scalar(GOLDEN_SQL)
        .fetch_one(&mut h)
        .await
        .unwrap();
    assert_eq!(golden, GOLDEN, "test hash helper vs minimal_event() golden");
    println!("golden: the test's cr197_event_hash reproduces {GOLDEN}");

    // Seed: issuer, legal entity, party, settings.
    let issuer: i64 = sqlx::query_scalar(
        "INSERT INTO issuer (legal_co, gstin, fy_series) \
         VALUES ('LKS Bullion', '27AAAAA0000A1Z5', '26-27') RETURNING id",
    )
    .fetch_one(&mut h)
    .await
    .unwrap();
    let le: i64 = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ('Client Co', '27BBBBB0000B1Z5') RETURNING id",
    )
    .fetch_one(&mut h)
    .await
    .unwrap();
    let party: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ('CLIENT', 'Client', $1) \
         RETURNING id",
    )
    .bind(le)
    .fetch_one(&mut h)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO setting (key, ver, value, set_by) VALUES \
         ('fr60_delivery_jid', 1, to_jsonb($1::text), 'cr197'), \
         ('default_issuer', 1, to_jsonb($2::bigint), 'cr197')",
    )
    .bind(JID)
    .bind(issuer)
    .execute(&mut h)
    .await
    .unwrap();

    // Trades, inserted interleaved so ascending id is not insert order of the stamped ones.
    let mut fx = Vec::new();
    for (serial, reference, qty) in [
        (9301, "A-1", 2000),
        (9201, "S-1", 2000),
        (9302, "A-2", 12500),
        (9401, "U-1", 0),
        (9303, "A-3", 3000),
    ] {
        let id: i64 = sqlx::query_scalar(TRADE_SQL)
            .bind(party)
            .bind(100_000_i64)
            .bind(serial)
            .bind(reference)
            .fetch_one(&mut h)
            .await
            .unwrap();
        if qty > 0 {
            sqlx::query(STAMP_SQL)
                .bind(id)
                .bind(qty)
                .execute(&mut h)
                .await
                .unwrap();
        }
        fx.push(Fixture { reference, id, qty });
    }
    let by_ref = |r: &str| fx.iter().find(|f| f.reference == r).unwrap();
    let (s1, u1) = (by_ref("S-1").id, by_ref("U-1").id);
    let autos: Vec<&Fixture> = ["A-1", "A-2", "A-3"].into_iter().map(by_ref).collect();

    // S-1's FR-162 settlement event, chained under the head lock with the test's helper.
    let mut t = sqlx::Connection::begin(&mut h).await.unwrap();
    let (last_seq, last_hash): (i64, Vec<u8>) =
        sqlx::query_as("SELECT last_seq, last_hash FROM ledger_head WHERE id = 1 FOR UPDATE")
            .fetch_one(&mut *t)
            .await
            .unwrap();
    let (s1_seq, s1_hash): (i64, Vec<u8>) = sqlx::query_as(
        "INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, \
         object_id, after, version) \
         SELECT $1 + 1, $2, pg_temp.cr197_event_hash($2, $1 + 1, NULL, \
         (extract(epoch FROM x.at) * 1000000)::bigint, 'ui', 'ui', 'extra_short_settlement', \
         'trade', $3::text, NULL, $4::jsonb::text, x.version, NULL), \
         x.at, 'ui', 'ui', 'extra_short_settlement', 'trade', $3::text, $4::jsonb, x.version \
         FROM (SELECT clock_timestamp() AS at, version FROM trade WHERE id = $3) x \
         RETURNING seq, hash",
    )
    .bind(last_seq)
    .bind(&last_hash)
    .bind(s1)
    .bind(SETTLED_AFTER)
    .fetch_one(&mut *t)
    .await
    .unwrap_or_else(|e| panic!("S-1 settlement event (0212 guard must accept it): {e}"));
    sqlx::query("UPDATE ledger_head SET last_seq = $1, last_hash = $2 WHERE id = 1")
        .bind(s1_seq)
        .bind(&s1_hash)
        .execute(&mut *t)
        .await
        .unwrap();
    t.commit().await.unwrap();
    let seeded = verify_chain(&mut h).await;
    println!(
        "fixture: A-1..A-3 auto-stamped, U-1 unstamped, S-1 settled at seq {s1_seq}; chain {seeded} events ok"
    );

    // Snapshot, then the first apply.
    let before = snapshot(&mut h, issuer).await;
    let old = stamps(&mut h).await;
    let series_before = series_no(&mut h, issuer).await;
    apply_0213(&mut m, "first").await;
    let after = snapshot(&mut h, issuer).await;
    let new = stamps(&mut h).await;

    // (a) Exactly A-1..A-3 changed: stamp cleared, version + 1.
    let changed: Vec<i64> = after
        .trades
        .iter()
        .filter(|(id, row)| before.trades.get(id) != Some(row))
        .map(|(id, _)| *id)
        .collect();
    let auto_ids: Vec<i64> = autos.iter().map(|a| a.id).collect();
    assert_eq!(changed, auto_ids, "trades changed by 0213 vs A-1, A-2, A-3");
    for a in &autos {
        let (ov, oq, _) = &old[&a.id];
        let (nv, nq, nat) = &new[&a.id];
        assert_eq!(*oq, a.qty, "{} short_closed_qty before 0213", a.reference);
        assert_eq!(
            (*nq, nat.as_str(), *nv),
            (0, "null", ov + 1),
            "{} (short_closed_qty, closed_short_at, version) after 0213; version before {ov}",
            a.reference
        );
    }
    println!("(a) reverted: A-1, A-2, A-3 closed_short_at NULL, short_closed_qty 0, version + 1");

    // (b) Three events at old_last_seq + 1..3 in ascending trade id.
    type Ev = (
        i64,
        String,
        String,
        String,
        String,
        String,
        i32,
        String,
        i64,
        i64,
        bool,
        String,
    );
    let events: Vec<Ev> = sqlx::query_as(
        "SELECT seq, action, actor, source, object_type, object_id, version, \
         (before->'closed_short_at')::text, (before->>'short_closed_qty')::bigint, \
         (SELECT count(*) FROM jsonb_object_keys(before)), \
         after = '{\"closed_short_at\": null, \"short_closed_qty\": 0}'::jsonb, after::text \
         FROM event WHERE seq > $1 ORDER BY seq",
    )
    .bind(before.head.0)
    .fetch_all(&mut h)
    .await
    .unwrap();
    assert_eq!(
        after.events - before.events,
        3,
        "new event rows: {} -> {}",
        before.events,
        after.events
    );
    assert_eq!(
        events.len(),
        3,
        "events after seq {}: {events:?}",
        before.head.0
    );
    for (i, (e, a)) in events.iter().zip(&autos).enumerate() {
        let (ov, oq, oat) = &old[&a.id];
        let r = a.reference;
        let want_seq = before.head.0 + 1 + i64::try_from(i).unwrap();
        assert_eq!(e.0, want_seq, "{r}: event seq vs old last_seq + {}", i + 1);
        assert_eq!(
            e.1, "auto_closed_short_reverted",
            "{r}: action at seq {}",
            e.0
        );
        assert_eq!(
            (e.2.as_str(), e.3.as_str(), e.4.as_str()),
            ("system", "system", "trade"),
            "{r}: (actor, source, object_type) at seq {}",
            e.0
        );
        assert_eq!(e.5, a.id.to_string(), "{r}: object_id at seq {}", e.0);
        assert_eq!(e.6, ov + 1, "{r}: event version vs the trade's new version");
        assert_eq!(
            (e.7.as_str(), e.8, e.9),
            (oat.as_str(), *oq, 2),
            "{r}: before (closed_short_at, short_closed_qty, key count) at seq {}",
            e.0
        );
        assert!(
            e.10,
            "{r}: after at seq {} is {}, want {{\"closed_short_at\": null, \"short_closed_qty\": 0}}",
            e.0, e.11
        );
    }
    println!(
        "(b) events: 3 auto_closed_short_reverted at seq {}..{} for A-1, A-2, A-3 in ascending trade id",
        before.head.0 + 1,
        before.head.0 + 3
    );

    // (c) The whole chain recomputes with the test's helper and ends at ledger_head.
    let walked = verify_chain(&mut h).await;
    assert_eq!(
        i64::try_from(walked).unwrap(),
        after.head.0,
        "events walked vs ledger_head.last_seq"
    );
    println!(
        "(c) chain: {walked} events from genesis recompute with cr197_event_hash; ledger_head = seq {}",
        after.head.0
    );

    // (d) Three OPEN carry_settle asks with consecutive q_no and their wa_reply posts.
    let first_no = series_before.map_or(1, |s| s.0);
    let asks: Vec<(i64, String, String, String, String, i64, String)> = sqlx::query_as(
        "SELECT id, q_no, kind, state, payload->>'trade_id', (payload->>'short_qty_e4')::bigint, \
         chat_jid FROM ask WHERE id > $1 ORDER BY id",
    )
    .bind(before.max_ask)
    .fetch_all(&mut h)
    .await
    .unwrap();
    assert_eq!(after.asks - before.asks, 3, "new ask rows: {asks:?}");
    assert_eq!(asks.len(), 3, "asks after id {}: {asks:?}", before.max_ask);
    for (i, (k, a)) in asks.iter().zip(&autos).enumerate() {
        let r = a.reference;
        let want_q = format!("Q-{:03}", first_no + i32::try_from(i).unwrap());
        assert_eq!(
            (k.1.as_str(), k.2.as_str(), k.3.as_str()),
            (want_q.as_str(), "carry_settle", "OPEN"),
            "{r}: ask {} (q_no, kind, state)",
            k.0
        );
        assert_eq!(
            (k.4.as_str(), k.5, k.6.as_str()),
            (a.id.to_string().as_str(), a.qty, JID),
            "{r}: ask {} (payload.trade_id, payload.short_qty_e4, chat_jid)",
            k.0
        );
    }
    let series_after = series_no(&mut h, issuer).await;
    assert_eq!(
        series_after.map(|s| s.0),
        Some(first_no + 3),
        "ASK series next_no: before {series_before:?}, after {series_after:?}"
    );
    let posts: Vec<(String, String)> =
        sqlx::query_as("SELECT kind, payload->>'text' FROM outbox WHERE id > $1 ORDER BY id")
            .bind(before.max_outbox)
            .fetch_all(&mut h)
            .await
            .unwrap();
    assert_eq!(
        after.outbox - before.outbox,
        3,
        "new outbox rows: {posts:?}"
    );
    assert_eq!(
        posts.len(),
        3,
        "outbox after id {}: {posts:?}",
        before.max_outbox
    );
    for ((kind, text), (k, a)) in posts.iter().zip(asks.iter().zip(&autos)) {
        let r = a.reference;
        assert_eq!(kind, "wa_reply", "{r}: outbox kind for {}", k.1);
        assert!(
            text.starts_with(&format!("{} ", k.1)),
            "{r}: wa_reply text {text:?} starts with q_no {}",
            k.1
        );
        assert!(
            text.contains(&format!(" Short on {r}: ")),
            "{r}: wa_reply text {text:?} names the trade"
        );
    }
    println!(
        "(d) asks: {} OPEN carry_settle, next_no {first_no} -> {}; 3 wa_reply posts",
        asks.iter()
            .map(|k| k.1.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        first_no + 3
    );

    // (e) U-1 and S-1 untouched; nothing new references them.
    for (r, id) in [("U-1", u1), ("S-1", s1)] {
        assert_eq!(
            after.trades.get(&id),
            before.trades.get(&id),
            "{r}: to_jsonb(trade) after 0213 vs the snapshot"
        );
        let (events, asks, posts): (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM event WHERE object_type = 'trade' AND object_id = $1::text \
             AND seq <> $2), \
             (SELECT count(*) FROM ask WHERE payload->>'trade_id' = $1::text), \
             (SELECT count(*) FROM outbox WHERE position(' ' || $3 || ':' IN payload->>'text') > 0)",
        )
        .bind(id)
        .bind(s1_seq)
        .bind(r)
        .fetch_one(&mut h)
        .await
        .unwrap();
        assert_eq!(
            (events, asks, posts),
            (0, 0, 0),
            "{r}: (events other than S-1's settlement at seq {s1_seq}, asks, posts) naming it"
        );
    }
    println!(
        "(e) controls: U-1 and S-1 unchanged; no event, ask or post names them (S-1 keeps seq {s1_seq})"
    );

    // (f) The immutability trigger is on again.
    let enabled: String = sqlx::query_scalar(
        "SELECT tgenabled::text FROM pg_trigger \
         WHERE tgrelid = 'trade'::regclass AND tgname = 'trg_trade_closed_short_immut'",
    )
    .fetch_one(&mut h)
    .await
    .unwrap();
    assert_eq!(
        enabled, "O",
        "trg_trade_closed_short_immut tgenabled after 0213"
    );
    println!("(f) trigger: trg_trade_closed_short_immut tgenabled = O");

    // Second apply: a clean no-op.
    let again = snapshot(&mut h, issuer).await;
    apply_0213(&mut m, "second").await;
    let rerun = snapshot(&mut h, issuer).await;
    assert_eq!(
        rerun.trades, again.trades,
        "trade rows (to_jsonb) after the rerun"
    );
    assert_eq!(
        (rerun.events, rerun.asks, rerun.outbox),
        (again.events, again.asks, again.outbox),
        "(event, ask, outbox) counts after the rerun"
    );
    assert_eq!(rerun.head, again.head, "ledger_head after the rerun");
    assert_eq!(rerun.series, again.series, "ASK series row after the rerun");
    println!(
        "rerun: no-op (trades, counts event {} ask {} outbox {}, ledger_head seq {}, ASK series unchanged)",
        rerun.events, rerun.asks, rerun.outbox, rerun.head.0
    );

    drop(h);
    drop(m);
    db.drop_schema().await;
}
