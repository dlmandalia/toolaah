//! U1.51 (M23): the one table of WA command kinds, their home group, the group display
//! names and the wrong-group answer wording (FR-60, FR-109; 03-hld-channels §1).
//! PROVISIONAL: the command words are PROPOSED pending Dipen (03-hld-channels §1).

use super::Group;

/// Where a command kind may be sent (FR-60; 03-hld-channels §1 `group` column).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    /// Only LKS Bullion (FR-60).
    Bullion,
    /// Only LKS Delivery (FR-60).
    Delivery,
    /// Either group (FR-60).
    Any,
}

/// One WA command kind per 03-hld-channels §1 row (FR-60, FR-109).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    /// Booking sell (FR-60; 03-hld-channels §1).
    BookingSell,
    /// Booking buy (FR-60; 03-hld-channels §1).
    BookingBuy,
    /// MCX fix (FR-60; 03-hld-channels §1).
    McxFix,
    /// Premium (FR-60; 03-hld-channels §1).
    Premium,
    /// Outright with-GST price (FR-60; 03-hld-channels §1).
    Outright,
    /// Top-up (FR-60; 03-hld-channels §1).
    TopUp,
    /// Delivery hint (FR-60; 03-hld-channels §1).
    DeliveryHint,
    /// Bare number (FR-60; 03-hld-channels §1).
    BareNumber,
    /// Allotment request (FR-60; 03-hld-channels §1).
    AllotmentRequest,
    /// Allotment file (FR-60; 03-hld-channels §1).
    AllotmentFile,
    /// Status (FR-60; 03-hld-channels §1).
    Status,
    /// Approve / send (FR-60; 03-hld-channels §1).
    ApproveSend,
    /// Limit order (FR-60; 03-hld-channels §1).
    LimitOrder,
    /// Cancel, PROVISIONAL (FR-60; 03-hld-channels §1).
    Cancel,
    /// DO request, PROVISIONAL (FR-60; 03-hld-channels §1).
    DoRequest,
    /// Delivery done, PROVISIONAL (FR-60; 03-hld-channels §1).
    DeliveryDone,
    /// Spot, PROVISIONAL (FR-60; 03-hld-channels §1).
    Spot,
}

/// One row of [`KINDS`]: a kind, its stable snake_case name, its home and whether its
/// words are PROPOSED in 03-hld-channels §1 (FR-60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindRow {
    /// The kind (FR-60).
    pub kind: CommandKind,
    /// Stable snake_case name; lookup is exact and case-sensitive (FR-60).
    pub name: &'static str,
    /// Home group (FR-60).
    pub home: Home,
    /// Words are PROPOSED in 03-hld-channels §1, pending Dipen (FR-60).
    pub provisional: bool,
}

const fn row(kind: CommandKind, name: &'static str, home: Home, provisional: bool) -> KindRow {
    KindRow {
        kind,
        name,
        home,
        provisional,
    }
}

/// Every command kind with its home group (FR-60; 03-hld-channels §1).
#[rustfmt::skip]
pub static KINDS: [KindRow; 17] = [
    row(CommandKind::BookingSell, "booking_sell", Home::Bullion, false),
    row(CommandKind::BookingBuy, "booking_buy", Home::Bullion, false),
    row(CommandKind::McxFix, "mcx_fix", Home::Bullion, false),
    row(CommandKind::Premium, "premium", Home::Bullion, false),
    row(CommandKind::Outright, "outright", Home::Bullion, false),
    row(CommandKind::TopUp, "top_up", Home::Bullion, false),
    row(CommandKind::DeliveryHint, "delivery_hint", Home::Any, false),
    row(CommandKind::BareNumber, "bare_number", Home::Bullion, false),
    row(CommandKind::AllotmentRequest, "allotment_request", Home::Delivery, false),
    row(CommandKind::AllotmentFile, "allotment_file", Home::Any, false),
    row(CommandKind::Status, "status", Home::Any, false),
    row(CommandKind::ApproveSend, "approve_send", Home::Any, false),
    row(CommandKind::LimitOrder, "limit_order", Home::Any, false),
    row(CommandKind::Cancel, "cancel", Home::Any, true), // PROVISIONAL
    row(CommandKind::DoRequest, "do_request", Home::Delivery, true), // PROVISIONAL
    row(CommandKind::DeliveryDone, "delivery_done", Home::Delivery, true), // PROVISIONAL
    row(CommandKind::Spot, "spot", Home::Bullion, true), // PROVISIONAL
];

impl CommandKind {
    /// The kind with this exact snake_case name, or `None` (FR-60).
    pub fn from_name(name: &str) -> Option<Self> {
        KINDS.iter().find(|r| r.name == name).map(|r| r.kind)
    }

    /// This kind's row in [`KINDS`] (FR-60).
    pub fn row(self) -> Option<&'static KindRow> {
        KINDS.iter().find(|r| r.kind == self)
    }

    /// This kind's snake_case name, or `None` if it has no row (FR-60).
    pub fn name(self) -> Option<&'static str> {
        self.row().map(|r| r.name)
    }

    /// This kind's home group, or `None` if it has no row (FR-60).
    pub fn home(self) -> Option<Home> {
        self.row().map(|r| r.home)
    }
}

/// The group's display name (FR-60, FR-109).
pub const fn display_name(group: Group) -> &'static str {
    match group {
        Group::Bullion => "LKS Bullion",
        Group::Delivery => "LKS Delivery",
    }
}

/// The wrong-group answer text for `mention`, naming `home` (FR-109). PROVISIONAL wording.
pub fn wrong_group_text(mention: &str, home: Group) -> String {
    format!(
        "{mention} this belongs in {}. Nothing was saved.",
        display_name(home)
    )
}
