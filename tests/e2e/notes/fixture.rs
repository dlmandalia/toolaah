//! Stack facts and golden values the notes ATs use, defined once.
//!
//! The stack seed (`tests/site/seed.sql`) holds FR-60 settings only. The
//! suite adds its own master rows from `notes/seed.sql` (one legal entity,
//! one issuer for the Q series; CR-151) and Settings `default_issuer` (the
//! lowest issuer id) from `notes/default_issuer.sql`, restarting core when
//! it adds it (CR-167). Group JIDs are read from core Settings at run time
//! and the two member phones are fixed here.

/// Compose service names, looked up in `crate::stack::SERVICES`.
pub const CORE: &str = "toolaah-core";
pub const BRIDGE: &str = "toolaah-wa-bridge";
pub const STUB: &str = "toolaah-gowa-stub";

/// Settings key of the LKS Bullion group JID, a JSON string (FR-60;
/// `crates/toolaah-settings/src/dest_jid/mem.rs`).
pub const BULLION_JID_KEY: &str = "fr60_bullion_jid";
/// Settings key of the LKS Delivery group JID, a JSON string (FR-60;
/// `crates/toolaah-delivery/src/delivery_net/mod.rs` `FR60_DELIVERY_JID_KEY`).
pub const DELIVERY_JID_KEY: &str = "fr60_delivery_jid";

/// X: the LKS member who sends the qty-cut message (FR-128).
pub const X_PHONE: &str = "919800000101";
/// Y: the LKS member who confirms the buyback premium. Never X.
pub const Y_PHONE: &str = "919800000102";

/// Name of the legal entity every notes party is created under
/// (`PartyCreate.legal_entity_id`). `notes/seed.sql` inserts it when it is
/// missing and the suite reads its id back by this name, so no id is
/// hard-coded (CR-151).
pub const LEGAL_ENTITY_NAME: &str = "U322 LKS";
/// `commodity.id` of silver (first row of `0001_unit_commodity.sql`).
pub const SILVER_ID: i64 = 1;
/// Unit of every silver qty here; `Qty.value` is i64 at 1e-4 kg.
pub const KG: &str = "kg";
/// One kg as a `Qty.value`.
pub const KG_E4: i64 = 10_000;

/// Fake-clock dates (annex §1: today 27-11, delivery day 30-11, IST) as
/// 10:00 IST in UTC, and the same days as `YYYY-MM-DD`.
pub const TODAY_27_11: &str = "2026-11-27T04:30:00Z";
pub const DAY_30_11: &str = "2026-11-30T04:30:00Z";
pub const DATE_27_11: &str = "2026-11-27";
pub const DATE_30_11: &str = "2026-11-30";

/// GC-16 (annex §2): sale 35 kg; sell net 153752 = MCX 153452 + prem 300;
/// sq-off MCX 152439 + confirmed buyback prem 300 = buyback net 152739;
/// 35 x (153752 - 152739) = 35,455 receivable, DN.
pub const GC16_QTY_KG: i64 = 35;
pub const GC16_SELL_MCX_PAISE: i64 = 15_345_200;
pub const GC16_SELL_PREM_PAISE: i64 = 30_000;
pub const GC16_SELL_NET_PAISE: i64 = 15_375_200;
pub const GC16_SQOFF_MCX_PAISE: i64 = 15_243_900;
/// The buyback premium Y confirms in the group, in rupees per kg.
pub const GC16_BUYBACK_PREM_RUPEE: i64 = 300;
pub const GC16_BUYBACK_NET_PAISE: i64 = 15_273_900;
pub const GC16_AMOUNT_RUPEE: i64 = 35_455;

/// One 30 kg bar, enough stock for a 30 kg future sale (1 peti).
pub const BAR_E4: i64 = 300_000;
