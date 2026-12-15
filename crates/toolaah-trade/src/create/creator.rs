//! `TradeCreator`: validates a new trade, resolves INCOMPLETE / price state and inserts it.
//! Every check runs before the store insert, so each validation `Err` leaves zero writes.

use toolaah_ports::{
    Error, ErrorCode, FieldErr, PricingType, Source, Trade, TradeCreate, WriteCtx,
};

use super::rules::{resolve, trade_types};
use super::store::{CreateStore, NewTrade};

/// M09 `TradeService::create` logic over a store. FR-57: nothing here depends on `side`.
#[derive(Debug)]
pub struct TradeCreator<S> {
    store: S,
}

impl<S: CreateStore> TradeCreator<S> {
    /// Creator over `store`.
    pub fn new(store: S) -> TradeCreator<S> {
        TradeCreator { store }
    }

    /// `POST /trades`: validates `body`, saves it (INCOMPLETE if a rate is missing) and returns it.
    pub async fn create(&self, ctx: &WriteCtx, body: TradeCreate) -> Result<Trade, Error> {
        check(ctx, &body)?;
        let (trade_type, price_state) = resolve(&body);
        let mut body = body;
        body.trade_type = trade_type;
        let row = self
            .store
            .insert(NewTrade {
                body: body.clone(),
                price_state,
                source: ctx.source,
                src_msg_id: ctx.msg_id.clone(),
            })
            .await?;
        Ok(Trade::new(
            row.id,
            row.r#ref,
            row.version,
            row.reallot_state,
            body,
        ))
    }
}

/// First failing rule in order qty, trade_type, pricing_type, source.
pub(super) fn check(ctx: &WriteCtx, body: &TradeCreate) -> Result<(), Error> {
    if body.qty.value.e4() <= 0 {
        return Err(validation("qty", "gt_zero"));
    }
    if !trade_types(body.side).contains(&body.trade_type.as_str()) {
        return Err(validation("trade_type", "unknown"));
    }
    match body.pricing_type {
        PricingType::FixedMcx
        | PricingType::UnfixedMcxLater
        | PricingType::Outright
        | PricingType::SpotUsd => {}
        _ => return Err(validation("pricing_type", "unknown")),
    }
    match ctx.source {
        Source::Wa | Source::Ui => Ok(()),
        _ => Err(validation("source", "wa_or_ui")),
    }
}

pub(super) fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, "trade create is invalid");
    err.fields.push(FieldErr::new(path, rule));
    err
}
