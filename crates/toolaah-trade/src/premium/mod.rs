//! M09 premium unit: awaiting-premium state (FR-68), completion with net = MCX + premium (FR-69)
//! and the version-checked edit that answers a stale save with 409 and no write (FR-10)
//! (03-hld-modules §2 M09). All I/O goes through the `TradeService` port; every `Err` built here
//! is returned before any port method is called.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (Cow + SmallVec<[FieldErr; 4]>, >= 256 bytes),
// so result_large_err fires on every function here; it is allowed in this module only.
#![allow(clippy::result_large_err)]

use toolaah_ports::{
    Error, ErrorCode, FieldErr, PricingType, Trade, TradePatch, TradeService, WriteCtx,
};
use toolaah_types::{Money, Version};

/// Premium gate of a trade (FR-68, FR-69).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PremiumState {
    /// MCX given without premium: INCOMPLETE, listed in pending, no allotment, DO or net (FR-68).
    Awaiting,
    /// MCX and premium both given; `net` = MCX + premium (FR-69).
    Complete {
        /// MCX + premium in paise (FR-69).
        net: Money,
    },
    /// Not an MCX + premium trade; the premium gate does not apply (FR-68).
    Other,
}

impl PremiumState {
    /// True only while awaiting premium, so the trade is listed in pending (FR-68).
    pub fn is_pending(&self) -> bool {
        matches!(self, PremiumState::Awaiting)
    }

    /// False while awaiting premium: the premium gate blocks allotment and DO (FR-68).
    /// Other gates belong to other units.
    pub fn allot_eligible(&self) -> bool {
        !self.is_pending()
    }

    /// Net = MCX + premium once complete; no net while awaiting (FR-68, FR-69).
    pub fn net(&self) -> Option<Money> {
        match self {
            PremiumState::Complete { net } => Some(*net),
            PremiumState::Awaiting | PremiumState::Other => None,
        }
    }
}

/// Derives the premium state from the trade fields (FR-68, FR-69). `VALIDATION` with a
/// `premium_paise` field error when MCX + premium overflows.
pub fn premium_state(trade: &Trade) -> Result<PremiumState, Error> {
    let mcx_priced = matches!(
        trade.pricing_type,
        PricingType::FixedMcx | PricingType::UnfixedMcxLater
    );
    match (mcx_priced, trade.mcx_paise, trade.gst_incl_price_paise) {
        (true, Some(mcx), None) => match trade.premium_paise {
            None => Ok(PremiumState::Awaiting),
            Some(premium) => Ok(PremiumState::Complete {
                net: net_of(mcx, premium)?,
            }),
        },
        _ => Ok(PremiumState::Other),
    }
}

/// `Ok` when `expected` matches `current`, else `VERSION_STALE` (2001, HTTP 409) (FR-10).
pub fn check_version(current: Version, expected: Version) -> Result<(), Error> {
    if current == expected {
        Ok(())
    } else {
        Err(Error::new(
            ErrorCode::VersionStale,
            "expected_version is stale",
        ))
    }
}

/// Edits `current` through the port after the version check; a stale `expected` returns
/// `VERSION_STALE` without calling `svc` (FR-10). Port results pass through unchanged.
pub async fn edit_checked(
    svc: &dyn TradeService,
    ctx: &WriteCtx,
    current: &Trade,
    expected: Version,
    patch: TradePatch,
) -> Result<Trade, Error> {
    check_version(current.version, expected)?;
    svc.edit(ctx, current.id, expected, patch).await
}

/// Completes an awaiting trade with its premium and returns the edited trade and
/// net = MCX + premium (FR-69). Stale `expected` gives `VERSION_STALE` (FR-10); a trade not
/// awaiting premium or an overflowing net gives `VALIDATION`. Every such error returns before
/// `svc` is called. Port results pass through unchanged.
pub async fn complete_premium(
    svc: &dyn TradeService,
    ctx: &WriteCtx,
    current: &Trade,
    expected: Version,
    premium: Money,
) -> Result<(Trade, Money), Error> {
    check_version(current.version, expected)?;
    let mcx = match (premium_state(current)?, current.mcx_paise) {
        (PremiumState::Awaiting, Some(mcx)) => mcx,
        _ => {
            return Err(Error::new(
                ErrorCode::Validation,
                "trade is not awaiting premium",
            ));
        }
    };
    let net = net_of(mcx, premium)?;
    let mut patch = TradePatch::default();
    patch.premium_paise = Some(premium);
    let edited = svc.edit(ctx, current.id, expected, patch).await?;
    Ok((edited, net))
}

/// Checked MCX + premium; overflow is a `premium_paise` validation error (FR-69).
fn net_of(mcx: Money, premium: Money) -> Result<Money, Error> {
    mcx.checked_add(premium).map_err(|_| {
        let mut err = Error::new(ErrorCode::Validation, "MCX + premium overflows");
        err.fields
            .push(FieldErr::new("premium_paise", "net overflows i64 paise"));
        err
    })
}
