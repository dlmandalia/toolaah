//! AT-FR-33-a: dashboard net qty and value per counterparty and month equal the hand-computed fixture.

use std::sync::Arc;

use toolaah_ports::{PageReq, Read};
use toolaah_read::views::{DashboardRow, MemStore, ReadStore, ReadViews, Side};

use crate::{block_on, day, fixture, provider_unused, trade};

#[test]
fn views_at_fr_33_a() {
    let store = MemStore::new(fixture());
    let rows = block_on(store.dashboard_rows(None, 10)).expect("rows");
    let row =
        |counterparty_id, period: &str, net_qty, net_value_paise, unpriced_count| DashboardRow {
            counterparty_id,
            period: period.into(),
            net_qty,
            net_value_paise,
            unpriced_count,
        };
    assert_eq!(
        rows,
        vec![
            row(1, "2026-10", 70_000, 41_600_000, 1),
            // -17,500,002.5 paise rounds half away from zero.
            row(2, "2026-10", -25_000, -17_500_003, 0),
            row(1, "2026-11", 30_000, 21_000_000, 0),
        ]
    );

    let read: Arc<dyn Read> = Arc::new(ReadViews::new(MemStore::new(fixture()), provider_unused()));
    let page = block_on(read.dashboard(PageReq::new(200))).expect("page");
    assert_eq!(
        page.items,
        vec![
            r#"{"counterparty_id":1,"period":"2026-10","net_qty":70000,"net_value_paise":41600000,"unpriced_count":1}"#,
            r#"{"counterparty_id":2,"period":"2026-10","net_qty":-25000,"net_value_paise":-17500003,"unpriced_count":0}"#,
            r#"{"counterparty_id":1,"period":"2026-11","net_qty":30000,"net_value_paise":21000000,"unpriced_count":0}"#,
        ]
    );
    assert_eq!(page.next_cursor, None);

    // Pending rows of the same fixture; check_sql.sh asserts v_pending returns these too.
    let page = block_on(read.pending(PageReq::new(200))).expect("pending");
    assert_eq!(
        page.items,
        vec![
            r#"{"trade_id":1,"ref":"B-1","side":"buy","counterparty_id":1,"commodity_id":1,"trade_day":"2026-10-03","promised_date":"2026-10-10","qty":100000,"delivered_qty":30000,"pending":70000,"status":"PART_DELIVERED"}"#,
            r#"{"trade_id":4,"ref":"B-3","side":"buy","counterparty_id":1,"commodity_id":1,"trade_day":"2026-10-15","promised_date":null,"qty":10000,"delivered_qty":0,"pending":10000,"status":"OPEN"}"#,
            r#"{"trade_id":5,"ref":"S-2","side":"sell","counterparty_id":2,"commodity_id":1,"trade_day":"2026-10-20","promised_date":null,"qty":25000,"delivered_qty":0,"pending":25000,"status":"OPEN"}"#,
            r#"{"trade_id":6,"ref":"B-4","side":"buy","counterparty_id":1,"commodity_id":1,"trade_day":"2026-11-02","promised_date":null,"qty":30000,"delivered_qty":10000,"pending":20000,"status":"PART_DELIVERED"}"#,
        ]
    );
}

#[test]
fn views_dashboard_void_only_group_and_rounding() {
    let mut void = trade(1, Side::Buy, 7, 10_000, day(2026, 9, 1));
    void.void = true;
    void.gst_incl_price_paise = Some(100);
    // +0.5 paise rounds up, -0.5 paise rounds down (away from zero).
    let mut half_up = trade(2, Side::Buy, 8, 5_000, day(2026, 9, 1));
    half_up.gst_incl_price_paise = Some(1);
    let mut half_down = trade(3, Side::Sell, 9, 5_000, day(2026, 9, 1));
    half_down.gst_incl_price_paise = Some(1);
    let unpriced = trade(4, Side::Sell, 8, 20_000, day(2026, 9, 30));
    let rows =
        block_on(MemStore::new(vec![void, half_up, half_down, unpriced]).dashboard_rows(None, 10))
            .expect("rows");
    assert_eq!(
        rows,
        vec![
            DashboardRow {
                counterparty_id: 8,
                period: "2026-09".into(),
                net_qty: -15_000,
                net_value_paise: 1,
                unpriced_count: 1,
            },
            DashboardRow {
                counterparty_id: 9,
                period: "2026-09".into(),
                net_qty: -5_000,
                net_value_paise: -1,
                unpriced_count: 0,
            },
        ]
    );
}

#[test]
fn views_dashboard_overflow_is_internal() {
    let mut a = trade(1, Side::Buy, 1, i64::MAX, day(2026, 9, 1));
    a.gst_incl_price_paise = Some(1);
    let b = trade(2, Side::Buy, 1, 1, day(2026, 9, 2));
    let err = block_on(MemStore::new(vec![a, b]).dashboard_rows(None, 10)).expect_err("overflow");
    assert_eq!(err.code, toolaah_ports::ErrorCode::Internal);

    let mut c = trade(3, Side::Buy, 2, i64::MAX, day(2026, 9, 1));
    c.gst_incl_price_paise = Some(i64::MAX);
    let err =
        block_on(MemStore::new(vec![c]).dashboard_rows(None, 10)).expect_err("value overflow");
    assert_eq!(err.code, toolaah_ports::ErrorCode::Internal);
}
