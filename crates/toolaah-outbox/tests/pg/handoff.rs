//! `PgHandoffStore`: every `HandoffStore` method in the caller's `Tx` (handoff/store.rs; sql/0002,
//! 0011, 0012, 0013, 0020, 0202, 0203).

use sqlx::PgPool;
use toolaah_clock::UtcTime;
use toolaah_outbox::handoff::{DestClass, GateRead, GateState, HandoffStore};
use toolaah_outbox::pg::PgHandoffStore;
use toolaah_ports::ErrorCode;
use toolaah_types::{OutboxId, PartyId};

use crate::{
    assert_code, count, db_now, exec, hold_outbox, must, seed, seed_held, stored, test_db,
};

const SEC: i64 = 1_000_000;
/// A party DM JID.
const DM: &str = "919800000001@s.whatsapp.net";

fn oid(id: i64) -> OutboxId {
    OutboxId::new(id)
}

/// Inserts a legal entity and a party with code `code`.
async fn seed_party(pool: &PgPool, code: &str) -> PartyId {
    let le: i64 = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ($1, '27AAAAA0000A1Z5') RETURNING id",
    )
    .bind(code)
    .fetch_one(pool)
    .await
    .unwrap();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $1, $2) RETURNING id",
    )
    .bind(code)
    .bind(le)
    .fetch_one(pool)
    .await
    .unwrap();
    PartyId::new(id)
}

async fn seed_number(pool: &PgPool, party: PartyId, number: &str) {
    sqlx::query("INSERT INTO party_number (party_id, wa_number) VALUES ($1, $2)")
        .bind(party.get())
        .bind(number)
        .execute(pool)
        .await
        .unwrap();
}

async fn seed_contact(pool: &PgPool, party: PartyId, number: &str) {
    sqlx::query("INSERT INTO party_contact (party_id, number) VALUES ($1, $2)")
        .bind(party.get())
        .bind(number)
        .execute(pool)
        .await
        .unwrap();
}

async fn seed_switch(pool: &PgPool, party: PartyId, on: bool) {
    sqlx::query("INSERT INTO party_send_switch (party_id, send_on) VALUES ($1, $2)")
        .bind(party.get())
        .bind(on)
        .execute(pool)
        .await
        .unwrap();
}

/// Inserts setting `key` at `ver` with JSON `value`.
async fn seed_setting(pool: &PgPool, key: &str, ver: i32, value: &str) {
    sqlx::query("INSERT INTO setting (key, ver, value, set_by) VALUES ($1, $2, $3::jsonb, 'test')")
        .bind(key)
        .bind(ver)
        .bind(value)
        .execute(pool)
        .await
        .unwrap();
}

async fn delete_setting(pool: &PgPool, key: &str) {
    sqlx::query("DELETE FROM setting WHERE key = $1")
        .bind(key)
        .execute(pool)
        .await
        .unwrap();
}

async fn seed_claim(pool: &PgPool, key: &str) {
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         VALUES ($1, 'IN_PROGRESS', 1, 1, now())",
    )
    .bind(key)
    .execute(pool)
    .await
    .unwrap();
}

// ---- share_claim ----

#[tokio::test]
async fn pg_share_claim_existing_and_missing_are_ok() {
    let Some(db) = test_db("share_claim").await else {
        return;
    };
    seed_claim(&db.pool, "k1").await;
    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    store.share_claim(&mut tx, "k1").await.unwrap();
    store.share_claim(&mut tx, "missing").await.unwrap();
    tx.commit().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_share_claim_blocked_is_busy() {
    let Some(db) = test_db("share_claim_blocked").await else {
        return;
    };
    seed_claim(&db.pool, "k1").await;
    let mut holder = db.pool.begin().await.unwrap();
    sqlx::query("SELECT key FROM msg_claim WHERE key = $1 FOR UPDATE")
        .bind("k1")
        .execute(&mut *holder)
        .await
        .unwrap();
    let mut tx = db.tx().await;
    assert_code(
        PgHandoffStore::new().share_claim(&mut tx, "k1").await,
        ErrorCode::Busy,
    );
    drop(holder);
    drop(tx);
    db.drop_schema().await;
}

// ---- lock_new ----

#[tokio::test]
async fn pg_lock_new_true_on_new_row() {
    let Some(db) = test_db("lock_new").await else {
        return;
    };
    let id = seed(&db.pool, "NEW", 0, None).await;
    let mut tx = db.tx().await;
    assert_eq!(PgHandoffStore::new().lock_new(&mut tx, id).await, Ok(true));
    // The lock is held: another claimant skips the row.
    let mut tx2 = db.tx().await;
    assert_eq!(
        PgHandoffStore::new().lock_new(&mut tx2, id).await,
        Ok(false)
    );
    drop(tx);
    drop(tx2);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_lock_new_not_new_is_false() {
    let Some(db) = test_db("lock_new_not_new").await else {
        return;
    };
    let claimed = seed(&db.pool, "CLAIMED", 0, Some(30 * SEC)).await;
    let held = seed_held(&db.pool, db_now(&db.pool).await).await;
    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    for id in [claimed, held, oid(404)] {
        assert_eq!(store.lock_new(&mut tx, id).await, Ok(false), "{id:?}");
    }
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_lock_new_locked_elsewhere_is_false() {
    let Some(db) = test_db("lock_new_locked").await else {
        return;
    };
    let id = seed(&db.pool, "NEW", 0, None).await;
    let holder = hold_outbox(&db.pool, id).await;
    let mut tx = db.tx().await;
    assert_eq!(PgHandoffStore::new().lock_new(&mut tx, id).await, Ok(false));
    drop(holder);
    drop(tx);
    db.drop_schema().await;
}

// ---- allowlist_version ----

#[tokio::test]
async fn pg_allowlist_version_is_highest_ver() {
    let Some(db) = test_db("allowlist_version").await else {
        return;
    };
    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    assert_eq!(store.allowlist_version(&mut tx).await, Ok(1));
    drop(tx);
    seed_setting(
        &db.pool,
        "lks_jid_allowlist",
        2,
        "[\"120363000000000001@g.us\"]",
    )
    .await;
    let mut tx = db.tx().await;
    assert_eq!(store.allowlist_version(&mut tx).await, Ok(2));
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_allowlist_version_missing_is_zero() {
    let Some(db) = test_db("allowlist_version_missing").await else {
        return;
    };
    delete_setting(&db.pool, "lks_jid_allowlist").await;
    let mut tx = db.tx().await;
    assert_eq!(
        PgHandoffStore::new().allowlist_version(&mut tx).await,
        Ok(0)
    );
    drop(tx);
    db.drop_schema().await;
}

// ---- number_parties ----

#[tokio::test]
async fn pg_number_parties_number_and_shared_contacts() {
    let Some(db) = test_db("number_parties").await else {
        return;
    };
    let a = seed_party(&db.pool, "A").await;
    let b = seed_party(&db.pool, "B").await;
    let c = seed_party(&db.pool, "C").await;
    let other = seed_party(&db.pool, "D").await;
    seed_number(&db.pool, b, "919800000001").await;
    seed_contact(&db.pool, c, "919800000001").await;
    seed_contact(&db.pool, a, "919800000001").await;
    // b also lists it as a contact: still one entry.
    seed_contact(&db.pool, b, "919800000001").await;
    seed_number(&db.pool, other, "919800000002").await;

    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    assert_eq!(store.number_parties(&mut tx, DM).await, Ok(vec![a, b, c]));
    // A device suffix is dropped.
    assert_eq!(
        store
            .number_parties(&mut tx, "919800000001:12@s.whatsapp.net")
            .await,
        Ok(vec![a, b, c])
    );
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_number_parties_empty_for_unknown_and_group() {
    let Some(db) = test_db("number_parties_empty").await else {
        return;
    };
    let a = seed_party(&db.pool, "A").await;
    seed_number(&db.pool, a, "919800000001").await;
    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    for jid in [
        "919811111111@s.whatsapp.net",
        "120363000000000001@g.us",
        "919800000001-1600000000@g.us",
        "@s.whatsapp.net",
        "' OR 1=1 --@s.whatsapp.net",
    ] {
        assert_eq!(
            store.number_parties(&mut tx, jid).await,
            Ok(vec![]),
            "{jid}"
        );
    }
    drop(tx);
    db.drop_schema().await;
}

// ---- read_gate ----

#[tokio::test]
async fn pg_read_gate_state_version_and_switches() {
    let Some(db) = test_db("read_gate").await else {
        return;
    };
    let on = seed_party(&db.pool, "ON").await;
    let off = seed_party(&db.pool, "OFF").await;
    let none = seed_party(&db.pool, "NONE").await;
    seed_switch(&db.pool, on, true).await;
    seed_switch(&db.pool, off, false).await;
    let store = PgHandoffStore::new();

    let mut tx = db.tx().await;
    assert_eq!(
        store.read_gate(&mut tx, &[]).await,
        Ok(GateRead {
            state: GateState::Closed,
            gate_version: 1,
            switches: vec![],
        })
    );
    drop(tx);

    seed_setting(
        &db.pool,
        "outbound_gate",
        2,
        "{\"state\": \"OPEN\", \"gate_version\": 2}",
    )
    .await;
    let mut tx = db.tx().await;
    assert_eq!(
        store.read_gate(&mut tx, &[none, off, on, off]).await,
        Ok(GateRead {
            state: GateState::Open,
            gate_version: 2,
            switches: vec![(on, true), (off, false), (none, false)],
        })
    );
    drop(tx);

    // A value other than {"state":"OPEN"} is CLOSED; a missing key is CLOSED at version 0.
    seed_setting(&db.pool, "outbound_gate", 3, "{\"state\": \"open\"}").await;
    let mut tx = db.tx().await;
    let read = store.read_gate(&mut tx, &[on]).await.unwrap();
    assert_eq!((read.state, read.gate_version), (GateState::Closed, 3));
    drop(tx);
    delete_setting(&db.pool, "outbound_gate").await;
    let mut tx = db.tx().await;
    let read = store.read_gate(&mut tx, &[on]).await.unwrap();
    assert_eq!((read.state, read.gate_version), (GateState::Closed, 0));
    assert_eq!(read.switches, vec![(on, true)]);
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_read_gate_blocked_by_gate_or_switch_lock_is_err() {
    let Some(db) = test_db("read_gate_blocked").await else {
        return;
    };
    let p = seed_party(&db.pool, "P").await;
    seed_switch(&db.pool, p, true).await;
    let store = PgHandoffStore::new();

    let mut holder = db.pool.begin().await.unwrap();
    exec_in(
        &mut holder,
        "SELECT 1 FROM setting WHERE key = 'outbound_gate' FOR UPDATE",
    )
    .await;
    let mut tx = db.tx().await;
    assert_code(store.read_gate(&mut tx, &[p]).await, ErrorCode::Busy);
    drop(tx);
    drop(holder);

    let mut holder = db.pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM party_send_switch WHERE party_id = $1 FOR UPDATE")
        .bind(p.get())
        .execute(&mut *holder)
        .await
        .unwrap();
    let mut tx = db.tx().await;
    assert_code(store.read_gate(&mut tx, &[p]).await, ErrorCode::Busy);
    drop(tx);
    drop(holder);
    db.drop_schema().await;
}

async fn exec_in(tx: &mut sqlx::Transaction<'static, sqlx::Postgres>, sql: &'static str) {
    sqlx::query(sql).execute(&mut **tx).await.unwrap();
}

// ---- setters ----

#[tokio::test]
async fn pg_set_dest_class_writes_only_dest_class() {
    let Some(db) = test_db("set_dest_class").await else {
        return;
    };
    let id = seed(&db.pool, "NEW", 0, None).await;
    let before = must(&db.pool, id).await;
    let store = PgHandoffStore::new();
    for (class, text) in [
        (DestClass::LksGroup, "lks_group"),
        (DestClass::WaJid, "wa_jid"),
        (DestClass::Email, "email"),
        (DestClass::Vault, "vault"),
        (DestClass::Internal, "internal"),
    ] {
        let mut tx = db.tx().await;
        store.set_dest_class(&mut tx, id, class).await.unwrap();
        tx.commit().await.unwrap();
        let mut want = before.clone();
        want.dest_class = Some(text.to_string());
        assert_eq!(must(&db.pool, id).await, want);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_set_held_writes_state_and_held_at_only() {
    let Some(db) = test_db("set_held").await else {
        return;
    };
    let id = seed(&db.pool, "NEW", 0, None).await;
    sqlx::query("UPDATE outbox SET attempts = 2 WHERE id = $1")
        .bind(id.get())
        .execute(&db.pool)
        .await
        .unwrap();
    let before = must(&db.pool, id).await;
    let at = 1_795_977_000_123_456;
    let mut tx = db.tx().await;
    PgHandoffStore::new()
        .set_held(&mut tx, id, UtcTime::from_unix_micros(at))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut want = before;
    want.state = "HELD_GATED".to_string();
    want.held_at = Some(at);
    assert_eq!(must(&db.pool, id).await, want);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_set_claimed_writes_state_lease_and_version() {
    let Some(db) = test_db("set_claimed").await else {
        return;
    };
    let store = PgHandoffStore::new();
    let until = db_now(&db.pool).await + 30 * SEC + 7;

    // Ungated: no version.
    let plain = seed(&db.pool, "NEW", 0, None).await;
    let before = must(&db.pool, plain).await;
    let mut tx = db.tx().await;
    store
        .set_claimed(&mut tx, plain, UtcTime::from_unix_micros(until), None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut want = before;
    want.state = "CLAIMED".to_string();
    want.claim_until = Some(until);
    want.gate_version = None;
    assert_eq!(must(&db.pool, plain).await, want);

    // Gated with a version passes outbox_v4_gated_claim.
    let gated = seed(&db.pool, "NEW", 0, None).await;
    let mut tx = db.tx().await;
    store
        .set_dest_class(&mut tx, gated, DestClass::WaJid)
        .await
        .unwrap();
    store
        .set_claimed(&mut tx, gated, UtcTime::from_unix_micros(until), Some(5))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let row = must(&db.pool, gated).await;
    assert_eq!(row.state, "CLAIMED");
    assert_eq!(row.gate_version, Some(5));
    assert_eq!(row.claim_until, Some(until));

    // Gated without a version breaks V4: an Err from the txn, nothing committed.
    let bad = seed(&db.pool, "NEW", 0, None).await;
    let mut tx = db.tx().await;
    store
        .set_dest_class(&mut tx, bad, DestClass::Email)
        .await
        .unwrap();
    assert_code(
        store
            .set_claimed(&mut tx, bad, UtcTime::from_unix_micros(until), None)
            .await,
        ErrorCode::Internal,
    );
    drop(tx);
    assert_eq!(must(&db.pool, bad).await.state, "NEW");
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_setters_unknown_is_not_found() {
    let Some(db) = test_db("setters_unknown").await else {
        return;
    };
    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    let ghost = oid(404);
    let err = assert_code(
        store.set_dest_class(&mut tx, ghost, DestClass::WaJid).await,
        ErrorCode::NotFound,
    );
    assert_eq!(err.detail, "outbox row not found");
    assert_code(
        store
            .set_held(&mut tx, ghost, UtcTime::from_unix_micros(0))
            .await,
        ErrorCode::NotFound,
    );
    assert_code(
        store
            .set_claimed(&mut tx, ghost, UtcTime::from_unix_micros(0), Some(1))
            .await,
        ErrorCode::NotFound,
    );
    drop(tx);
    db.drop_schema().await;
}

// ---- held_rows ----

#[tokio::test]
async fn pg_held_rows_only_held_ascending_exact() {
    let Some(db) = test_db("held_rows").await else {
        return;
    };
    let t = 1_795_977_000_000_001;
    let a = seed_held(&db.pool, t).await;
    seed(&db.pool, "NEW", 0, None).await;
    let b = seed_held(&db.pool, t - 86_400 * SEC + 999).await;
    let gone = seed_held(&db.pool, t).await;
    sqlx::query("UPDATE outbox SET state = 'HELD_EXPIRED' WHERE id = $1")
        .bind(gone.get())
        .execute(&db.pool)
        .await
        .unwrap();
    let mut tx = db.tx().await;
    assert_eq!(
        PgHandoffStore::new().held_rows(&mut tx).await,
        Ok(vec![
            (a, UtcTime::from_unix_micros(t)),
            (b, UtcTime::from_unix_micros(t - 86_400 * SEC + 999)),
        ])
    );
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_held_rows_empty() {
    let Some(db) = test_db("held_rows_empty").await else {
        return;
    };
    seed(&db.pool, "NEW", 0, None).await;
    let mut tx = db.tx().await;
    assert_eq!(PgHandoffStore::new().held_rows(&mut tx).await, Ok(vec![]));
    drop(tx);
    db.drop_schema().await;
}

// ---- trading_day_end ----

#[tokio::test]
async fn pg_trading_day_end_seeded_then_newer_ver() {
    let Some(db) = test_db("trading_day_end").await else {
        return;
    };
    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    assert_eq!(store.trading_day_end(&mut tx).await.as_deref(), Ok("00:00"));
    drop(tx);
    seed_setting(&db.pool, "outbox.trading_day_end", 2, "\"17:30\"").await;
    let mut tx = db.tx().await;
    assert_eq!(store.trading_day_end(&mut tx).await.as_deref(), Ok("17:30"));
    drop(tx);
    seed_setting(&db.pool, "outbox.trading_day_end", 3, "\"09:05\"").await;
    let mut tx = db.tx().await;
    assert_eq!(store.trading_day_end(&mut tx).await.as_deref(), Ok("09:05"));
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_trading_day_end_missing_is_midnight() {
    let Some(db) = test_db("trading_day_end_missing").await else {
        return;
    };
    delete_setting(&db.pool, "outbox.trading_day_end").await;
    let mut tx = db.tx().await;
    assert_eq!(
        PgHandoffStore::new()
            .trading_day_end(&mut tx)
            .await
            .as_deref(),
        Ok("00:00")
    );
    drop(tx);
    db.drop_schema().await;
}

// ---- expire ----

#[tokio::test]
async fn pg_expire_held_row_becomes_expired() {
    let Some(db) = test_db("expire").await else {
        return;
    };
    let id = seed_held(&db.pool, db_now(&db.pool).await).await;
    let before = must(&db.pool, id).await;
    let mut tx = db.tx().await;
    assert_eq!(PgHandoffStore::new().expire(&mut tx, id).await, Ok(true));
    tx.commit().await.unwrap();
    let mut want = before;
    want.state = "HELD_EXPIRED".to_string();
    assert_eq!(must(&db.pool, id).await, want);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_expire_not_held_is_false() {
    let Some(db) = test_db("expire_not_held").await else {
        return;
    };
    let new = seed(&db.pool, "NEW", 0, None).await;
    let expired = seed_held(&db.pool, db_now(&db.pool).await).await;
    exec(
        &db.pool,
        "UPDATE outbox SET state = 'HELD_EXPIRED' WHERE state = 'HELD_GATED'",
    )
    .await;
    let store = PgHandoffStore::new();
    let mut tx = db.tx().await;
    for id in [new, expired, oid(404)] {
        assert_eq!(store.expire(&mut tx, id).await, Ok(false), "{id:?}");
    }
    tx.commit().await.unwrap();
    assert_eq!(must(&db.pool, new).await.state, "NEW");
    assert_eq!(must(&db.pool, expired).await.state, "HELD_EXPIRED");
    db.drop_schema().await;
}

// ---- unsupported on the scalar Tx port ----

#[tokio::test]
async fn pg_read_row_unsupported_is_internal() {
    let Some(db) = test_db("read_row_unsupported").await else {
        return;
    };
    let id = seed(&db.pool, "NEW", 0, None).await;
    let before = must(&db.pool, id).await;
    let mut tx = db.tx().await;
    let err = assert_code(
        PgHandoffStore::new().read_row(&mut tx, id).await,
        ErrorCode::Internal,
    );
    assert!(err.detail.contains("defects.md (b)"), "{err:?}");
    // The txn is still usable: nothing ran on it.
    tx.commit().await.unwrap();
    assert_eq!(must(&db.pool, id).await, before);
    assert_eq!(count(&db.pool).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_load_allowlist_unsupported_is_internal() {
    let Some(db) = test_db("load_allowlist_unsupported").await else {
        return;
    };
    let mut tx = db.tx().await;
    let err = assert_code(
        PgHandoffStore::new().load_allowlist(&mut tx).await,
        ErrorCode::Internal,
    );
    assert!(err.detail.contains("defects.md (b)"), "{err:?}");
    tx.commit().await.unwrap();
    assert_eq!(stored(&db.pool, oid(1)).await, None);
    db.drop_schema().await;
}
