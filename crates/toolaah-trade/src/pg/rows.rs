//! `trade` reads and row mapping (sql/0003 `trade`, sql/0001 `commodity`), and the text values of
//! the trade enums. Every value is bound; the SQL text is fixed at compile time.

use sqlx::postgres::PgRow;
use sqlx::{Executor, Postgres, Row};
use toolaah_ports::{
    Error, IstDate, PriceState, PricingType, ReallotState, Side, Source, Trade, TradeCreate,
    UnitQty,
};
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version};

use super::error::{internal, map, validation};

/// Columns of one trade read: `trade t` joined to `commodity c`; the last is the row image.
macro_rules! trade_cols {
    () => {
        "t.id, t.ref, t.version, t.side, t.pricing_type, t.trade_type, t.counterparty_id, \
         t.commodity_id, t.qty, c.base_unit, t.premium_paise, t.mcx_paise, \
         t.gst_incl_price_paise, t.duty_inr_per_unit_paise, t.spot_usd_oz_e4, \
         t.spot_prem_usd_oz_e4, t.fx_usd_inr_e4, \
         extract(year from t.promised_date)::int AS pd_year, \
         extract(month from t.promised_date)::int AS pd_month, \
         extract(day from t.promised_date)::int AS pd_day, \
         t.void, t.qty_packages, t.price_state, c.package_qty, to_jsonb(t)::text AS row_json"
    };
}

/// One trade by id, no lock.
pub(super) const READ_SQL: &str = concat!(
    "SELECT ",
    trade_cols!(),
    " FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $1"
);

/// One trade by id, row-locked; the first lock of every trade update (lock_order.txt).
pub(super) const LOCK_SQL: &str = concat!(
    "SELECT ",
    trade_cols!(),
    " FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $1 FOR UPDATE OF t"
);

/// One trade with `trade_delivery_v.delivered_qty` (sql/0209), no lock.
pub(super) const READ_DELIVERY_SQL: &str = concat!(
    "SELECT ",
    trade_cols!(),
    ", d.delivered_qty FROM trade t JOIN commodity c ON c.id = t.commodity_id \
     JOIN trade_delivery_v d ON d.trade_id = t.id WHERE t.id = $1"
);

/// A trade as read, with the columns the stores need besides the port `Trade`.
pub(super) struct TradeRow {
    pub(super) trade: Trade,
    pub(super) void: bool,
    pub(super) priced: bool,
    pub(super) qty_packages: Option<u32>,
    pub(super) package_qty: Option<Qty>,
    /// `to_jsonb(trade)::text`, the event before / after image.
    pub(super) json: String,
}

/// Runs `sql` (one of the reads above) for `id`.
pub(super) async fn fetch<'e, E>(
    e: E,
    sql: &'static str,
    id: TradeId,
) -> Result<Option<PgRow>, Error>
where
    E: Executor<'e, Database = Postgres>,
{
    sqlx::query(sql)
        .bind(id.get())
        .fetch_optional(e)
        .await
        .map_err(map)
}

/// Maps a row of [`READ_SQL`] / [`LOCK_SQL`] / [`READ_DELIVERY_SQL`]. A value that does not fit
/// its Rust type is `INTERNAL`.
pub(super) fn trade_row(row: &PgRow, reallot: ReallotState) -> Result<TradeRow, Error> {
    let get_i64 = |c: &str| row.try_get::<i64, _>(c).map_err(map);
    let get_opt = |c: &str| row.try_get::<Option<i64>, _>(c).map_err(map);
    let get_text = |c: &str| row.try_get::<String, _>(c).map_err(map);
    let money = |c: &str| get_opt(c).map(|v| v.map(Money::from_paise));

    let mut body = TradeCreate::new(
        parse_side(&get_text("side")?)?,
        parse_pricing(&get_text("pricing_type")?)?,
        get_text("trade_type")?,
        PartyId::new(get_i64("counterparty_id")?),
        CommodityId::new(get_i64("commodity_id")?),
        UnitQty::new(Qty::from_e4(get_i64("qty")?), get_text("base_unit")?),
    );
    body.premium_paise = money("premium_paise")?;
    body.mcx_paise = money("mcx_paise")?;
    body.gst_incl_price_paise = money("gst_incl_price_paise")?;
    body.duty_inr_per_unit_paise = money("duty_inr_per_unit_paise")?;
    body.spot_usd_oz_e4 = get_opt("spot_usd_oz_e4")?;
    body.spot_prem_usd_oz_e4 = get_opt("spot_prem_usd_oz_e4")?;
    body.fx_usd_inr_e4 = get_opt("fx_usd_inr_e4")?;
    body.promised_date = promised(row)?;
    let version = row.try_get::<i32, _>("version").map_err(map)?;
    let trade = Trade::new(
        TradeId::new(get_i64("id")?),
        get_text("ref")?,
        Version::new(version),
        reallot,
        body,
    );
    let qty_packages = match get_opt("qty_packages")? {
        Some(v) => Some(u32::try_from(v).map_err(|_| internal("trade.qty_packages out of range"))?),
        None => None,
    };
    Ok(TradeRow {
        trade,
        void: row.try_get::<bool, _>("void").map_err(map)?,
        priced: parse_price_state(&get_text("price_state")?)? == PriceState::OpenPriced,
        qty_packages,
        package_qty: get_opt("package_qty")?.map(Qty::from_e4),
        json: get_text("row_json")?,
    })
}

/// `promised_date` from its year / month / day columns: all set or all NULL.
fn promised(row: &PgRow) -> Result<Option<IstDate>, Error> {
    let part = |c: &str| row.try_get::<Option<i32>, _>(c).map_err(map);
    match (part("pd_year")?, part("pd_month")?, part("pd_day")?) {
        (Some(year), Some(month), Some(day)) => Ok(Some(IstDate {
            year,
            month: u8::try_from(month).map_err(|_| internal("promised_date month out of range"))?,
            day: u8::try_from(day).map_err(|_| internal("promised_date day out of range"))?,
        })),
        (None, None, None) => Ok(None),
        _ => Err(internal("promised_date is partly NULL")),
    }
}

/// `(year, month, day)` to bind into `make_date`; all `None` for no date.
pub(super) fn date_parts(d: Option<IstDate>) -> (Option<i32>, Option<i32>, Option<i32>) {
    match d {
        Some(d) => (
            Some(d.year),
            Some(i32::from(d.month)),
            Some(i32::from(d.day)),
        ),
        None => (None, None, None),
    }
}

pub(super) fn side_text(s: Side) -> Result<&'static str, Error> {
    match s {
        Side::Buy => Ok("buy"),
        Side::Sell => Ok("sell"),
        _ => Err(internal("unknown trade side")),
    }
}

fn parse_side(s: &str) -> Result<Side, Error> {
    match s {
        "buy" => Ok(Side::Buy),
        "sell" => Ok(Side::Sell),
        _ => Err(internal("unknown trade.side in row")),
    }
}

pub(super) fn pricing_text(p: PricingType) -> Result<&'static str, Error> {
    match p {
        PricingType::FixedMcx => Ok("FIXED_MCX"),
        PricingType::UnfixedMcxLater => Ok("UNFIXED_MCX_LATER"),
        PricingType::Outright => Ok("OUTRIGHT"),
        PricingType::SpotUsd => Ok("SPOT_USD"),
        _ => Err(internal("unknown pricing type")),
    }
}

fn parse_pricing(s: &str) -> Result<PricingType, Error> {
    match s {
        "FIXED_MCX" => Ok(PricingType::FixedMcx),
        "UNFIXED_MCX_LATER" => Ok(PricingType::UnfixedMcxLater),
        "OUTRIGHT" => Ok(PricingType::Outright),
        "SPOT_USD" => Ok(PricingType::SpotUsd),
        _ => Err(internal("unknown trade.pricing_type in row")),
    }
}

pub(super) fn price_state_text(p: PriceState) -> Result<&'static str, Error> {
    match p {
        PriceState::OpenUnpriced => Ok("OPEN_UNPRICED"),
        PriceState::OpenPriced => Ok("OPEN_PRICED"),
        _ => Err(internal("unknown price state")),
    }
}

fn parse_price_state(s: &str) -> Result<PriceState, Error> {
    match s {
        "OPEN_UNPRICED" => Ok(PriceState::OpenUnpriced),
        "OPEN_PRICED" => Ok(PriceState::OpenPriced),
        _ => Err(internal("unknown trade.price_state in row")),
    }
}

/// `trade.source` allows only `wa` and `ui` (sql/0003), as the create rule (FR-1).
pub(super) fn source_text(s: Source) -> Result<&'static str, Error> {
    match s {
        Source::Wa => Ok("wa"),
        Source::Ui => Ok("ui"),
        _ => Err(validation("source", "wa_or_ui")),
    }
}
