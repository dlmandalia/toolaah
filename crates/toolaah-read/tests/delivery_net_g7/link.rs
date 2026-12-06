//! Invoice lines and links: A7 / A15 raw part (R-2 split: `trg_inv_line_net_ins`,
//! `trg_inv_line_guard_ud` and the REVOKE) and G-61-14 schema part (M7: several nets per invoice
//! chain, one link per net). "Issued" is `invoice.issued_at IS NOT NULL` (Q-1).

use sqlx::PgConnection;

use crate::fixture::{
    KG, Member, Net, commodity, invoice, issue, net, party, peti_commodity, sell, short_net,
};
use crate::harness::{exec, expect_denied, expect_err, run, scalar};

/// Rows affected by `sql`.
async fn affected(c: &mut PgConnection, sql: &str) -> u64 {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(c)
        .await
        .unwrap()
        .rows_affected()
}

/// INSERT of one `invoice_line`; returns its id.
async fn line(
    c: &mut PgConnection,
    invoice: i64,
    trade: Option<i64>,
    net: Option<i64>,
) -> Result<i64, sqlx::Error> {
    let (trade, rate, net, amount) = match (trade, net) {
        (Some(t), None) => (t.to_string(), "9000000", "null".to_owned(), "null"),
        (None, Some(n)) => ("null".to_owned(), "null", n.to_string(), "12500"),
        _ => unreachable!("a line is per-trade or net"),
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "insert into invoice_line (invoice_id, trade_id, net_id, rate_paise, amount_p) \
         values ({invoice}, {trade}, {net}, {rate}, {amount}) returning id"
    )))
    .fetch_one(c)
    .await
}

/// As `toolaah_app`, with I1 issued by the R-6 statement and I0 unissued:
/// - a net line INSERT on I1: `P0001 toolaah:invoice_issued`, no row;
/// - a net line INSERT on I0 and a v053 per-trade line (`net_id IS NULL`) INSERT on I1 commit;
/// - UPDATE and DELETE of a line on I1, moving the I0 line into I1 and the I1 line out to I0:
///   `42501` (the REVOKE; `trg_inv_line_guard_ud` is enabled under it). Lines unchanged.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a7_a15_invoice_line_on_issued_invoice() {
    run("a7_a15", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let (n, t) = short_net(&mut su, a, silver, 101, 3000).await;
        let issued = invoice(&mut su, "I1", a, 101).await;
        let unissued = invoice(&mut su, "I0", a, 102).await;
        let mut app = db.app().await;
        issue(&mut app, issued).await;
        assert_eq!(
            scalar(&mut su, &format!("select count(*) from invoice where id = {issued} and issued_at is not null")).await,
            1
        );

        expect_err(line(&mut app, issued, None, Some(n)).await, "P0001", "toolaah:invoice_issued");
        assert_eq!(scalar(&mut su, "select count(*) from invoice_line").await, 0);
        let net_line = line(&mut app, unissued, None, Some(n)).await.unwrap();
        let trade_line = line(&mut app, issued, Some(t), None).await.unwrap();

        for sql in [
            format!("update invoice_line set rate_paise = 1 where id = {trade_line}"),
            format!("delete from invoice_line where id = {trade_line}"),
            format!("update invoice_line set invoice_id = {issued} where id = {net_line}"),
            format!("update invoice_line set invoice_id = {unissued} where id = {trade_line}"),
        ] {
            expect_denied(exec(&mut app, &sql).await);
        }
        assert_eq!(
            scalar(
                &mut su,
                &format!(
                    "select count(*) from invoice_line where (id = {net_line} and invoice_id = {unissued} \
                     and amount_p = 12500) or (id = {trade_line} and invoice_id = {issued} and rate_paise = 9000000)"
                ),
            )
            .await,
            2,
            "both lines unchanged"
        );
        assert_eq!(
            scalar(
                &mut su,
                "select count(*) from pg_trigger where tgrelid = 'invoice_line'::regclass \
                 and tgname in ('trg_inv_line_guard_ud', 'trg_inv_line_net_ins') and tgenabled = 'O'",
            )
            .await,
            2,
            "the R-2 triggers under the REVOKE"
        );
    })
    .await;
}

/// Two commodity nets on one DO + party link to the same invoice chain root as `toolaah_app`
/// (`ON CONFLICT (net_id) DO NOTHING`): 2 links. Linking the first net again inserts 0 rows. The
/// catalog has no unique index on `invoice_chain_root_id` and no `delivery_id` column or unique.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn g61_14_two_commodity_nets_one_invoice() {
    run("g61_14", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let other = peti_commodity(&mut su, "silver999").await;
        let mut nets = Vec::new();
        for c in [silver, other] {
            let t = sell(&mut su, a, c, 5 * KG, 5 * KG, 101).await;
            nets.push(net(&mut su, &Net::new(101, a, c, 0, vec![Member::new(t, 5 * KG)])).await);
        }
        let inv = invoice(&mut su, "I1", a, 101).await;
        let mut app = db.app().await;
        issue(&mut app, inv).await;
        let link = |n: i64| {
            format!(
                "insert into delivery_net_invoice (net_id, invoice_chain_root_id) \
                 select {n}, chain_root_id from invoice where id = {inv} on conflict (net_id) do nothing"
            )
        };
        assert_eq!(affected(&mut app, &link(nets[0])).await, 1);
        assert_eq!(affected(&mut app, &link(nets[1])).await, 1);
        assert_eq!(affected(&mut app, &link(nets[0])).await, 0, "retry of the same net_id");
        assert_eq!(
            scalar(&mut su, &format!("select count(*) from delivery_net_invoice where invoice_chain_root_id = {inv}")).await,
            2
        );

        let unique_on = |col: &str| {
            format!(
                "select count(*) from pg_index i join pg_attribute a on a.attrelid = i.indrelid \
                 and a.attnum = any(i.indkey) where i.indisunique and a.attname = '{col}' \
                 and i.indrelid in ('delivery_net'::regclass, 'delivery_net_trade'::regclass, \
                 'delivery_net_credit'::regclass, 'delivery_net_invoice'::regclass)"
            )
        };
        assert_eq!(scalar(&mut su, &unique_on("invoice_chain_root_id")).await, 0);
        assert_eq!(scalar(&mut su, &unique_on("delivery_id")).await, 0);
        assert_eq!(
            scalar(
                &mut su,
                "select count(*) * 10 + count(*) filter (where i.indkey::text = (select attnum::text \
                 from pg_attribute where attrelid = 'delivery_net_invoice'::regclass and attname = 'net_id')) \
                 from pg_index i where i.indrelid = 'delivery_net_invoice'::regclass and i.indisunique",
            )
            .await,
            11,
            "the only unique on the link is net_id (the PK)"
        );
    })
    .await;
}
