//! A5, A20 and the scope check (data §0, guards §1 `trg_dnt_member` and `trg_trade_member_immut`):
//! only a non-void sell trade of the net's party and commodity, with a RELEASED peti allocation
//! stamped with the net's DO, can be a member, and a member's net key is frozen. Gold, buy and
//! non-DO deliveries stay on the v053 path.

use crate::fixture::{KG, Member, Net, commodity, deliver, party, sell, trade, try_net};
use crate::harness::{exec, expect_err, run, scalar};

/// The 0209 `trade_delivery_v` body (`contracts/sql/0209_trade_delivery_closed_short.sql`),
/// restated: the pre-v061 formula a trade in no net must still read.
const VIEW_0209: &str = "select t.id as trade_id, \
    coalesce(a.allocated_peti, 0)::bigint as allocated_peti, \
    coalesce(a.delivered_peti, 0)::bigint as delivered_peti, \
    coalesce(a.delivered_qty, 0)::bigint as delivered_qty, \
    greatest(t.qty - coalesce(a.delivered_qty, 0) - t.short_closed_qty, 0)::bigint as pending, \
    (t.qty - coalesce(a.allocated_qty, 0))::bigint as unallocated, \
    case when t.closed_short_at is not null then 'DELIVERED' \
        when coalesce(a.delivered_qty, 0) = 0 then 'OPEN' \
        when t.qty - coalesce(a.delivered_qty, 0) > 0 then 'PART_DELIVERED' \
        else 'DELIVERED' end as status, \
    (t.closed_short_at is not null) as closed_short, \
    t.short_closed_qty, \
    exists (select 1 from ask k where k.kind = 'carry_settle' and k.state = 'OPEN' \
        and k.payload->>'trade_id' = t.id::text) as short_awaiting_decision \
    from trade t left join (select al.trade_id, \
        count(*) filter (where al.state <> 'REVERSED') as allocated_peti, \
        count(*) filter (where al.state in ('RELEASED', 'RECEIVED')) as delivered_peti, \
        sum(b.weight) filter (where al.state in ('RELEASED', 'RECEIVED')) as delivered_qty, \
        sum(b.weight) filter (where al.state <> 'REVERSED') as allocated_qty \
        from allocation al left join bar b on b.id = al.bar_id group by al.trade_id) a \
    on a.trade_id = t.id";

/// Buy, gold, other-party, other-commodity, other-DO and void member INSERTs, each in the net's own
/// transaction next to a valid member: `P0001 toolaah:net_immut` and nothing commits. The valid
/// member alone commits (allowed direction).
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a5_member_insert_wrong_trade() {
    run("a5_member", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let b = party(&mut su, "B").await;
        let silver = commodity(&mut su, "silver").await;
        let gold = commodity(&mut su, "gold").await;
        let other = crate::fixture::peti_commodity(&mut su, "silver999").await;
        let ok = sell(&mut su, a, silver, 5 * KG, 5 * KG, 101).await;
        let buy = trade(&mut su, a, silver, "buy", 5 * KG).await;
        deliver(&mut su, buy, 5 * KG, Some(101)).await;
        let other_party = sell(&mut su, b, silver, 5 * KG, 5 * KG, 101).await;
        let other_commodity = sell(&mut su, a, other, 5 * KG, 5 * KG, 101).await;
        let other_do = sell(&mut su, a, silver, 5 * KG, 5 * KG, 202).await;
        let void = sell(&mut su, a, silver, 5 * KG, 5 * KG, 101).await;
        exec(
            &mut su,
            &format!("update trade set void = true where id = {void}"),
        )
        .await
        .unwrap();
        let gold_trade = sell(&mut su, a, gold, 5 * KG, 5 * KG, 101).await;

        let mut app = db.app().await;
        for (label, bad) in [
            ("buy", buy),
            ("other party", other_party),
            ("other commodity", other_commodity),
            ("other DO", other_do),
            ("void", void),
        ] {
            let res = try_net(
                &mut app,
                &Net::new(
                    101,
                    a,
                    silver,
                    0,
                    vec![Member::new(ok, 5 * KG), Member::new(bad, 5 * KG)],
                ),
            )
            .await;
            expect_err(res, "P0001", "toolaah:net_immut");
            assert_eq!(
                scalar(&mut su, "select count(*) from delivery_net").await,
                0,
                "{label}"
            );
        }
        // Gold: the allocation has no package_qty (not a peti), so even a gold net has no member.
        let res = try_net(
            &mut app,
            &Net::new(101, a, gold, 0, vec![Member::new(gold_trade, 5 * KG)]),
        )
        .await;
        expect_err(res, "P0001", "toolaah:net_immut");
        assert_eq!(
            scalar(&mut su, "select count(*) from delivery_net_trade").await,
            0,
            "gold"
        );

        try_net(
            &mut app,
            &Net::new(101, a, silver, 0, vec![Member::new(ok, 5 * KG)]),
        )
        .await
        .unwrap();
        assert_eq!(
            scalar(&mut su, "select count(*) from delivery_net_trade").await,
            1
        );
    })
    .await;
}

/// UPDATE of `side`, `counterparty_id` or `commodity_id` on a member trade: `P0001
/// toolaah:net_immut` (`trg_trade_member_immut`); the trade is unchanged.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a5_member_trade_key_update() {
    run("a5_trade_key", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let b = party(&mut su, "B").await;
        let silver = commodity(&mut su, "silver").await;
        let gold = commodity(&mut su, "gold").await;
        let (_, t) = crate::fixture::short_net(&mut su, a, silver, 101, 3000).await;
        let mut app = db.app().await;
        for set in [
            "side = 'buy'".to_owned(),
            format!("counterparty_id = {b}"),
            format!("commodity_id = {gold}"),
        ] {
            let res = exec(&mut app, &format!("update trade set {set}, version = version + 1 where id = {t}")).await;
            expect_err(res, "P0001", "toolaah:net_immut");
        }
        assert_eq!(
            scalar(
                &mut su,
                &format!(
                    "select count(*) from trade where id = {t} and side = 'sell' and counterparty_id = {a} \
                     and commodity_id = {silver} and version = 1"
                ),
            )
            .await,
            1
        );
    })
    .await;
}

/// `toolaah_app` is neither superuser nor BYPASSRLS (the guards §1 startup assertion), read on the
/// app's own login.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a5_app_role_not_superuser_or_bypassrls() {
    run("a5_role", |db| async move {
        let n = scalar(
            &mut db.app().await,
            "select count(*) from pg_roles where rolname = 'toolaah_app' \
             and not rolsuper and not rolbypassrls",
        )
        .await;
        assert_eq!(
            n, 1,
            "toolaah_app must be neither rolsuper nor rolbypassrls"
        );
    })
    .await;
}

/// A20 negative control: the member's RELEASED allocation has `do_id IS NULL` (no CR-060 stamp):
/// `P0001 toolaah:net_immut`, nothing commits. After the stamp, the same net and member commit.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn a20_member_without_do_stamp() {
    run("a20_stamp", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let t = trade(&mut su, a, silver, "sell", 5 * KG).await;
        deliver(&mut su, t, 5 * KG, None).await;
        let n = Net::new(101, a, silver, 0, vec![Member::new(t, 5 * KG)]);
        let mut app = db.app().await;
        expect_err(try_net(&mut app, &n).await, "P0001", "toolaah:net_immut");
        assert_eq!(
            scalar(&mut su, "select count(*) from delivery_net").await,
            0
        );

        exec(
            &mut su,
            &format!(
                "update allocation set do_id = 101, version = version + 1 where trade_id = {t}"
            ),
        )
        .await
        .unwrap();
        try_net(&mut app, &n).await.unwrap();
        assert_eq!(
            scalar(
                &mut su,
                "select count(*) from delivery_net d join allocation al on al.do_id = d.do_id"
            )
            .await,
            1,
            "delivery_net.do_id is the allocation.do_id key"
        );
    })
    .await;
}

/// Gold (no peti), buy and non-DO deliveries: no `delivery_net*` row, and every `trade_delivery_v`
/// row (read as `toolaah_app`) equals the pre-v061 0209 formula, all 10 columns.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn scope_gold_buy_non_do_unchanged() {
    run("scope", |db| async move {
        let mut su = db.su().await;
        let a = party(&mut su, "A").await;
        let silver = commodity(&mut su, "silver").await;
        let gold = commodity(&mut su, "gold").await;
        sell(&mut su, a, gold, 10 * KG, 6 * KG, 101).await;
        let buy = trade(&mut su, a, silver, "buy", 10 * KG).await;
        deliver(&mut su, buy, 7 * KG, Some(101)).await;
        let non_do = trade(&mut su, a, silver, "sell", 10 * KG).await;
        deliver(&mut su, non_do, 4 * KG, None).await;
        trade(&mut su, a, silver, "sell", 10 * KG).await;

        let mut app = db.app().await;
        let nets = scalar(
            &mut app,
            "select (select count(*) from delivery_net) + (select count(*) from delivery_net_trade) \
             + (select count(*) from delivery_net_credit) + (select count(*) from delivery_net_invoice)",
        )
        .await;
        assert_eq!(nets, 0, "no delivery_net* row");
        let diff = scalar(
            &mut app,
            &format!(
                "select count(*) from ((select * from trade_delivery_v except all select * from ({VIEW_0209}) o) \
                 union all (select * from ({VIEW_0209}) o except all select * from trade_delivery_v)) d"
            ),
        )
        .await;
        assert_eq!(diff, 0, "trade_delivery_v differs from the 0209 formula");
        assert_eq!(
            scalar(&mut app, "select sum(pending)::bigint from trade_delivery_v").await,
            4 * KG + 3 * KG + 6 * KG + 10 * KG,
            "pending of the four trades"
        );
    })
    .await;
}
