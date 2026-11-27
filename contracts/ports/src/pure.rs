//! Pure ports (M07, M08, M11, M15, M23, M28): synchronous, `Send + Sync`, `Copy` error enums (04-lld/00-error-codes §1, 04-lld/01-budgets-pure).

use toolaah_types::{ExactMoney, Money};

use crate::dto::{
    AllotExtract, DocExtract, DocKind, Intent, Net, ParseCtx, Plan, PriceInput, Side, SolveInput,
    TaxLines, TaxProfile, Template,
};

/// M07 pricing failure (04-lld/01-budgets-pure M07).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PricingErr {
    /// Checked i64/i128 math overflowed (04-lld/01-budgets-pure M07).
    Overflow,
    /// A field the pricing type needs is absent; carries the field name (04-lld/01-budgets-pure M07).
    MissingField(&'static str),
    /// The pricing type cannot be priced this way (04-lld/01-budgets-pure M07).
    BadPricingType,
}

/// M08 tax failure (04-lld/01-budgets-pure M08).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaxErr {
    /// Checked math overflowed (04-lld/01-budgets-pure M08).
    Overflow,
    /// The tax profile snapshot is not known (04-lld/01-budgets-pure M08).
    UnknownProfile,
}

/// M11 solver failure (04-lld/01-budgets-pure M11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolveErr {
    /// No plan satisfies the pins and quantities (04-lld/01-budgets-pure M11).
    Infeasible,
    /// More than 100 bars; carries the count (04-lld/01-budgets-pure M11).
    TooMany(u32),
    /// The 1 s hard cap was hit (04-lld/01-budgets-pure M11).
    Deadline,
}

/// M15 render failure (04-lld/01-budgets-pure M15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderErr {
    /// The template does not compile or fill (04-lld/01-budgets-pure M15).
    Template,
    /// A template asset is missing; carries its sha256 (04-lld/01-budgets-pure M15).
    Asset([u8; 32]),
    /// Output is over the 10 MB cap (04-lld/01-budgets-pure M15).
    TooLarge,
}

/// M23 WA parse failure (04-lld/01-budgets-pure M23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseErr {
    /// No known command (04-lld/01-budgets-pure M23).
    Unknown,
    /// Two readings, e.g. MCX vs net; carries both (04-lld/01-budgets-pure M23, FR-108).
    Ambiguous(&'static str, &'static str),
    /// The command belongs to the other group (04-lld/01-budgets-pure M23, FR-109).
    WrongGroup,
}

/// M28 ingest failure (04-lld/01-budgets-pure M28).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IngestErr {
    /// The layout is not a known one (04-lld/01-budgets-pure M28).
    Layout,
    /// The file cannot be read (04-lld/01-budgets-pure M28).
    Corrupt,
    /// The file is over the 10 MB cap (04-lld/01-budgets-pure M28).
    TooLarge,
    /// The 3 s worker deadline passed (04-lld/01-budgets-pure M28).
    Timeout,
}

/// M07 port: `price(trade)->Net`, `round_inr` (03-hld-modules §2 M07; 04-lld/01-budgets-pure M07).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Pricing: Send + Sync {
    /// Net rate and exact value of a trade, rounded nowhere (03-hld-modules §2 M07; FR-45, FR-58, FR-78).
    fn price(&self, trade: &PriceInput) -> Result<Net, PricingErr>;
    /// Rounds a final INR value once to whole rupees, .50 up (03-hld-modules §2 M07; FR-45).
    fn round_inr(&self, value: ExactMoney) -> Result<Money, PricingErr>;
}

/// M08 port: `tax(side, taxable, profile)` (03-hld-modules §2 M08; 04-lld/01-budgets-pure M08).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Tax: Send + Sync {
    /// Tax lines for a taxable value under the trade's profile snapshot (03-hld-modules §2 M08; FR-59).
    fn tax(&self, side: Side, taxable: Money, profile: &TaxProfile) -> Result<TaxLines, TaxErr>;
}

/// M11 port: `solve(input)->plan` FIFO, least excess, pins (03-hld-modules §2 M11; 04-lld/01-budgets-pure M11).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait AllocEngine: Send + Sync {
    /// Bar-to-trade plan (03-hld-modules §2 M11; FR-18, FR-82..84).
    fn solve(&self, input: &SolveInput) -> Result<Plan, SolveErr>;
}

/// M15 port: `render(kind, model, template)->bytes` (03-hld-modules §2 M15; 04-lld/01-budgets-pure M15).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Render: Send + Sync {
    /// Renders a document; `model` is the template model as JSON text (03-hld-modules §2 M15).
    fn render(&self, kind: DocKind, model: &str, template: &Template)
    -> Result<Vec<u8>, RenderErr>;
}

/// M23 port: `parse(text, ctx)->Intent` (03-hld-modules §2 M23; 03-hld-channels §1).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait WaParse: Send + Sync {
    /// Code-first parse of one WA message (03-hld-modules §2 M23; 04-lld/01-budgets-pure M23).
    fn parse(&self, text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr>;
}

/// M28 port: Rust PDF / xlsx reader run in the ingest child (03-hld-modules §2 M28; 04-lld/01-budgets-pure M28).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Ingest: Send + Sync {
    /// Reads a packing list / DO / invoice file into the AI job B shape (03-hld-channels §3; doc_extract.schema.json).
    fn doc_extract(&self, file: &[u8]) -> Result<DocExtract, IngestErr>;
    /// Reads a known-layout allotment xlsx into the AI job C shape (03-hld-channels §3; allot_extract.schema.json).
    fn allot_extract(&self, file: &[u8]) -> Result<AllotExtract, IngestErr>;
}
