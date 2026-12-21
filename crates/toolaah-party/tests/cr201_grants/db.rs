//! #954 (0230): the contact and send-switch store writes run as `toolaah_app` through the real
//! `PgContactStore` and `PgSendSwitchStore`; UPDATE of a `party_contact` column other than
//! `nickname`, DELETE on `party_send_switch` and TRUNCATE on both tables stay refused with 42501.
//! Fixtures are seeded on the owner connection.

use sqlx::Connection;
use toolaah_party::contacts::{ContactInsert, ContactStore, NewContact};
use toolaah_party::party_service::CondWrite;
use toolaah_party::pg::{PgContactStore, PgSendSwitchStore};
use toolaah_party::send_switch::{SendSwitch, SendSwitchStore};
use toolaah_types::{PartyId, Version};

use crate::harness::{exec, expect_denied, run, seed, seed_bare_party};

/// `crates/toolaah-outbox/src/pg/handoff.rs:36` `SHARE_SWITCH` (private to toolaah-outbox, which this
/// crate cannot depend on).
const SHARE_SWITCH: &str = "SELECT CASE WHEN send_on THEN 1 ELSE 0 END::bigint \
     FROM party_send_switch WHERE party_id = $1 ORDER BY party_id FOR SHARE";

fn contact(number: &str) -> NewContact {
    NewContact {
        number: number.to_owned(),
        nickname: "Ravi".to_owned(),
        source_msg_id: "msg-1".to_owned(),
    }
}

/// `INSERT_CONTACT` (`ON CONFLICT ... DO NOTHING RETURNING id`), `UPDATE_NICKNAME` and
/// `DELETE_CONTACT` through `PgContactStore` on a `toolaah_app` pool.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr201_grants_contact_insert_update_delete() {
    run("cr201_contact", |db| async move {
        let party = PartyId::new(seed(&mut db.su().await).await);
        let pool = db.app_pool().await;
        let store = PgContactStore::new(pool.clone());

        let id = match store.insert_contact(party, contact("+910000000002")).await {
            Ok(ContactInsert::Inserted(id)) => id,
            Ok(ContactInsert::Duplicate) => panic!("first insert_contact is a duplicate"),
            Err(e) => {
                // The store maps every DB error to a fixed INTERNAL; rerun a plain INSERT on the
                // same login to show the SQLSTATE behind it.
                let probe =
                    sqlx::query("INSERT INTO party_contact (party_id, number) VALUES ($1, $2)")
                        .bind(party.get())
                        .bind("+910000000002")
                        .execute(&pool)
                        .await;
                panic!("insert_contact as toolaah_app failed: {e:?}; the same INSERT: {probe:?}")
            }
        };
        assert_eq!(
            store
                .insert_contact(party, contact("+910000000002"))
                .await
                .unwrap(),
            ContactInsert::Duplicate
        );

        assert!(
            store
                .update_nickname(party, id, "Ravi bhai".to_owned())
                .await
                .unwrap()
        );
        let row = store.get_contact(party, id).await.unwrap().unwrap();
        assert_eq!(row.nickname, "Ravi bhai");

        assert!(store.delete_contact(party, id).await.unwrap());
        assert_eq!(store.get_contact(party, id).await.unwrap(), None);
        // Only the deleted row is gone; the seeded contact stays.
        assert_eq!(store.list_contacts(party).await.unwrap().len(), 1);
        pool.close().await;
    })
    .await;
}

/// `INSERT_SWITCH` and the versioned `UPDATE_SWITCH` through `PgSendSwitchStore` on a
/// `toolaah_app` pool, then `SHARE_SWITCH` in a transaction on a `toolaah_app` connection.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr201_grants_switch_insert_update_share() {
    run("cr201_switch", |db| async move {
        let mut su = db.su().await;
        let seeded = seed(&mut su).await;
        let party = PartyId::new(seed_bare_party(&mut su).await);
        let pool = db.app_pool().await;
        let store = PgSendSwitchStore::new(pool.clone());

        let off = SendSwitch {
            party_id: party,
            send_on: false,
            version: Version::new(1),
        };
        assert_eq!(store.insert_switch(off).await.unwrap(), CondWrite::Applied);
        assert_eq!(store.get_switch(party).await.unwrap(), Some(off));

        let on = SendSwitch {
            send_on: true,
            version: Version::new(2),
            ..off
        };
        assert_eq!(
            store.update_switch(Version::new(1), on).await.unwrap(),
            CondWrite::Applied
        );
        assert_eq!(store.get_switch(party).await.unwrap(), Some(on));
        let stale = SendSwitch {
            send_on: false,
            version: Version::new(2),
            ..off
        };
        assert_eq!(
            store.update_switch(Version::new(1), stale).await.unwrap(),
            CondWrite::Stale
        );
        assert_eq!(store.get_switch(party).await.unwrap(), Some(on));
        pool.close().await;

        let mut app = db.app().await;
        let mut tx = app.begin().await.unwrap();
        let send_on: i64 = sqlx::query_scalar(SHARE_SWITCH)
            .bind(seeded)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(send_on, 0);
        tx.commit().await.unwrap();
    })
    .await;
}

/// UPDATE of every `party_contact` column but `nickname`, DELETE on `party_send_switch` and
/// TRUNCATE on both tables, as `toolaah_app`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn cr201_grants_other_writes_denied() {
    run("cr201_denied", |db| async move {
        let party = seed(&mut db.su().await).await;
        let mut app = db.app().await;
        for sql in [
            "UPDATE party_contact SET number = '+919999999999'".to_owned(),
            format!("UPDATE party_contact SET party_id = {party}"),
            "UPDATE party_contact SET source_msg_id = 'msg-9'".to_owned(),
            "UPDATE party_contact SET at = now()".to_owned(),
            "DELETE FROM party_send_switch".to_owned(),
            "TRUNCATE party_contact".to_owned(),
            "TRUNCATE party_send_switch".to_owned(),
        ] {
            expect_denied(exec(&mut app, &sql).await);
        }
        let mut su = db.su().await;
        let kept: (i64, i64) = sqlx::query_as(
            "select (select count(*) from party_contact where number = '+910000000001' \
             and source_msg_id = 'msg-0'), (select count(*) from party_send_switch)",
        )
        .fetch_one(&mut su)
        .await
        .unwrap();
        assert_eq!(kept, (1, 1), "the refused writes changed nothing");
    })
    .await;
}
