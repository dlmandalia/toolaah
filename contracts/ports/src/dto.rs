//! Request and result types the port methods use (04-lld/00-contracts-api.md §3, §4; contracts/openapi, schemas, sql).
//! Every struct and enum is `#[non_exhaustive]` so fields and variants can be added without a break.

use std::fmt::{self, Write as _};

use toolaah_clock::{IstDate, UtcTime};
use toolaah_types::{
    AllocationId, AskId, BarId, CommodityId, DocId, DocVersionId, ExactMoney, IssuerId,
    LegalEntityId, Money, OutboxId, PartyId, Qty, TemplateId, TradeId, VaultId, Version,
};

use crate::{Error, ErrorCode, FieldErr};

// ---- common -------------------------------------------------------------------------------

/// Trade side `buy|sell` (core-v1.yaml `TradeCreate.side`; sql/0003 `trade.side`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Side {
    /// `buy` (core-v1.yaml `TradeCreate.side`).
    Buy,
    /// `sell` (core-v1.yaml `TradeCreate.side`).
    Sell,
}

/// Trade pricing type (core-v1.yaml `TradeCreate.pricing_type`; sql/0003 `trade.pricing_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PricingType {
    /// `FIXED_MCX` (core-v1.yaml `TradeCreate.pricing_type`).
    FixedMcx,
    /// `UNFIXED_MCX_LATER` (core-v1.yaml `TradeCreate.pricing_type`).
    UnfixedMcxLater,
    /// `OUTRIGHT` (core-v1.yaml `TradeCreate.pricing_type`).
    Outright,
    /// `SPOT_USD` (core-v1.yaml `TradeCreate.pricing_type`).
    SpotUsd,
}

/// Who made a write: `wa|ui|system` (schemas/event.schema.json `source`; core-v1.yaml `X-Source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Source {
    /// From WhatsApp via the bridge (schemas/event.schema.json `source`).
    Wa,
    /// From the UI (schemas/event.schema.json `source`).
    Ui,
    /// From core itself, e.g. a worker (schemas/event.schema.json `source`).
    System,
}

/// Write headers a service needs for the event row (core-v1.yaml parameters `X-Source`, `X-Actor`, `X-Msg-Id`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WriteCtx {
    /// `X-Source` (core-v1.yaml parameters).
    pub source: Source,
    /// `X-Actor`: WA number of the sender, or `ui` (core-v1.yaml parameters).
    pub actor: String,
    /// `X-Msg-Id`: source WA message id (core-v1.yaml parameters).
    pub msg_id: Option<String>,
}

impl WriteCtx {
    /// Context with no message id (core-v1.yaml parameters).
    pub fn new(source: Source, actor: impl Into<String>) -> WriteCtx {
        WriteCtx {
            source,
            actor: actor.into(),
            msg_id: None,
        }
    }
}

/// Quantity with its unit, `{value, unit_code}` (core-v1.yaml `components.schemas.Qty`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnitQty {
    /// i64 at 1e-4 of `unit_code` (core-v1.yaml `Qty.value`).
    pub value: Qty,
    /// Unit of `value` (core-v1.yaml `Qty.unit_code`; sql/0001 `unit.unit_code`).
    pub unit_code: String,
}

impl UnitQty {
    /// Builds a quantity in a unit (core-v1.yaml `Qty`).
    pub fn new(value: Qty, unit_code: impl Into<String>) -> UnitQty {
        UnitQty {
            value,
            unit_code: unit_code.into(),
        }
    }
}

/// Re-allot state after the last save (core-v1.yaml `Trade.reallot_state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReallotState {
    /// `PENDING` (core-v1.yaml `Trade.reallot_state`).
    Pending,
    /// `DONE`; ETag bumps (core-v1.yaml `Trade.reallot_state`).
    Done,
}

/// Trade price state (sql/0003 `trade.price_state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PriceState {
    /// `OPEN_UNPRICED` (sql/0003 `trade.price_state`).
    OpenUnpriced,
    /// `OPEN_PRICED` (sql/0003 `trade.price_state`).
    OpenPriced,
}

// ---- M02 ledger ---------------------------------------------------------------------------

/// How an input was parsed (schemas/event.schema.json `$defs.parse.method`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ParseMethod {
    /// `code` (schemas/event.schema.json `$defs.parse.method`).
    Code,
    /// `ai` (schemas/event.schema.json `$defs.parse.method`).
    Ai,
}

/// Parse stamp on an event (schemas/event.schema.json `$defs.parse`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParseStamp {
    /// `method` (schemas/event.schema.json `$defs.parse`).
    pub method: ParseMethod,
    /// `provider` (schemas/event.schema.json `$defs.parse`).
    pub provider: Option<String>,
    /// `model` (schemas/event.schema.json `$defs.parse`).
    pub model: Option<String>,
    /// `prompt_ver` (schemas/event.schema.json `$defs.parse`).
    pub prompt_ver: Option<String>,
    /// `schema_ver` (schemas/event.schema.json `$defs.parse`).
    pub schema_ver: Option<String>,
    /// `rules_ver` (schemas/event.schema.json `$defs.parse`).
    pub rules_ver: Option<String>,
    /// `latency_ms` (schemas/event.schema.json `$defs.parse`).
    pub latency_ms: u32,
}

impl ParseStamp {
    /// Stamp with no provider details (schemas/event.schema.json `$defs.parse`).
    pub fn new(method: ParseMethod, latency_ms: u32) -> ParseStamp {
        ParseStamp {
            method,
            provider: None,
            model: None,
            prompt_ver: None,
            schema_ver: None,
            rules_ver: None,
            latency_ms,
        }
    }
}

/// Event to append; `seq`, `prev_hash`, `hash` are assigned by the ledger (schemas/event.schema.json; sql/0010 `event`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewEvent {
    /// `at` (schemas/event.schema.json).
    pub at: UtcTime,
    /// `actor` (schemas/event.schema.json).
    pub actor: String,
    /// `source` (schemas/event.schema.json).
    pub source: Source,
    /// `action` (schemas/event.schema.json).
    pub action: String,
    /// `object_type` (schemas/event.schema.json).
    pub object_type: String,
    /// `object_id` (schemas/event.schema.json).
    pub object_id: String,
    /// `before` as JSON object text, or `None` (schemas/event.schema.json).
    pub before: Option<String>,
    /// `after` as JSON object text, or `None` (schemas/event.schema.json).
    pub after: Option<String>,
    /// `version` (schemas/event.schema.json).
    pub version: Version,
    /// `msg_id` (schemas/event.schema.json).
    pub msg_id: Option<String>,
    /// `parse` (schemas/event.schema.json).
    pub parse: Option<ParseStamp>,
    /// `unit_snapshot` as JSON object text (schemas/event.schema.json).
    pub unit_snapshot: Option<String>,
    /// `asset_sha256` (schemas/event.schema.json).
    pub asset_sha256: Option<[u8; 32]>,
}

impl NewEvent {
    /// Event with the required fields; the optional ones start as `None` (schemas/event.schema.json `required`).
    pub fn new(
        at: UtcTime,
        actor: impl Into<String>,
        source: Source,
        action: impl Into<String>,
        object_type: impl Into<String>,
        object_id: impl Into<String>,
        version: Version,
    ) -> NewEvent {
        NewEvent {
            at,
            actor: actor.into(),
            source,
            action: action.into(),
            object_type: object_type.into(),
            object_id: object_id.into(),
            before: None,
            after: None,
            version,
            msg_id: None,
            parse: None,
            unit_snapshot: None,
            asset_sha256: None,
        }
    }
}

// ---- M03 idem -----------------------------------------------------------------------------

/// Stored result of a finished claim (sql/0011 `msg_claim.result`, `http_status`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct StoredResult {
    /// `http_status` (sql/0011 `msg_claim`).
    pub http_status: Option<u16>,
    /// `result` as JSON text (sql/0011 `msg_claim`).
    pub result: Option<String>,
}

/// Outcome of `Idem::claim` (03-hld-modules §2 M03; 04-lld/00-claim-state §3).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Claim {
    /// IN_PROGRESS with lease = task_deadline + 5 s and the fencing `attempt_id` (sql/0011 `msg_claim`).
    InProgress {
        /// Lease end on the core monotonic clock (04-lld/00-claim-state §1).
        lease: toolaah_clock::Mono,
        /// Fence token, 1 at claim, +1 per take-over (sql/0011 `msg_claim.attempt_id`).
        attempt_id: i32,
    },
    /// DONE (or ASKED/FAILED) with the stored first result (04-lld/00-claim-state §3).
    Done(StoredResult),
}

// ---- M04 settings -------------------------------------------------------------------------

/// Node role (schemas/site.schema.json `role`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// `primary` (schemas/site.schema.json `role`).
    Primary,
    /// `standby` (schemas/site.schema.json `role`).
    Standby,
    /// `wa` (schemas/site.schema.json `role`).
    Wa,
}

/// Loaded `site.toml` (schemas/site.schema.json; top-level keys only so far).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Site {
    /// `role` (schemas/site.schema.json).
    pub role: Role,
    /// `site` (schemas/site.schema.json).
    pub site: String,
}

impl Site {
    /// Builds the loaded config (schemas/site.schema.json).
    pub fn new(role: Role, site: impl Into<String>) -> Site {
        Site {
            role,
            site: site.into(),
        }
    }
}

/// One versioned setting (paths/settings.yaml `GET /settings/{key}`; sql/0013 `setting`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Setting {
    /// `key` (paths/settings.yaml).
    pub key: String,
    /// `version` (paths/settings.yaml; sql/0013 `setting.ver`).
    pub version: Version,
    /// `value` as JSON text (paths/settings.yaml; schemas/settings.schema.json).
    pub value: String,
}

impl Setting {
    /// Builds a setting (paths/settings.yaml).
    pub fn new(key: impl Into<String>, version: Version, value: impl Into<String>) -> Setting {
        Setting {
            key: key.into(),
            version,
            value: value.into(),
        }
    }
}

// ---- M05 party ----------------------------------------------------------------------------

/// Party role (core-v1.yaml `PartyCreate.roles`; sql/0002 `party_role.role`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PartyRole {
    /// `client` (core-v1.yaml `PartyCreate.roles`).
    Client,
    /// `supplier` (core-v1.yaml `PartyCreate.roles`).
    Supplier,
}

/// New party (core-v1.yaml `PartyCreate`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PartyCreate {
    /// `code` (core-v1.yaml `PartyCreate`).
    pub code: String,
    /// `display_name` (core-v1.yaml `PartyCreate`).
    pub display_name: String,
    /// `legal_entity_id` (core-v1.yaml `PartyCreate`).
    pub legal_entity_id: LegalEntityId,
    /// `tds_rate_bp` (core-v1.yaml `PartyCreate`).
    pub tds_rate_bp: Option<i32>,
    /// `roles` (core-v1.yaml `PartyCreate`).
    pub roles: Vec<PartyRole>,
}

impl PartyCreate {
    /// Party with the required fields (core-v1.yaml `PartyCreate.required`).
    pub fn new(
        code: impl Into<String>,
        display_name: impl Into<String>,
        legal_entity_id: LegalEntityId,
    ) -> PartyCreate {
        PartyCreate {
            code: code.into(),
            display_name: display_name.into(),
            legal_entity_id,
            tds_rate_bp: None,
            roles: Vec::new(),
        }
    }
}

/// Partial party edit, sent with If-Match (paths/parties.yaml `PATCH /parties/{id}`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PartyPatch {
    /// `code` (paths/parties.yaml).
    pub code: Option<String>,
    /// `display_name` (paths/parties.yaml).
    pub display_name: Option<String>,
    /// `legal_entity_id` (paths/parties.yaml).
    pub legal_entity_id: Option<LegalEntityId>,
    /// `tds_rate_bp` (paths/parties.yaml).
    pub tds_rate_bp: Option<i32>,
    /// `roles` (paths/parties.yaml).
    pub roles: Option<Vec<PartyRole>>,
}

/// Party as returned (core-v1.yaml `Party`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Party {
    /// `id` (core-v1.yaml `Party`).
    pub id: PartyId,
    /// `version` (core-v1.yaml `Party`).
    pub version: Version,
    /// `code` (core-v1.yaml `Party`).
    pub code: String,
    /// `display_name` (core-v1.yaml `Party`).
    pub display_name: String,
    /// `legal_entity_id` (core-v1.yaml `Party`).
    pub legal_entity_id: LegalEntityId,
    /// `tds_rate_bp` (core-v1.yaml `Party`).
    pub tds_rate_bp: Option<i32>,
    /// `roles` (core-v1.yaml `Party`).
    pub roles: Vec<PartyRole>,
}

impl Party {
    /// Party row from its id, version and create body (core-v1.yaml `Party`).
    pub fn new(id: PartyId, version: Version, body: PartyCreate) -> Party {
        Party {
            id,
            version,
            code: body.code,
            display_name: body.display_name,
            legal_entity_id: body.legal_entity_id,
            tds_rate_bp: body.tds_rate_bp,
            roles: body.roles,
        }
    }
}

// ---- M06 commodity ------------------------------------------------------------------------

/// Commodity row (sql/0001 `commodity`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Commodity {
    /// `id` (sql/0001 `commodity`).
    pub id: CommodityId,
    /// `code` (sql/0001 `commodity`).
    pub code: String,
    /// `name` (sql/0001 `commodity`).
    pub name: String,
    /// `base_unit`, a `unit.unit_code` (sql/0001 `commodity`).
    pub base_unit: String,
    /// `display_dp` (sql/0001 `commodity`).
    pub display_dp: Option<i16>,
    /// `package_name`, e.g. `peti` (sql/0001 `commodity`).
    pub package_name: Option<String>,
    /// `package_qty` at 1e-4 of the base unit (sql/0001 `commodity`).
    pub package_qty: Option<Qty>,
    /// `weight_tolerance` at 1e-4 of the base unit (sql/0001 `commodity`).
    pub weight_tolerance: Qty,
    /// `spot_const_a` (sql/0001 `commodity`).
    pub spot_const_a: Option<i64>,
    /// `spot_const_b` (sql/0001 `commodity`).
    pub spot_const_b: Option<i64>,
    /// `active` (sql/0001 `commodity`).
    pub active: bool,
    /// `version` (sql/0001 `commodity`).
    pub version: Version,
}

impl Commodity {
    /// Row with the not-null columns; nullable ones start as `None` (sql/0001 `commodity`).
    pub fn new(
        id: CommodityId,
        code: impl Into<String>,
        name: impl Into<String>,
        base_unit: impl Into<String>,
        weight_tolerance: Qty,
        active: bool,
        version: Version,
    ) -> Commodity {
        Commodity {
            id,
            code: code.into(),
            name: name.into(),
            base_unit: base_unit.into(),
            display_dp: None,
            package_name: None,
            package_qty: None,
            weight_tolerance,
            spot_const_a: None,
            spot_const_b: None,
            active,
            version,
        }
    }
}

// ---- M07 pricing, M08 tax -----------------------------------------------------------------

/// Trade and commodity fields pricing reads (sql/0003 `trade`; sql/0001 `commodity.spot_const_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PriceInput {
    /// `pricing_type` (sql/0003 `trade`).
    pub pricing_type: PricingType,
    /// `qty` at 1e-4 of the base unit (sql/0003 `trade`).
    pub qty: Qty,
    /// `premium_paise` (sql/0003 `trade`).
    pub premium_paise: Option<Money>,
    /// `mcx_paise` (sql/0003 `trade`).
    pub mcx_paise: Option<Money>,
    /// `gst_incl_price_paise` (sql/0003 `trade`).
    pub gst_incl_price_paise: Option<Money>,
    /// `spot_usd_oz_e4` (sql/0003 `trade`).
    pub spot_usd_oz_e4: Option<i64>,
    /// `spot_prem_usd_oz_e4` (sql/0003 `trade`).
    pub spot_prem_usd_oz_e4: Option<i64>,
    /// `fx_usd_inr_e4` (sql/0003 `trade`).
    pub fx_usd_inr_e4: Option<i64>,
    /// `duty_inr_per_unit_paise` (sql/0003 `trade`).
    pub duty_inr_per_unit_paise: Option<Money>,
    /// `spot_const_a` of the commodity (sql/0001 `commodity`).
    pub spot_const_a: Option<i64>,
    /// `spot_const_b` of the commodity (sql/0001 `commodity`).
    pub spot_const_b: Option<i64>,
}

impl PriceInput {
    /// Input with no rate fields set (sql/0003 `trade`).
    pub fn new(pricing_type: PricingType, qty: Qty) -> PriceInput {
        PriceInput {
            pricing_type,
            qty,
            premium_paise: None,
            mcx_paise: None,
            gst_incl_price_paise: None,
            spot_usd_oz_e4: None,
            spot_prem_usd_oz_e4: None,
            fx_usd_inr_e4: None,
            duty_inr_per_unit_paise: None,
            spot_const_a: None,
            spot_const_b: None,
        }
    }
}

/// Result of `Pricing::price` (03-hld-modules §2 M07 `price(trade)->Net`; FR-78 net, FR-58/FR-45 final INR).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Net {
    /// Net rate, e.g. MCX + premium (FR-78).
    pub net: Money,
    /// Exact value before the single final rounding (FR-45; `toolaah_types::value_at_rate`).
    pub value: ExactMoney,
}

impl Net {
    /// Builds a price result (03-hld-modules §2 M07).
    pub fn new(net: Money, value: ExactMoney) -> Net {
        Net { net, value }
    }
}

/// Tax profile snapshot taken from the trade (sql/0003 `trade.tax_profile`; sql/0002 `party.tds_rate_bp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TaxProfile {
    /// TDS rate in basis points (sql/0002 `party.tds_rate_bp`; core-v1.yaml `Party.tds_rate_bp`).
    pub tds_rate_bp: i32,
}

impl TaxProfile {
    /// Builds a profile (sql/0003 `trade.tax_profile`).
    pub fn new(tds_rate_bp: i32) -> TaxProfile {
        TaxProfile { tds_rate_bp }
    }
}

/// Result of `Tax::tax` (03-hld-modules §2 M08; FR-59 GST, TDS, TCS lines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TaxLines {
    /// GST (FR-59).
    pub gst: Money,
    /// TDS (FR-59).
    pub tds: Money,
    /// TCS, 0 in v1 (FR-59).
    pub tcs: Money,
}

impl TaxLines {
    /// Builds tax lines (FR-59).
    pub fn new(gst: Money, tds: Money, tcs: Money) -> TaxLines {
        TaxLines { gst, tds, tcs }
    }
}

// ---- M09 trade ----------------------------------------------------------------------------

/// New trade (core-v1.yaml `TradeCreate`; 04-lld/00-contracts-api §4 `POST /trades`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TradeCreate {
    /// `side` (core-v1.yaml `TradeCreate`).
    pub side: Side,
    /// `pricing_type` (core-v1.yaml `TradeCreate`).
    pub pricing_type: PricingType,
    /// `trade_type` (core-v1.yaml `TradeCreate`).
    pub trade_type: String,
    /// `counterparty_id` (core-v1.yaml `TradeCreate`).
    pub counterparty_id: PartyId,
    /// `commodity_id` (core-v1.yaml `TradeCreate`).
    pub commodity_id: CommodityId,
    /// `qty` (core-v1.yaml `TradeCreate`).
    pub qty: UnitQty,
    /// Peti count (sql/0003 `trade.qty_packages`); the WA path sets it, REST stores NULL.
    pub qty_packages: Option<u32>,
    /// `premium_paise` (core-v1.yaml `TradeCreate`).
    pub premium_paise: Option<Money>,
    /// `mcx_paise` (core-v1.yaml `TradeCreate`).
    pub mcx_paise: Option<Money>,
    /// `gst_incl_price_paise` (core-v1.yaml `TradeCreate`).
    pub gst_incl_price_paise: Option<Money>,
    /// `duty_inr_per_unit_paise` (core-v1.yaml `TradeCreate`).
    pub duty_inr_per_unit_paise: Option<Money>,
    /// `spot_usd_oz_e4` (core-v1.yaml `TradeCreate`).
    pub spot_usd_oz_e4: Option<i64>,
    /// `spot_prem_usd_oz_e4` (core-v1.yaml `TradeCreate`).
    pub spot_prem_usd_oz_e4: Option<i64>,
    /// `fx_usd_inr_e4` (core-v1.yaml `TradeCreate`).
    pub fx_usd_inr_e4: Option<i64>,
    /// `promised_date` (core-v1.yaml `TradeCreate`).
    pub promised_date: Option<IstDate>,
}

impl TradeCreate {
    /// Trade with the required fields (core-v1.yaml `TradeCreate.required`).
    pub fn new(
        side: Side,
        pricing_type: PricingType,
        trade_type: impl Into<String>,
        counterparty_id: PartyId,
        commodity_id: CommodityId,
        qty: UnitQty,
    ) -> TradeCreate {
        TradeCreate {
            side,
            pricing_type,
            trade_type: trade_type.into(),
            counterparty_id,
            commodity_id,
            qty,
            qty_packages: None,
            premium_paise: None,
            mcx_paise: None,
            gst_incl_price_paise: None,
            duty_inr_per_unit_paise: None,
            spot_usd_oz_e4: None,
            spot_prem_usd_oz_e4: None,
            fx_usd_inr_e4: None,
            promised_date: None,
        }
    }
}

/// Partial trade edit, sent with If-Match (core-v1.yaml `TradePatch`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TradePatch {
    /// `side` (core-v1.yaml `TradePatch`).
    pub side: Option<Side>,
    /// `pricing_type` (core-v1.yaml `TradePatch`).
    pub pricing_type: Option<PricingType>,
    /// `trade_type` (core-v1.yaml `TradePatch`).
    pub trade_type: Option<String>,
    /// `counterparty_id` (core-v1.yaml `TradePatch`).
    pub counterparty_id: Option<PartyId>,
    /// `commodity_id` (core-v1.yaml `TradePatch`).
    pub commodity_id: Option<CommodityId>,
    /// `qty` (core-v1.yaml `TradePatch`).
    pub qty: Option<UnitQty>,
    /// `premium_paise` (core-v1.yaml `TradePatch`).
    pub premium_paise: Option<Money>,
    /// `mcx_paise` (core-v1.yaml `TradePatch`).
    pub mcx_paise: Option<Money>,
    /// `gst_incl_price_paise` (core-v1.yaml `TradePatch`).
    pub gst_incl_price_paise: Option<Money>,
    /// `duty_inr_per_unit_paise` (core-v1.yaml `TradePatch`).
    pub duty_inr_per_unit_paise: Option<Money>,
    /// `spot_usd_oz_e4` (core-v1.yaml `TradePatch`).
    pub spot_usd_oz_e4: Option<i64>,
    /// `spot_prem_usd_oz_e4` (core-v1.yaml `TradePatch`).
    pub spot_prem_usd_oz_e4: Option<i64>,
    /// `fx_usd_inr_e4` (core-v1.yaml `TradePatch`).
    pub fx_usd_inr_e4: Option<i64>,
    /// `promised_date` (core-v1.yaml `TradePatch`).
    pub promised_date: Option<IstDate>,
}

/// Trade as returned (core-v1.yaml `Trade`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Trade {
    /// `id` (core-v1.yaml `Trade`).
    pub id: TradeId,
    /// `ref` (core-v1.yaml `Trade`; sql/0003 `trade.ref`).
    pub r#ref: String,
    /// `version`; sent as ETag (core-v1.yaml `Trade`).
    pub version: Version,
    /// `side` (core-v1.yaml `Trade`).
    pub side: Side,
    /// `pricing_type` (core-v1.yaml `Trade`).
    pub pricing_type: PricingType,
    /// `trade_type` (core-v1.yaml `Trade`).
    pub trade_type: String,
    /// `counterparty_id` (core-v1.yaml `Trade`).
    pub counterparty_id: PartyId,
    /// `commodity_id` (core-v1.yaml `Trade`).
    pub commodity_id: CommodityId,
    /// `qty` (core-v1.yaml `Trade`).
    pub qty: UnitQty,
    /// `premium_paise` (core-v1.yaml `Trade`).
    pub premium_paise: Option<Money>,
    /// `mcx_paise` (core-v1.yaml `Trade`).
    pub mcx_paise: Option<Money>,
    /// `gst_incl_price_paise` (core-v1.yaml `Trade`).
    pub gst_incl_price_paise: Option<Money>,
    /// `duty_inr_per_unit_paise` (core-v1.yaml `Trade`).
    pub duty_inr_per_unit_paise: Option<Money>,
    /// `spot_usd_oz_e4` (core-v1.yaml `Trade`).
    pub spot_usd_oz_e4: Option<i64>,
    /// `spot_prem_usd_oz_e4` (core-v1.yaml `Trade`).
    pub spot_prem_usd_oz_e4: Option<i64>,
    /// `fx_usd_inr_e4` (core-v1.yaml `Trade`).
    pub fx_usd_inr_e4: Option<i64>,
    /// `promised_date` (core-v1.yaml `Trade`).
    pub promised_date: Option<IstDate>,
    /// `reallot_state` (core-v1.yaml `Trade`).
    pub reallot_state: ReallotState,
}

impl Trade {
    /// Trade from its id, ref, version, re-allot state and create body (core-v1.yaml `Trade`).
    pub fn new(
        id: TradeId,
        r#ref: impl Into<String>,
        version: Version,
        reallot_state: ReallotState,
        body: TradeCreate,
    ) -> Trade {
        Trade {
            id,
            r#ref: r#ref.into(),
            version,
            side: body.side,
            pricing_type: body.pricing_type,
            trade_type: body.trade_type,
            counterparty_id: body.counterparty_id,
            commodity_id: body.commodity_id,
            qty: body.qty,
            premium_paise: body.premium_paise,
            mcx_paise: body.mcx_paise,
            gst_incl_price_paise: body.gst_incl_price_paise,
            duty_inr_per_unit_paise: body.duty_inr_per_unit_paise,
            spot_usd_oz_e4: body.spot_usd_oz_e4,
            spot_prem_usd_oz_e4: body.spot_prem_usd_oz_e4,
            fx_usd_inr_e4: body.fx_usd_inr_e4,
            promised_date: body.promised_date,
            reallot_state,
        }
    }
}

// ---- M10 stock ----------------------------------------------------------------------------

/// One bar in a receipt (paths/stock.yaml `POST /receipts` `bars[]`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BarIn {
    /// `bar_no` (paths/stock.yaml).
    pub bar_no: String,
    /// `weight`, the received weight (paths/stock.yaml).
    pub weight: UnitQty,
    /// `brand`, the refiner or mint stamped on the bar, as sent (sql/0007 `bar.brand`). Required on
    /// `POST /receipts`; ignored by `POST /bars/{id}/same-distinct` (CR-067).
    pub brand: Option<String>,
    /// `declared_weight`, the packing list or invoice weight (FR-15). Required on
    /// `POST /receipts`; ignored by `POST /bars/{id}/same-distinct` (CR-067).
    pub declared_weight: Option<UnitQty>,
}

impl BarIn {
    /// Builds a bar line with no `brand` or `declared_weight` (paths/stock.yaml).
    pub fn new(bar_no: impl Into<String>, weight: UnitQty) -> BarIn {
        BarIn {
            bar_no: bar_no.into(),
            weight,
            brand: None,
            declared_weight: None,
        }
    }
}

// ---- M11 alloc-engine, M12 alloc, M13 excess ----------------------------------------------

/// A trade the solver may fill (sql/0003 `trade`; sql/0002 `party.legal_entity_id`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SolveTrade {
    /// `trade.id` (sql/0003).
    pub id: TradeId,
    /// `trade.side` (sql/0003).
    pub side: Side,
    /// Legal co of the counterparty, the excess key (sql/0002 `party.legal_entity_id`).
    pub legal_entity_id: LegalEntityId,
    /// `trade.trade_day`, the FIFO key (sql/0003).
    pub trade_day: IstDate,
    /// `trade.serial`, the FIFO tie-break (sql/0003).
    pub serial: i32,
    /// `trade.qty` (sql/0003).
    pub qty: Qty,
    /// `trade.price_state`; unpriced trades get no bars (sql/0003).
    pub price_state: PriceState,
}

impl SolveTrade {
    /// Builds a solver trade (sql/0003 `trade`).
    pub fn new(
        id: TradeId,
        side: Side,
        legal_entity_id: LegalEntityId,
        trade_day: IstDate,
        serial: i32,
        qty: Qty,
        price_state: PriceState,
    ) -> SolveTrade {
        SolveTrade {
            id,
            side,
            legal_entity_id,
            trade_day,
            serial,
            qty,
            price_state,
        }
    }
}

/// A bar the solver may place (sql/0003 `bar`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SolveBar {
    /// `bar.id` (sql/0003).
    pub id: BarId,
    /// `bar.weight` (sql/0003).
    pub weight: Qty,
}

impl SolveBar {
    /// Builds a solver bar (sql/0003 `bar`).
    pub fn new(id: BarId, weight: Qty) -> SolveBar {
        SolveBar { id, weight }
    }
}

/// One bar-to-trade line (sql/0003 `allocation.bar_id`, `trade_id`, `pinned`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlanLine {
    /// `allocation.bar_id` (sql/0003).
    pub bar_id: BarId,
    /// `allocation.trade_id` (sql/0003).
    pub trade_id: TradeId,
    /// `allocation.pinned` (sql/0003).
    pub pinned: bool,
}

impl PlanLine {
    /// Builds a plan line (sql/0003 `allocation`).
    pub fn new(bar_id: BarId, trade_id: TradeId, pinned: bool) -> PlanLine {
        PlanLine {
            bar_id,
            trade_id,
            pinned,
        }
    }
}

/// Solver input: trades, bars and pins to keep (03-hld-modules §2 M11; sql/0003).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SolveInput {
    /// Candidate trades (sql/0003 `trade`).
    pub trades: Vec<SolveTrade>,
    /// Every bar the solve may use, at most 100: the free bars and also every bar named in
    /// `pins` (sql/0003 `bar`; 04-lld/01-budgets-pure M11).
    pub bars: Vec<SolveBar>,
    /// Pinned allocations to keep. Each pin's bar must appear in `bars` exactly once with
    /// weight above zero; a pin whose bar is missing from `bars` is dropped, not kept
    /// (sql/0003 `allocation.pinned`; FR-84).
    pub pins: Vec<PlanLine>,
}

/// Allocation plan (03-hld-modules §2 M11 `solve(input)->plan`; sql/0003 `allocation`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Plan {
    /// Allocation lines (sql/0003 `allocation`).
    pub lines: Vec<PlanLine>,
    /// The M11 work cap tripped, so the plan is the best found so far and wants a human look
    /// (ADR-012-m11 items 3 and 7). Defaults to false.
    pub needs_review: bool,
}

/// Allotment run request (paths/alloc.yaml `POST /allotments/run`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AllotRun {
    /// `date` (paths/alloc.yaml).
    pub date: IstDate,
    /// `party` (paths/alloc.yaml).
    pub party: PartyId,
    /// `peti`, at least 1 (paths/alloc.yaml).
    pub peti: u32,
}

impl AllotRun {
    /// Builds a run request (paths/alloc.yaml).
    pub fn new(date: IstDate, party: PartyId, peti: u32) -> AllotRun {
        AllotRun { date, party, peti }
    }
}

/// Excess ledger entry to post (sql/0003 `excess_entry`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExcessEntryIn {
    /// `legal_entity_id` (sql/0003 `excess_entry`).
    pub legal_entity_id: LegalEntityId,
    /// `commodity_id` (sql/0003 `excess_entry`).
    pub commodity_id: CommodityId,
    /// `qty_delta`, 4 dp (sql/0003 `excess_entry`; FR-86).
    pub qty_delta: Qty,
    /// `alloc_id` (sql/0003 `excess_entry`).
    pub alloc_id: AllocationId,
}

impl ExcessEntryIn {
    /// Builds an entry (sql/0003 `excess_entry`).
    pub fn new(
        legal_entity_id: LegalEntityId,
        commodity_id: CommodityId,
        qty_delta: Qty,
        alloc_id: AllocationId,
    ) -> ExcessEntryIn {
        ExcessEntryIn {
            legal_entity_id,
            commodity_id,
            qty_delta,
            alloc_id,
        }
    }
}

// ---- M14 docs, M15 render, M16 do, M17 vault ----------------------------------------------

/// Document kind (sql/0004 `doc.kind`; paths/settings.yaml template `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DocKind {
    /// `DO` (sql/0004 `doc.kind`).
    Do,
    /// `PROFORMA` (sql/0004 `doc.kind`).
    Proforma,
    /// `ALLOTMENT` (sql/0004 `doc.kind`).
    Allotment,
    /// `PACKING_LIST` (sql/0004 `doc.kind`).
    PackingList,
    /// `AUTHORITY_LETTER` (sql/0004 `doc.kind`).
    AuthorityLetter,
}

/// Document version state (sql/0004 `doc_version.state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DocState {
    /// `DRAFT` (sql/0004 `doc_version.state`).
    Draft,
    /// `ISSUED` (sql/0004 `doc_version.state`).
    Issued,
    /// `SUPERSEDED` (sql/0004 `doc_version.state`).
    Superseded,
    /// `SENT` (sql/0004 `doc_version.state`).
    Sent,
}

/// A stored document version (sql/0004 `doc_version`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DocVersion {
    /// `id` (sql/0004 `doc_version`).
    pub id: DocVersionId,
    /// `doc_id` (sql/0004 `doc_version`).
    pub doc_id: DocId,
    /// `ver`, the N of vN (sql/0004 `doc_version`).
    pub ver: i32,
    /// `asset_sha256` (sql/0004 `doc_version`).
    pub asset_sha256: [u8; 32],
    /// `state` (sql/0004 `doc_version`).
    pub state: DocState,
}

impl DocVersion {
    /// Builds a version row (sql/0004 `doc_version`).
    pub fn new(
        id: DocVersionId,
        doc_id: DocId,
        ver: i32,
        asset_sha256: [u8; 32],
        state: DocState,
    ) -> DocVersion {
        DocVersion {
            id,
            doc_id,
            ver,
            asset_sha256,
            state,
        }
    }
}

/// A template version (sql/0004 `template`; paths/settings.yaml `/templates`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Template {
    /// `id` (sql/0004 `template`).
    pub id: TemplateId,
    /// `kind` (sql/0004 `template`).
    pub kind: DocKind,
    /// `vault_id` (sql/0004 `template`).
    pub vault_id: Option<VaultId>,
    /// `issuer_id` (sql/0004 `template`).
    pub issuer_id: Option<IssuerId>,
    /// `ver` (sql/0004 `template`).
    pub ver: i32,
    /// `body_typst` (sql/0004 `template`).
    pub body_typst: Option<String>,
    /// `xlsx_layout` as JSON text (sql/0004 `template`).
    pub xlsx_layout: Option<String>,
    /// `asset_shas`: letterhead, stamp, signature (sql/0004 `template`).
    pub asset_shas: Vec<[u8; 32]>,
}

impl Template {
    /// Template with no vault, issuer, body or assets (sql/0004 `template`).
    pub fn new(id: TemplateId, kind: DocKind, ver: i32) -> Template {
        Template {
            id,
            kind,
            vault_id: None,
            issuer_id: None,
            ver,
            body_typst: None,
            xlsx_layout: None,
            asset_shas: Vec::new(),
        }
    }
}

/// Last 4 digits of a collector's Aadhaar, as ASCII (FR-90; CR-086). Nothing here can hold more
/// than 4 digits.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct AadhaarLast4([u8; 4]);

impl AadhaarLast4 {
    /// Accepts exactly 4 ASCII digits; anything else is `VALIDATION` on `collector`. The error
    /// never echoes the input.
    // The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes).
    #[allow(clippy::result_large_err)]
    pub fn parse(s: &str) -> Result<AadhaarLast4, Error> {
        match <[u8; 4]>::try_from(s.as_bytes()) {
            Ok(b) if b.iter().all(u8::is_ascii_digit) => Ok(AadhaarLast4(b)),
            _ => {
                let mut err = Error::new(
                    ErrorCode::Validation,
                    "collector must be Aadhaar last four digits",
                );
                err.fields
                    .push(FieldErr::new("collector", "aadhaar_last4_format"));
                Err(err)
            }
        }
    }

    /// The 4 digits, for storage only; a DO shows [`AadhaarLast4::masked`].
    pub fn digits(&self) -> String {
        self.0.iter().map(|b| char::from(*b)).collect()
    }

    /// `****` then the 4 digits, the only way a DO shows them.
    pub fn masked(&self) -> String {
        format!("****{}", self.digits())
    }
}

impl fmt::Debug for AadhaarLast4 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AadhaarLast4(\"")?;
        for b in self.0 {
            f.write_char(char::from(b))?;
        }
        f.write_str("\")")
    }
}

/// Collector presented for a DO (paths/do.yaml `POST /dos` `collector`; CR-086).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Collector {
    /// `name` (paths/do.yaml).
    pub name: String,
    /// `aadhaar_last4` (paths/do.yaml).
    pub aadhaar_last4: AadhaarLast4,
}

impl Collector {
    /// Builds a presented collector (paths/do.yaml).
    pub fn new(name: String, aadhaar_last4: AadhaarLast4) -> Collector {
        Collector {
            name,
            aadhaar_last4,
        }
    }
}

/// The party's authority letter facts for this DO (paths/do.yaml `POST /dos` `authority_letter`;
/// CR-086).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuthorityLetter {
    /// `collector_name` (paths/do.yaml).
    pub collector_name: String,
    /// `aadhaar_last4` (paths/do.yaml).
    pub aadhaar_last4: AadhaarLast4,
    /// `letter_ref` (paths/do.yaml).
    pub letter_ref: String,
}

impl AuthorityLetter {
    /// Builds authority letter facts (paths/do.yaml).
    pub fn new(
        collector_name: String,
        aadhaar_last4: AadhaarLast4,
        letter_ref: String,
    ) -> AuthorityLetter {
        AuthorityLetter {
            collector_name,
            aadhaar_last4,
            letter_ref,
        }
    }
}

/// DO request (paths/do.yaml `POST /dos`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DoCreate {
    /// `trade_ids` (paths/do.yaml).
    pub trade_ids: Vec<TradeId>,
    /// `vault_id` (paths/do.yaml).
    pub vault_id: VaultId,
    /// `collector`, the presented collector (paths/do.yaml; CR-086).
    pub collector: Option<Collector>,
    /// `authority_letter`, the letter facts for this DO (paths/do.yaml; CR-086).
    pub authority_letter: Option<AuthorityLetter>,
}

impl DoCreate {
    /// Builds a DO request with no collector and no authority letter (paths/do.yaml).
    pub fn new(trade_ids: Vec<TradeId>, vault_id: VaultId) -> DoCreate {
        DoCreate {
            trade_ids,
            vault_id,
            collector: None,
            authority_letter: None,
        }
    }

    /// The same request with this presented collector and authority letter (CR-086).
    pub fn with_collector(
        self,
        collector: Option<Collector>,
        letter: Option<AuthorityLetter>,
    ) -> DoCreate {
        DoCreate {
            collector,
            authority_letter: letter,
            ..self
        }
    }
}

/// `{id, version}` of a document (paths/do.yaml `POST /dos` 201, `POST /dos/{id}/approve` 200).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DocRef {
    /// `id` (paths/do.yaml).
    pub id: DocId,
    /// `version` (paths/do.yaml).
    pub version: Version,
}

impl DocRef {
    /// Builds a document ref (paths/do.yaml).
    pub fn new(id: DocId, version: Version) -> DocRef {
        DocRef { id, version }
    }
}

/// A non-blocking DO check warning (paths/do.yaml `POST /dos` 201 `warning`; CR-087, CR-107).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DoWarning {
    /// Stable warning name, `invoice_amount_mismatch` or `rate_missing` (paths/do.yaml
    /// `warning.name`).
    pub name: &'static str,
    /// Invoice net (paths/do.yaml `warning.invoice_net_paise`).
    pub invoice_net: Money,
    /// Allotted amount (paths/do.yaml `warning.allotted_paise`); `None` exactly when the name is
    /// `rate_missing`, because the amount is not computed without every rate (CR-107).
    pub allotted: Option<Money>,
}

impl DoWarning {
    /// Builds a DO warning with a known allotted amount (paths/do.yaml).
    pub fn new(name: &'static str, invoice_net: Money, allotted: Money) -> DoWarning {
        DoWarning {
            name,
            invoice_net,
            allotted: Some(allotted),
        }
    }

    /// Builds a DO warning with no allotted amount, for `rate_missing` (paths/do.yaml; CR-107).
    pub fn without_allotted(name: &'static str, invoice_net: Money) -> DoWarning {
        DoWarning {
            name,
            invoice_net,
            allotted: None,
        }
    }
}

/// Vault delivery method (sql/0004 `vault.delivery_method`; 03-hld-channels §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DeliveryMethod {
    /// `email` via SMTP (sql/0004 `vault.delivery_method`).
    Email,
    /// `whatsapp` via the bridge outbox (sql/0004 `vault.delivery_method`).
    Whatsapp,
    /// `manual`: the group posts the file (sql/0004 `vault.delivery_method`).
    Manual,
}

/// Pack to send to a vault (03-hld-channels §4 `VaultDelivery::deliver(pack)`; sql/0004 `doc.vault_id`, `doc_version`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct VaultPack {
    /// Target vault (sql/0004 `doc.vault_id`).
    pub vault_id: VaultId,
    /// Document versions in the pack (sql/0004 `doc_version.id`; FR-118).
    pub docs: Vec<DocVersionId>,
}

impl VaultPack {
    /// Builds a pack (03-hld-channels §4).
    pub fn new(vault_id: VaultId, docs: Vec<DocVersionId>) -> VaultPack {
        VaultPack { vault_id, docs }
    }
}

/// Receipt of a vault delivery (03-hld-channels §4 `deliver(pack) -> receipt`; sql/0004 `vault.delivery_method`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct VaultReceipt {
    /// Method that delivered the pack (sql/0004 `vault.delivery_method`).
    pub method: DeliveryMethod,
}

impl VaultReceipt {
    /// Builds a receipt (03-hld-channels §4).
    pub fn new(method: DeliveryMethod) -> VaultReceipt {
        VaultReceipt { method }
    }
}

// ---- M19 recon ----------------------------------------------------------------------------

/// Kind of a recon finding (FR-28 missing, altered, extra, value diff; FR-81 nightly mismatch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReconKind {
    /// In the DB, not in the upload (FR-28).
    Missing,
    /// Present in both but different (FR-28).
    Altered,
    /// In the upload, not in the DB (FR-28).
    Extra,
    /// Value differs by more than Rs 1 (FR-28).
    ValueDiff,
    /// A nightly invariant failed: bars/lots, excess, sheet mirror (FR-81).
    Mismatch,
}

/// One recon finding (FR-28, FR-81; paths/recon.yaml `POST /recon/eod`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReconFlag {
    /// Finding kind (FR-28, FR-81).
    pub kind: ReconKind,
    /// What was flagged, for the report (FR-28).
    pub detail: String,
}

impl ReconFlag {
    /// Builds a finding (FR-28).
    pub fn new(kind: ReconKind, detail: impl Into<String>) -> ReconFlag {
        ReconFlag {
            kind,
            detail: detail.into(),
        }
    }
}

// ---- M20 asks, M21 outbox -----------------------------------------------------------------

/// Ask kind (sql/0005 `ask.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AskKind {
    /// `alias` (sql/0005 `ask.kind`).
    Alias,
    /// `merge` (sql/0005 `ask.kind`).
    Merge,
    /// `gst` (sql/0005 `ask.kind`).
    Gst,
    /// `unit` (sql/0005 `ask.kind`).
    Unit,
    /// `ambiguous` (sql/0005 `ask.kind`).
    Ambiguous,
    /// `do` (sql/0005 `ask.kind`).
    Do,
    /// `file` (sql/0005 `ask.kind`).
    File,
    /// `dup` (sql/0005 `ask.kind`).
    Dup,
}

/// Ask to open (sql/0005 `ask`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AskOpen {
    /// `kind` (sql/0005 `ask`).
    pub kind: AskKind,
    /// `chat_jid` (sql/0005 `ask`).
    pub chat_jid: String,
    /// `payload` as JSON text (sql/0005 `ask`).
    pub payload: String,
    /// `claim_key` to resume (sql/0005 `ask`).
    pub claim_key: Option<String>,
}

impl AskOpen {
    /// Ask with no claim key (sql/0005 `ask`).
    pub fn new(kind: AskKind, chat_jid: impl Into<String>, payload: impl Into<String>) -> AskOpen {
        AskOpen {
            kind,
            chat_jid: chat_jid.into(),
            payload: payload.into(),
            claim_key: None,
        }
    }
}

/// Opened ask: id and its Q-nnn (sql/0005 `ask.id`, `q_no`; 03-hld-modules §2 M20).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AskRef {
    /// `id` (sql/0005 `ask`).
    pub id: AskId,
    /// `q_no`, e.g. `Q-012` (sql/0005 `ask`).
    pub q_no: String,
}

impl AskRef {
    /// Builds an ask ref (sql/0005 `ask`).
    pub fn new(id: AskId, q_no: impl Into<String>) -> AskRef {
        AskRef {
            id,
            q_no: q_no.into(),
        }
    }
}

/// Outbox row kind (sql/0012 `outbox.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OutboxKind {
    /// `wa_reply` (sql/0012 `outbox.kind`).
    WaReply,
    /// `wa_react` (sql/0012 `outbox.kind`).
    WaReact,
    /// `wa_file` (sql/0012 `outbox.kind`).
    WaFile,
    /// `holding` (sql/0012 `outbox.kind`).
    Holding,
    /// `render` (sql/0012 `outbox.kind`).
    Render,
    /// `reallot` (sql/0012 `outbox.kind`).
    Reallot,
    /// `vault_deliver` (sql/0012 `outbox.kind`).
    VaultDeliver,
    /// `sheet_mirror` (sql/0012 `outbox.kind`).
    SheetMirror,
    /// `digest` (sql/0012 `outbox.kind`).
    Digest,
    /// `reminder` (sql/0012 `outbox.kind`).
    Reminder,
}

// ---- M23 wa-parse -------------------------------------------------------------------------

/// Message context for the parser (schemas/wa_inbound.schema.json; 03-hld-channels §3 job A input).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParseCtx {
    /// `chat_jid`: which group, for FR-109 (schemas/wa_inbound.schema.json).
    pub chat_jid: String,
    /// `sender` (schemas/wa_inbound.schema.json).
    pub sender: String,
    /// `reply_to_msg_id` (schemas/wa_inbound.schema.json).
    pub reply_to_msg_id: Option<String>,
    /// `edited` (schemas/wa_inbound.schema.json).
    pub edited: bool,
}

/// Part-fix line: peti count with an MCX price (schemas/wa_intent.schema.json `$defs.fix_line`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FixLine {
    /// `peti` (schemas/wa_intent.schema.json).
    pub peti: Option<u32>,
    /// `mcx` (schemas/wa_intent.schema.json).
    pub mcx: Option<Money>,
}

/// Parsed WA intent, the job A shape without the AI-only `confidence` (schemas/wa_intent.schema.json).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Intent {
    /// `kind` (schemas/wa_intent.schema.json).
    pub kind: Option<String>,
    /// `side` (schemas/wa_intent.schema.json).
    pub side: Option<Side>,
    /// `party_raw` (schemas/wa_intent.schema.json).
    pub party_raw: Option<String>,
    /// `party_match` (schemas/wa_intent.schema.json).
    pub party_match: Option<String>,
    /// `commodity` (schemas/wa_intent.schema.json).
    pub commodity: Option<String>,
    /// `qty` at 1e-4 (schemas/wa_intent.schema.json).
    pub qty: Option<Qty>,
    /// `unit` (schemas/wa_intent.schema.json).
    pub unit: Option<String>,
    /// `peti` (schemas/wa_intent.schema.json).
    pub peti: Option<u32>,
    /// `premium` (schemas/wa_intent.schema.json).
    pub premium: Option<Money>,
    /// `mcx` (schemas/wa_intent.schema.json).
    pub mcx: Option<Money>,
    /// `gst_incl_price` (schemas/wa_intent.schema.json).
    pub gst_incl_price: Option<Money>,
    /// `price_type` (schemas/wa_intent.schema.json).
    pub price_type: Option<String>,
    /// `fix_lines` (schemas/wa_intent.schema.json).
    pub fix_lines: Option<Vec<FixLine>>,
    /// `total_mode` (schemas/wa_intent.schema.json).
    pub total_mode: Option<String>,
    /// `delivery_hint` (schemas/wa_intent.schema.json).
    pub delivery_hint: Option<String>,
    /// `is_limit_order` (schemas/wa_intent.schema.json).
    pub is_limit_order: Option<bool>,
    /// `reply_to_msg_id` (schemas/wa_intent.schema.json).
    pub reply_to_msg_id: Option<String>,
    /// `unsure_fields` (schemas/wa_intent.schema.json).
    pub unsure_fields: Vec<String>,
}

// ---- M24 wa-flow, M31 wa-bridge -----------------------------------------------------------

/// WA message from the bridge (paths/wa.yaml `POST /wa/inbound`; schemas/wa_inbound.schema.json).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WaInbound {
    /// `msg_id` (schemas/wa_inbound.schema.json).
    pub msg_id: String,
    /// `chat_jid` (schemas/wa_inbound.schema.json).
    pub chat_jid: String,
    /// `sender` (schemas/wa_inbound.schema.json).
    pub sender: String,
    /// `ts` (schemas/wa_inbound.schema.json).
    pub ts: UtcTime,
    /// `text` (schemas/wa_inbound.schema.json).
    pub text: Option<String>,
    /// `media_ref` (schemas/wa_inbound.schema.json).
    pub media_ref: Option<String>,
    /// `reply_to_msg_id` (schemas/wa_inbound.schema.json).
    pub reply_to_msg_id: Option<String>,
    /// `edited` (schemas/wa_inbound.schema.json).
    pub edited: bool,
}

impl WaInbound {
    /// Message with the required fields (schemas/wa_inbound.schema.json `required`).
    pub fn new(
        msg_id: impl Into<String>,
        chat_jid: impl Into<String>,
        sender: impl Into<String>,
        ts: UtcTime,
        edited: bool,
    ) -> WaInbound {
        WaInbound {
            msg_id: msg_id.into(),
            chat_jid: chat_jid.into(),
            sender: sender.into(),
            ts,
            text: None,
            media_ref: None,
            reply_to_msg_id: None,
            edited,
        }
    }
}

/// Answer to `POST /wa/inbound` (paths/wa.yaml: 202 `{state, eyes}` or 200 stored result).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InboundAck {
    /// 202 IN_PROGRESS; `eyes` = react 👀 (paths/wa.yaml; FR-61).
    Accepted {
        /// `eyes` (paths/wa.yaml).
        eyes: bool,
    },
    /// 200 replay of the stored first result (paths/wa.yaml; NFR-17).
    Replay(StoredResult),
}

/// WA outbox item kind (paths/wa.yaml; schemas/wa_outbox.schema.json `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WaOutKind {
    /// `reply` (schemas/wa_outbox.schema.json).
    Reply,
    /// `react` (schemas/wa_outbox.schema.json).
    React,
    /// `file` (schemas/wa_outbox.schema.json).
    File,
    /// `holding` (schemas/wa_outbox.schema.json).
    Holding,
}

/// One WA outbox item (paths/wa.yaml `GET /wa/outbox`; schemas/wa_outbox.schema.json `$defs.item`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WaOutboxItem {
    /// `id` (schemas/wa_outbox.schema.json).
    pub id: OutboxId,
    /// `chat_jid` (schemas/wa_outbox.schema.json).
    pub chat_jid: String,
    /// `kind` (schemas/wa_outbox.schema.json).
    pub kind: WaOutKind,
    /// `reply_to` (schemas/wa_outbox.schema.json).
    pub reply_to: Option<String>,
    /// `text` (schemas/wa_outbox.schema.json).
    pub text: Option<String>,
    /// `emoji` (schemas/wa_outbox.schema.json).
    pub emoji: Option<String>,
    /// `doc_ref` (schemas/wa_outbox.schema.json).
    pub doc_ref: Option<String>,
    /// `claim_key` (schemas/wa_outbox.schema.json).
    pub claim_key: Option<String>,
}

impl WaOutboxItem {
    /// Item with the required fields (schemas/wa_outbox.schema.json `required`).
    pub fn new(id: OutboxId, chat_jid: impl Into<String>, kind: WaOutKind) -> WaOutboxItem {
        WaOutboxItem {
            id,
            chat_jid: chat_jid.into(),
            kind,
            reply_to: None,
            text: None,
            emoji: None,
            doc_ref: None,
            claim_key: None,
        }
    }
}

/// Page of WA outbox items (paths/wa.yaml `GET /wa/outbox`; schemas/wa_outbox.schema.json).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WaOutboxPage {
    /// `items` (schemas/wa_outbox.schema.json).
    pub items: Vec<WaOutboxItem>,
    /// `next_cursor` (schemas/wa_outbox.schema.json).
    pub next_cursor: Option<String>,
}

/// Send ack from the bridge (paths/wa.yaml `POST /wa/outbox/{id}/ack`; schemas/wa_ack.schema.json).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WaAck {
    /// `gowa_msg_id` (paths/wa.yaml).
    pub gowa_msg_id: String,
    /// `sent_at` (paths/wa.yaml).
    pub sent_at: UtcTime,
    /// `t0` (paths/wa.yaml).
    pub t0: UtcTime,
    /// `t1` (paths/wa.yaml).
    pub t1: UtcTime,
    /// `t7` (paths/wa.yaml).
    pub t7: UtcTime,
}

impl WaAck {
    /// Builds an ack (paths/wa.yaml).
    pub fn new(
        gowa_msg_id: impl Into<String>,
        sent_at: UtcTime,
        t0: UtcTime,
        t1: UtcTime,
        t7: UtcTime,
    ) -> WaAck {
        WaAck {
            gowa_msg_id: gowa_msg_id.into(),
            sent_at,
            t0,
            t1,
            t7,
        }
    }
}

// ---- M26 read -----------------------------------------------------------------------------

/// Page request `cursor`, `limit` <= 200 (paths/read.yaml).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PageReq {
    /// `cursor` (paths/read.yaml).
    pub cursor: Option<String>,
    /// `limit`, 1 to 200 (paths/read.yaml).
    pub limit: u16,
}

impl PageReq {
    /// First page of `limit` rows (paths/read.yaml).
    pub fn new(limit: u16) -> PageReq {
        PageReq {
            cursor: None,
            limit,
        }
    }
}

/// Page of read rows; each item is a JSON object text (paths/read.yaml `{items, next_cursor}`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Page {
    /// `items` (paths/read.yaml).
    pub items: Vec<String>,
    /// `next_cursor` (paths/read.yaml).
    pub next_cursor: Option<String>,
}

// ---- M28 ingest ---------------------------------------------------------------------------

/// One bar read from a document (schemas/doc_extract.schema.json `$defs.bar`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtractBar {
    /// `bar_no`, kept as text for leading zeros (schemas/doc_extract.schema.json).
    pub bar_no: String,
    /// `weight` at 1e-4 (schemas/doc_extract.schema.json).
    pub weight: Qty,
}

impl ExtractBar {
    /// Builds a bar (schemas/doc_extract.schema.json).
    pub fn new(bar_no: impl Into<String>, weight: Qty) -> ExtractBar {
        ExtractBar {
            bar_no: bar_no.into(),
            weight,
        }
    }
}

/// Document read by code, the job B shape without the AI-only `confidence` (schemas/doc_extract.schema.json).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct DocExtract {
    /// `doc_type` (schemas/doc_extract.schema.json).
    pub doc_type: Option<String>,
    /// `invoice_no` (schemas/doc_extract.schema.json).
    pub invoice_no: Option<String>,
    /// `bars` (schemas/doc_extract.schema.json).
    pub bars: Vec<ExtractBar>,
    /// `unsure_fields` (schemas/doc_extract.schema.json).
    pub unsure_fields: Vec<String>,
}

/// One allotment line (schemas/allot_extract.schema.json `$defs.allocation`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AllotLine {
    /// `party` (schemas/allot_extract.schema.json).
    pub party: String,
    /// `bar_no` (schemas/allot_extract.schema.json).
    pub bar_no: String,
    /// `weight` at 1e-4 (schemas/allot_extract.schema.json).
    pub weight: Qty,
}

impl AllotLine {
    /// Builds a line (schemas/allot_extract.schema.json).
    pub fn new(party: impl Into<String>, bar_no: impl Into<String>, weight: Qty) -> AllotLine {
        AllotLine {
            party: party.into(),
            bar_no: bar_no.into(),
            weight,
        }
    }
}

/// Allotment xlsx read by code, the job C shape without the AI-only `confidence` (schemas/allot_extract.schema.json).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AllotExtract {
    /// `allocations` (schemas/allot_extract.schema.json).
    pub allocations: Vec<AllotLine>,
    /// `unsure_fields` (schemas/allot_extract.schema.json).
    pub unsure_fields: Vec<String>,
}

// ---- M29 ai-adapter -----------------------------------------------------------------------

/// One provider step of a chain (paths/extract.yaml `chain[]`; 04-lld/00-contracts-api §3).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChainStep {
    /// `provider` (paths/extract.yaml).
    pub provider: String,
    /// `cap_ms`; `None` on the last step (paths/extract.yaml).
    pub cap_ms: Option<u32>,
}

impl ChainStep {
    /// Builds a step (paths/extract.yaml).
    pub fn new(provider: impl Into<String>, cap_ms: Option<u32>) -> ChainStep {
        ChainStep {
            provider: provider.into(),
            cap_ms,
        }
    }
}

/// `POST /v1/extract` body (paths/extract.yaml; 04-lld/00-contracts-api §3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtractRequest {
    /// `job` (paths/extract.yaml).
    pub job: String,
    /// `prompt_ver` (paths/extract.yaml).
    pub prompt_ver: String,
    /// `schema_ver` (paths/extract.yaml).
    pub schema_ver: String,
    /// `input` as JSON object text (paths/extract.yaml).
    pub input: String,
    /// `ctx` as JSON object text (paths/extract.yaml).
    pub ctx: String,
    /// `chain` (paths/extract.yaml).
    pub chain: Vec<ChainStep>,
    /// `claim_key` (paths/extract.yaml).
    pub claim_key: String,
    /// `attempt_id` fence, at least 1 (paths/extract.yaml).
    pub attempt_id: i32,
    /// `cloud_window_ms` (paths/extract.yaml).
    pub cloud_window_ms: u32,
    /// `local_deadline_ms` (paths/extract.yaml).
    pub local_deadline_ms: u32,
}

/// `status` of an extract call (paths/extract.yaml).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExtractStatus {
    /// `ok` (paths/extract.yaml).
    Ok,
    /// `exhausted`: core opens an ask (paths/extract.yaml; FR-120).
    Exhausted,
}

/// Outcome of one provider attempt (paths/extract.yaml `attempts[].outcome`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AttemptOutcome {
    /// `ok` (paths/extract.yaml).
    Ok,
    /// `timeout` (paths/extract.yaml).
    Timeout,
    /// `limit` (paths/extract.yaml).
    Limit,
    /// `error` (paths/extract.yaml).
    Error,
    /// `invalid` (paths/extract.yaml).
    Invalid,
    /// `skipped` (paths/extract.yaml).
    Skipped,
    /// `busy` (paths/extract.yaml).
    Busy,
    /// `fenced` (paths/extract.yaml).
    Fenced,
}

/// One provider attempt (paths/extract.yaml `attempts[]`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtractAttempt {
    /// `provider` (paths/extract.yaml).
    pub provider: String,
    /// `outcome` (paths/extract.yaml).
    pub outcome: AttemptOutcome,
    /// `ms` (paths/extract.yaml).
    pub ms: u32,
}

impl ExtractAttempt {
    /// Builds an attempt (paths/extract.yaml).
    pub fn new(provider: impl Into<String>, outcome: AttemptOutcome, ms: u32) -> ExtractAttempt {
        ExtractAttempt {
            provider: provider.into(),
            outcome,
            ms,
        }
    }
}

/// `POST /v1/extract` 200 body (paths/extract.yaml; 04-lld/00-contracts-api §3).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExtractResponse {
    /// `status` (paths/extract.yaml).
    pub status: ExtractStatus,
    /// `json` as JSON object text (paths/extract.yaml).
    pub json: Option<String>,
    /// `provider` (paths/extract.yaml).
    pub provider: Option<String>,
    /// `model` (paths/extract.yaml).
    pub model: Option<String>,
    /// `latency_ms` (paths/extract.yaml).
    pub latency_ms: u32,
    /// `queue_ms` (paths/extract.yaml).
    pub queue_ms: u32,
    /// `attempts` (paths/extract.yaml).
    pub attempts: Vec<ExtractAttempt>,
}

impl ExtractResponse {
    /// Response with no output and no attempts (paths/extract.yaml).
    pub fn new(status: ExtractStatus, latency_ms: u32, queue_ms: u32) -> ExtractResponse {
        ExtractResponse {
            status,
            json: None,
            provider: None,
            model: None,
            latency_ms,
            queue_ms,
            attempts: Vec::new(),
        }
    }
}

// ---- M35 metrics --------------------------------------------------------------------------

/// Latency row, stamps in ms (sql/0013 `metric_latency`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LatencyRow {
    /// `path` (sql/0013 `metric_latency`).
    pub path: String,
    /// `t0` (sql/0013 `metric_latency`).
    pub t0: Option<i64>,
    /// `t1` (sql/0013 `metric_latency`).
    pub t1: Option<i64>,
    /// `t2` (sql/0013 `metric_latency`).
    pub t2: Option<i64>,
    /// `t3` (sql/0013 `metric_latency`).
    pub t3: Option<i64>,
    /// `t4` (sql/0013 `metric_latency`).
    pub t4: Option<i64>,
    /// `t5` (sql/0013 `metric_latency`).
    pub t5: Option<i64>,
    /// `t6` (sql/0013 `metric_latency`).
    pub t6: Option<i64>,
    /// `t7` (sql/0013 `metric_latency`).
    pub t7: Option<i64>,
    /// `t_commit` (sql/0013 `metric_latency`).
    pub t_commit: Option<i64>,
    /// `t_pickup` (sql/0013 `metric_latency`).
    pub t_pickup: Option<i64>,
    /// `t_solve0` (sql/0013 `metric_latency`).
    pub t_solve0: Option<i64>,
    /// `t_solve1` (sql/0013 `metric_latency`).
    pub t_solve1: Option<i64>,
    /// `t_alloc_commit` (sql/0013 `metric_latency`).
    pub t_alloc_commit: Option<i64>,
    /// `t_visible` (sql/0013 `metric_latency`).
    pub t_visible: Option<i64>,
    /// `outcome` (sql/0013 `metric_latency`).
    pub outcome: String,
}

/// AI attempt cost row (sql/0013 `ai_attempt`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AiAttemptRow {
    /// `claim_key` (sql/0013 `ai_attempt`).
    pub claim_key: String,
    /// `attempt_id` (sql/0013 `ai_attempt`).
    pub attempt_id: i32,
    /// `provider` (sql/0013 `ai_attempt`).
    pub provider: String,
    /// `model` (sql/0013 `ai_attempt`).
    pub model: String,
    /// `outcome` (sql/0013 `ai_attempt`; paths/extract.yaml `attempts[].outcome`).
    pub outcome: AttemptOutcome,
    /// `ms` (sql/0013 `ai_attempt`).
    pub ms: i32,
    /// `queue_ms` (sql/0013 `ai_attempt`).
    pub queue_ms: i32,
    /// `tokens` (sql/0013 `ai_attempt`).
    pub tokens: Option<i32>,
    /// `cost_paise` (sql/0013 `ai_attempt`).
    pub cost_paise: Option<Money>,
}

impl AiAttemptRow {
    /// Row with the not-null columns (sql/0013 `ai_attempt`).
    pub fn new(
        claim_key: impl Into<String>,
        attempt_id: i32,
        provider: impl Into<String>,
        model: impl Into<String>,
        outcome: AttemptOutcome,
        ms: i32,
        queue_ms: i32,
    ) -> AiAttemptRow {
        AiAttemptRow {
            claim_key: claim_key.into(),
            attempt_id,
            provider: provider.into(),
            model: model.into(),
            outcome,
            ms,
            queue_ms,
            tokens: None,
            cost_paise: None,
        }
    }
}
