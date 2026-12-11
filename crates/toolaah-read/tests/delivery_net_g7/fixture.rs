//! Fixtures, written on the owner connection unless a test says otherwise: parties, trades with one
//! RELEASED bar each, nets seeded with their members in one transaction (`trg_dnt_member` needs the
//! net's own xid), and invoices. Quantities are the schema's bigint 1e-4 unit (`_e4`), so 1 kg is
//! [`KG`].

use std::sync::atomic::{AtomicI64, Ordering};

use sqlx::{Connection, PgConnection};

use crate::harness::{exec, scalar};

/// 1 kg in the schema's 1e-4 unit.
pub const KG: i64 = 10_000;

/// Serials, bar sequence numbers and refs; unique within the process.
fn next() -> i64 {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A party under its own legal entity; returns `party.id`.
pub async fn party(c: &mut PgConnection, code: &str) -> i64 {
    scalar(
        c,
        &format!(
            "with le as (insert into legal_entity (name, gstin) values ('{code}', '27AAAAA0000A1Z5') \
             returning id) \
             insert into party (code, display_name, legal_entity_id) select '{code}', '{code}', id \
             from le returning id"
        ),
    )
    .await
}

/// `commodity.id` of `code` (0001 seeds `silver`, a 30 kg peti, and `gold`, no peti).
pub async fn commodity(c: &mut PgConnection, code: &str) -> i64 {
    scalar(
        c,
        &format!("select id from commodity where code = '{code}'"),
    )
    .await
}

/// A second peti commodity, for two commodity nets on one DO + party.
pub async fn peti_commodity(c: &mut PgConnection, code: &str) -> i64 {
    scalar(
        c,
        &format!(
            "insert into commodity (code, name, base_unit, display_dp, package_name, package_qty, \
             weight_tolerance, active) values ('{code}', '{code}', 'kg', 4, 'peti', 300000, 10, true) \
             returning id"
        ),
    )
    .await
}

/// An unvoided UI trade; returns its id.
pub async fn trade(c: &mut PgConnection, party: i64, commodity: i64, side: &str, qty: i64) -> i64 {
    let n = next();
    scalar(
        c,
        &format!(
            "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             tax_profile, promised_date, price_state, serial, ref, source, trade_day) \
             values ('{side}', 'regular', 'FIXED_MCX', {party}, {commodity}, {qty}, '{{}}'::jsonb, \
             date '2026-12-10', 'OPEN_UNPRICED', {n}, 'U332-{n}', 'ui', date '2026-12-05') returning id"
        ),
    )
    .await
}

/// One receipt, one bar of `weight` and one RELEASED allocation of it to `trade`, with the
/// commodity's `package_qty` (null for gold) and `allocation.do_id = do_id` (null: no stamp).
pub async fn deliver(c: &mut PgConnection, trade: i64, weight: i64, do_id: Option<i64>) {
    let n = next();
    let do_id = do_id.map_or("null".to_owned(), |d| d.to_string());
    exec(
        c,
        &format!(
            "with r as (insert into receipt (trade_id, received_at) values ({trade}, now()) returning id), \
             b as (insert into bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
             select t.commodity_id, 'U332', {n}, {weight}, r.id, 'U332', t.counterparty_id \
             from trade t, r where t.id = {trade} returning id) \
             insert into allocation (bar_id, trade_id, state, delivery_date, package_qty, do_id) \
             select b.id, {trade}, 'RELEASED', date '2026-12-05', c.package_qty, {do_id} \
             from b, trade t join commodity c on c.id = t.commodity_id where t.id = {trade}"
        ),
    )
    .await
    .unwrap();
}

/// A sell trade of `qty` with one RELEASED bar of `delivered` stamped with `do_id`.
pub async fn sell(
    c: &mut PgConnection,
    party: i64,
    commodity: i64,
    qty: i64,
    delivered: i64,
    do_id: i64,
) -> i64 {
    let id = trade(c, party, commodity, "sell", qty).await;
    deliver(c, id, delivered, Some(do_id)).await;
    id
}

/// `n` sell trades of 1 kg, each fully delivered under `do_id`.
pub async fn sells(
    c: &mut PgConnection,
    party: i64,
    commodity: i64,
    do_id: i64,
    n: usize,
) -> Vec<i64> {
    let mut ids = Vec::with_capacity(n);
    for _ in 0..n {
        ids.push(sell(c, party, commodity, KG, KG, do_id).await);
    }
    ids
}

/// One `delivery_net_trade` row; `petis` is 1.
#[derive(Clone, Copy, Debug)]
pub struct Member {
    pub trade: i64,
    pub w: i64,
    pub d: i64,
    pub resid: i64,
}

impl Member {
    /// A member of weight `w` with `d_e4 = 0` and `resid_e4 = 0`.
    pub fn new(trade: i64, w: i64) -> Member {
        Member {
            trade,
            w,
            d: 0,
            resid: 0,
        }
    }
}

/// A net on `do_id` + `party` + sell + `commodity`. `w_e4` and `petis` of the parent are the member
/// sums unless overridden.
#[derive(Clone, Debug)]
pub struct Net {
    pub do_id: i64,
    pub party: i64,
    pub commodity: i64,
    pub net_e4: i64,
    pub members: Vec<Member>,
    pub w: Option<i64>,
    pub petis: Option<i64>,
}

impl Net {
    pub fn new(do_id: i64, party: i64, commodity: i64, net_e4: i64, members: Vec<Member>) -> Net {
        Net {
            do_id,
            party,
            commodity,
            net_e4,
            members,
            w: None,
            petis: None,
        }
    }
}

/// The starting status trg_dn_insert allows for the sign of `net_e4`.
pub fn start_status(net_e4: i64) -> &'static str {
    match net_e4.signum() {
        0 => "NET_ZERO",
        1 => "AWAIT_FIX",
        _ => "AWAIT_PICK",
    }
}

/// The parent INSERT (no `ON CONFLICT`, as the handover writes it), returning the id.
pub fn net_sql(n: &Net) -> String {
    let w = n.w.unwrap_or_else(|| n.members.iter().map(|m| m.w).sum());
    let petis = n.petis.unwrap_or(n.members.len() as i64);
    format!(
        "insert into delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) \
         values ({}, {}, 'sell', {}, {}, {petis}, {w}, '{}') returning id",
        n.do_id,
        n.party,
        n.commodity,
        n.net_e4,
        start_status(n.net_e4)
    )
}

/// One multi-row member INSERT for `net`.
pub fn members_sql(net: i64, members: &[Member]) -> String {
    let rows: Vec<String> = members
        .iter()
        .map(|m| format!("({net}, {}, 1, {}, {}, {})", m.trade, m.w, m.d, m.resid))
        .collect();
    format!(
        "insert into delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) values {}",
        rows.join(", ")
    )
}

/// The net and its members in one transaction on `c`; the deferred `trg_dn_sums` runs at COMMIT.
pub async fn try_net(c: &mut PgConnection, n: &Net) -> Result<i64, sqlx::Error> {
    let mut tx = c.begin().await?;
    let id: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(net_sql(n)))
        .fetch_one(&mut *tx)
        .await?;
    if !n.members.is_empty() {
        exec(&mut tx, &members_sql(id, &n.members)).await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// [`try_net`], which must commit.
pub async fn net(c: &mut PgConnection, n: &Net) -> i64 {
    try_net(c, n)
        .await
        .unwrap_or_else(|e| panic!("seed net {n:?}: {e}"))
}

/// A short net (`net_e4 = -short`) of one member: a sell trade of 5 kg with 5 kg - `short`
/// delivered under `do_id`, `w_e4 = 5 kg`, `d_e4 = -short`, `resid_e4 = short`. Returns
/// `(net, trade)`.
pub async fn short_net(
    c: &mut PgConnection,
    party: i64,
    commodity: i64,
    do_id: i64,
    short: i64,
) -> (i64, i64) {
    let t = sell(c, party, commodity, 5 * KG, 5 * KG - short, do_id).await;
    let m = Member {
        trade: t,
        w: 5 * KG,
        d: -short,
        resid: short,
    };
    (
        net(c, &Net::new(do_id, party, commodity, -short, vec![m])).await,
        t,
    )
}

/// `delivery_net.status` of `net`.
pub async fn status(c: &mut PgConnection, net: i64) -> String {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "select status from delivery_net where id = {net}"
    )))
    .fetch_one(c)
    .await
    .unwrap()
}

/// SQL of a status move of `net` (no fix stamp).
pub fn move_sql(net: i64, to: &str) -> String {
    format!("update delivery_net set status = '{to}' where id = {net}")
}

/// SQL of the PD > ST move with the fix stamp (`fix_*` NULL -> value once).
pub fn settle_sql(net: i64) -> String {
    format!(
        "update delivery_net set status = 'SETTLED', fix_mcx_p = 9000000, fix_prem_p = 50000, \
         fix_rate_p = 9050000 where id = {net}"
    )
}

/// SQL of one credit row on `net` for member `trade`.
pub fn credit_sql(net: i64, trade: i64, receipt: i64, credit: i64) -> String {
    format!(
        "insert into delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) \
         values ({net}, {trade}, {receipt}, {credit})"
    )
}

/// A RECEIVED invoice `no` of issuer 1 for `party` on `do_id`; returns its id.
pub async fn invoice(c: &mut PgConnection, no: &str, party: i64, do_id: i64) -> i64 {
    scalar(
        c,
        &format!(
            "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id, do_id) \
             values (1, '{no}', '2026-27', 'RECEIVED', false, {party}, {do_id}) returning id"
        ),
    )
    .await
}

/// The R-6 issue statement (guards §1, Q-1): CURRENT, chain root, `issued_at` in one UPDATE.
pub async fn issue(c: &mut PgConnection, id: i64) {
    exec(
        c,
        &format!(
            "update invoice set status = 'CURRENT', is_current = true, chain_root_id = id, \
             issued_at = clock_timestamp(), version = version + 1 where id = {id} and issued_at is null"
        ),
    )
    .await
    .unwrap();
}
