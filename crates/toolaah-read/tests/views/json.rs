//! Pending items are RFC 8259 JSON text: quotes, backslash and control characters escaped.

use toolaah_ports::{PageReq, Read};
use toolaah_read::views::{MemStore, ReadViews, Side};

use crate::{block_on, day, provider_unused, trade};

#[test]
fn views_pending_ref_json_escaped() {
    let mut t = trade(9, Side::Sell, 3, 2_500, day(2026, 1, 5));
    t.r#ref = "a\"b\\c\n\u{1}é".into();
    t.promised_date = Some(day(2026, 2, 28));
    let views = ReadViews::new(MemStore::new(vec![t]), provider_unused());
    let page = block_on(views.pending(PageReq::new(1))).expect("page");
    assert_eq!(
        page.items,
        vec![
            r#"{"trade_id":9,"ref":"a\"b\\c\n\u0001é","side":"sell","counterparty_id":3,"commodity_id":1,"trade_day":"2026-01-05","promised_date":"2026-02-28","qty":2500,"delivered_qty":0,"pending":2500,"status":"OPEN"}"#
        ]
    );
    assert_eq!(page.next_cursor, None);
}
