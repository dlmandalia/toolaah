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

/// Every command kind with its home group (FR-60; 03-hld-channels §1).
#[rustfmt::skip]
pub static KINDS: [KindRow; 17] = [
    KindRow { kind: CommandKind::BookingSell, name: "booking_sell", home: Home::Bullion, provisional: false },
    KindRow { kind: CommandKind::BookingBuy, name: "booking_buy", home: Home::Bullion, provisional: false },
    KindRow { kind: CommandKind::McxFix, name: "mcx_fix", home: Home::Bullion, provisional: false },
    KindRow { kind: CommandKind::Premium, name: "premium", home: Home::Bullion, provisional: false },
    KindRow { kind: CommandKind::Outright, name: "outright", home: Home::Bullion, provisional: false },
    KindRow { kind: CommandKind::TopUp, name: "top_up", home: Home::Bullion, provisional: false },
    KindRow { kind: CommandKind::DeliveryHint, name: "delivery_hint", home: Home::Any, provisional: false },
    KindRow { kind: CommandKind::BareNumber, name: "bare_number", home: Home::Bullion, provisional: false },
    KindRow { kind: CommandKind::AllotmentRequest, name: "allotment_request", home: Home::Delivery, provisional: false },
    KindRow { kind: CommandKind::AllotmentFile, name: "allotment_file", home: Home::Any, provisional: false },
    KindRow { kind: CommandKind::Status, name: "status", home: Home::Any, provisional: false },
    KindRow { kind: CommandKind::ApproveSend, name: "approve_send", home: Home::Any, provisional: false },
    KindRow { kind: CommandKind::LimitOrder, name: "limit_order", home: Home::Any, provisional: false },
    KindRow { kind: CommandKind::Cancel, name: "cancel", home: Home::Any, provisional: true }, // PROVISIONAL
    KindRow { kind: CommandKind::DoRequest, name: "do_request", home: Home::Delivery, provisional: true }, // PROVISIONAL
    KindRow { kind: CommandKind::DeliveryDone, name: "delivery_done", home: Home::Delivery, provisional: true }, // PROVISIONAL
    KindRow { kind: CommandKind::Spot, name: "spot", home: Home::Bullion, provisional: true }, // PROVISIONAL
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
