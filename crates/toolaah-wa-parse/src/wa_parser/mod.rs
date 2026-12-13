//! CR-134 (M23): [`WaParser`], the one `impl WaParse` (03-hld-modules §2 M23; FR-60, FR-61,
//! FR-108, FR-109). It chains the existing readers and routes the result by group; it rewrites
//! none of them and is pure (no I/O, clock or global state).
//!
//! [`WaParser::parse`] steps, in order:
//! 1. text over 4096 bytes is `Unknown` (04-lld/01-budgets-pure M23);
//! 2. a chat that is neither group, or an empty `chat_jid`, is `Unknown` (FR-60);
//! 3. readers are tried in the fixed order **number_kind, total, more, qty_cut, booking**. A
//!    reader's `Unknown` (or `None` from qty_cut) tries the next; `Ambiguous` or `Ok` stops the
//!    chain, and a `WrongGroup` from a reader is returned unchanged:
//!    - number_kind before booking: booking would take `PURCHASE JJPL 1 PETI 150169` as an
//!      unpriced trade, where FR-108 asks MCX or net;
//!    - total, more and qty_cut before booking: booking would read `Total 10 peti`,
//!      `10 peti more` and `cut 2 peti mcx 152739` as a `trade`. The three never accept the
//!      same text, so their order among themselves changes nothing;
//! 4. no reader taking the text is `Unknown`;
//! 5. the result is routed with [`groups::route`]: `WrongGroup` when its home is the other
//!    group (FR-109), else the reader's result unchanged.
//!
//! Routing kinds (homes come from [`groups::table::KINDS`]):
//!
//! | reader result                         | kind          |
//! |---------------------------------------|---------------|
//! | number_kind `Ambiguous`               | `BareNumber`  |
//! | total / more `Ok`                     | `TopUp`       |
//! | booking `trade` with `gst_incl_price` | `Outright`    |
//! | booking `trade`, side `Buy`           | `BookingBuy`  |
//! | booking `trade`, any other side       | `BookingSell` |
//! | booking `fix`                         | `McxFix`      |
//! | booking `cancel`                      | `Cancel`      |
//! | qty_cut `Some`                        | not routed: taken in either group |
//!
//! Delivery exception: a `trade` in LKS Delivery with no `premium`, `mcx` or `gst_incl_price` is
//! the allotment-request shape (`<party> <n> peti today delivery`, 03-hld-channels §1), so it is
//! `Unknown`, not `WrongGroup`.
//!
//! `net_fix` and `extra_short_settlement` return other types and are not part of the port.

use toolaah_ports::{Intent, ParseCtx, ParseErr, Side, WaParse};

use crate::groups::table::CommandKind;
use crate::groups::{self, Group, GroupConfig};
use crate::{booking, more, number_kind, qty_cut, total};

/// Longest message read, in bytes (04-lld/01-budgets-pure M23).
const MAX_TEXT: usize = 4096;
/// Booking's `kind` for a deal (`booking` words, U1.52).
const TRADE: &str = "trade";
/// Booking's `kind` for an MCX fix (`booking` words, U1.52).
const FIX: &str = "fix";
/// Booking's `kind` for a cancel (`booking` words, U1.52).
const CANCEL: &str = "cancel";

/// A reader with the `WaParse::parse` shape.
type Reader = fn(&str, &ParseCtx) -> Result<Intent, ParseErr>;
/// The routing kind of the result that stopped the chain; `None` is taken in either group.
type Route = fn(&Result<Intent, ParseErr>) -> Option<CommandKind>;

/// The readers in their fixed order, each with its routing kind (module doc).
const READERS: [(Reader, Route); 5] = [
    (number_kind::parse, |_| Some(CommandKind::BareNumber)),
    (total::parse_total, |_| Some(CommandKind::TopUp)),
    (more::parse_more, |_| Some(CommandKind::TopUp)),
    (
        |text, ctx| qty_cut::parse_qty_cut(text, ctx).ok_or(ParseErr::Unknown),
        |_| None,
    ),
    (booking::parse, booking_kind),
];

/// The M23 parser behind the `WaParse` port, built from the two group jids (FR-60).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaParser {
    groups: GroupConfig,
}

impl WaParser {
    /// A parser that routes by the jids in `groups` (FR-60, FR-109).
    pub fn new(groups: GroupConfig) -> Self {
        Self { groups }
    }
}

impl WaParse for WaParser {
    /// Runs the steps in the module doc; reads only `text` and `ctx`.
    fn parse(&self, text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
        if text.len() > MAX_TEXT {
            return Err(ParseErr::Unknown);
        }
        let group = groups::chat_group(ctx, &self.groups).ok_or(ParseErr::Unknown)?;
        let (out, route) = READERS
            .iter()
            .find_map(|(read, route)| {
                let out = read(text, ctx);
                (out != Err(ParseErr::Unknown)).then_some((out, route))
            })
            .ok_or(ParseErr::Unknown)?;
        let Some(kind) = route(&out) else {
            return out;
        };
        if group == Group::Delivery && unpriced_trade(&out) {
            return Err(ParseErr::Unknown);
        }
        groups::route(kind, ctx, &self.groups)?;
        out
    }
}

/// The routing kind of a booking result (module doc table).
fn booking_kind(out: &Result<Intent, ParseErr>) -> Option<CommandKind> {
    let intent = out.as_ref().ok()?;
    match intent.kind.as_deref() {
        Some(FIX) => Some(CommandKind::McxFix),
        Some(CANCEL) => Some(CommandKind::Cancel),
        _ if intent.gst_incl_price.is_some() => Some(CommandKind::Outright),
        _ if intent.side == Some(Side::Buy) => Some(CommandKind::BookingBuy),
        _ => Some(CommandKind::BookingSell),
    }
}

/// A `trade` with no `premium`, `mcx` or `gst_incl_price`: the allotment-request shape.
fn unpriced_trade(out: &Result<Intent, ParseErr>) -> bool {
    matches!(out, Ok(i) if i.kind.as_deref() == Some(TRADE)
        && i.premium.is_none()
        && i.mcx.is_none()
        && i.gst_incl_price.is_none())
}
