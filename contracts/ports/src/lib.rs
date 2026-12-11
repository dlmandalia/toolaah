#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::float_arithmetic)]
//! M00 ports: one trait per module M01-M36, their DTOs and `mockall` mocks behind feature `mock` (03-hld-modules §1, §2).

mod bar_impact;
mod dto;
mod error;
mod pure;
mod service;
mod m38_notes;

pub use bar_impact::*;
pub use dto::*;
pub use error::{Error, ErrorCode, FieldErr};
pub use pure::*;
pub use service::*;
pub use m38_notes::*;
pub use toolaah_clock::{Clock, IstDate, Mono, UtcTime};

/// Module id to its port trait name(s), M01-M36 then M38 in `03-hld-modules.md` §2 order; M37 core-bin has none.
pub const MODULE_PORTS: &[(&str, &[&str])] = &[
    ("M01", &["Db"]),
    ("M02", &["Ledger"]),
    ("M03", &["Idem"]),
    ("M04", &["SiteConfig", "Settings"]),
    ("M05", &["PartyService", "AliasMatcher"]),
    ("M06", &["Units"]),
    ("M07", &["Pricing"]),
    ("M08", &["Tax"]),
    ("M09", &["TradeService"]),
    ("M10", &["StockService"]),
    ("M11", &["AllocEngine"]),
    ("M12", &["AllocService"]),
    ("M13", &["ExcessLedger"]),
    ("M14", &["DocStore", "Series"]),
    ("M15", &["Render"]),
    ("M16", &["DoService"]),
    ("M17", &["VaultDelivery", "TemplateStore"]),
    ("M18", &["DeliveryService"]),
    ("M19", &["Recon"]),
    ("M20", &["Asks"]),
    ("M21", &["Outbox"]),
    ("M22", &["Notify"]),
    ("M23", &["WaParse"]),
    ("M24", &["WaFlow"]),
    ("M25", &["Api"]),
    ("M26", &["Read"]),
    ("M27", &["Sheet"]),
    ("M28", &["Ingest"]),
    ("M29", &["AiAdapter"]),
    ("M30", &["Prompts"]),
    ("M31", &["WaBridge"]),
    ("M32", &["Ui"]),
    ("M33", &["Deploy"]),
    ("M34", &["Ops"]),
    ("M35", &["Metrics"]),
    ("M36", &["E2e"]),
    ("M38", &["NoteService", "SettleService"]),
];
