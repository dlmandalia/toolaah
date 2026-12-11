//! Txn plans for the C-R3-lint (09-delta-v048-txn.md header, §8): each txn is a prefix, sibling
//! arms and a suffix of [`super::sql`] statements, in the order the txn runs them. One path is
//! prefix + one arm + suffix; sibling arms are never joined. An error return ends a path early, so
//! every shorter path is a prefix of a listed one. A step that runs only when a booking is linked
//! (`TRADE_SHARE`) or the old invoice has a DO (`DO_CURRENT_REV`, CR-104) is listed; leaving it out
//! never breaks F8 order.

use super::sql;

/// One sibling arm of a txn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arm {
    pub name: &'static str,
    pub steps: &'static [&'static str],
}

/// One txn: `prefix`, then exactly one of `arms`, then `suffix`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TxnPlan {
    pub name: &'static str,
    pub prefix: &'static [&'static str],
    pub arms: &'static [Arm],
    pub suffix: &'static [&'static str],
}

impl TxnPlan {
    /// The linear path for `arm`: prefix + that arm + suffix; `None` for an unknown arm.
    pub fn path(&self, arm: &str) -> Option<Vec<&'static str>> {
        let arm = self.arms.iter().find(|a| a.name == arm)?;
        Some(
            self.prefix
                .iter()
                .chain(arm.steps)
                .chain(self.suffix)
                .copied()
                .collect(),
        )
    }

    /// Every linear path, one per arm, with the arm name.
    pub fn paths(&self) -> Vec<(&'static str, Vec<&'static str>)> {
        self.arms
            .iter()
            .filter_map(|a| self.path(a.name).map(|p| (a.name, p)))
            .collect()
    }
}

/// txn.md §1: `trade` only when a booking is linked; the `invoice_bar` INSERT (CR-082) is at the
/// `invoice` slot.
pub const INGEST_PLAN: TxnPlan = TxnPlan {
    name: "ingest",
    prefix: &[],
    arms: &[
        Arm {
            name: "with_booking",
            steps: &[sql::TRADE_SHARE],
        },
        Arm {
            name: "without_booking",
            steps: &[],
        },
    ],
    suffix: &[
        sql::INVOICE_INSERT,
        sql::INVOICE_BAR_INSERT,
        sql::LEDGER_HEAD,
    ],
};

/// txn.md §2: the SAVEPOINT success arm and the 23505 rollback arm.
pub const FIRST_CURRENT_PLAN: TxnPlan = TxnPlan {
    name: "first_current",
    prefix: &[
        sql::INVOICE_READ,
        sql::TRADE_SHARE,
        sql::INVOICE_LOCK_RECEIVED,
        sql::SAVEPOINT_FIRST_CURRENT,
        sql::INVOICE_FIRST_CURRENT_CAS,
    ],
    arms: &[
        Arm {
            name: "savepoint_success",
            steps: &[],
        },
        Arm {
            name: "unique_rollback",
            steps: &[sql::ROLLBACK_FIRST_CURRENT, sql::OUTBOX_NOTIFY_LKS],
        },
    ],
    suffix: &[sql::LEDGER_HEAD],
};

/// txn.md §3 confirm after the channel fence, shared by UI and WA.
macro_rules! confirm_steps {
    ($($fence:expr)?) => {
        &[
            $($fence,)?
            sql::INVOICE_READ,
            sql::TRADE_SHARE,
            sql::INVOICE_LOCK_PAIR,
            sql::BIND_PROMPT_SHARE,
            sql::DO_CURRENT_REV,
            sql::INVOICE_SUPERSEDE_OLD_CAS,
            sql::INVOICE_CURRENT_NEW_CAS,
            sql::SETTLEMENT_SHARE,
            sql::ADJUST_READ,
            sql::NOTE_LOCK_BY_REF,
            sql::NOTE_ADJUST,
            sql::ADJUST_INSERT,
            sql::OUTBOX_NOTIFY_LKS,
        ]
    };
}

/// Confirm arms: the sheet-mirror row only when the sheet was already posted.
const CONFIRM_ARMS: &[Arm] = &[
    Arm {
        name: "sheet_posted",
        steps: &[sql::OUTBOX_SHEET_MIRROR],
    },
    Arm {
        name: "sheet_not_posted",
        steps: &[],
    },
];

/// txn.md §3 UI confirm: starts at `invoice` (no `msg_claim`).
pub const CONFIRM_UI_PLAN: TxnPlan = TxnPlan {
    name: "confirm_ui",
    prefix: confirm_steps!(),
    arms: CONFIRM_ARMS,
    suffix: &[sql::LEDGER_HEAD],
};

/// txn.md §3 WA confirm: `msg_claim FOR UPDATE` first.
pub const CONFIRM_WA_PLAN: TxnPlan = TxnPlan {
    name: "confirm_wa",
    prefix: confirm_steps!(sql::MSG_CLAIM_LOCK),
    arms: CONFIRM_ARMS,
    suffix: &[sql::LEDGER_HEAD],
};

/// txn.md §6 FR-156 prompt: new row `FOR SHARE`, no CAS. A repeat for the pair reads the first
/// token and writes nothing else (NFR-17).
pub const BIND_PROMPT_PLAN: TxnPlan = TxnPlan {
    name: "bind_prompt",
    prefix: &[
        sql::INVOICE_READ,
        sql::INVOICE_SHARE_RECEIVED,
        sql::BIND_PROMPT_INSERT,
    ],
    arms: &[
        Arm {
            name: "new_prompt",
            steps: &[sql::OUTBOX_NOTIFY_LKS, sql::LEDGER_HEAD],
        },
        Arm {
            name: "repeat_prompt",
            steps: &[sql::BIND_PROMPT_READ_TOKEN],
        },
    ],
    suffix: &[],
};

/// CR-064 net line (12-delta-v061-txn2.md §1 B2): the chain's CURRENT row `FOR UPDATE`, then the
/// one `invoice_line` INSERT at the `invoice` slot. The caller (bill path B, U2.64) runs it inside
/// its own txn.
pub const NET_LINE_PLAN: TxnPlan = TxnPlan {
    name: "net_line",
    prefix: &[],
    arms: &[Arm {
        name: "net_line",
        steps: &[sql::INVOICE_LOCK_CURRENT_BY_ROOT, sql::INVOICE_LINE_INSERT],
    }],
    suffix: &[],
};

/// Every invoice txn plan.
pub const PLANS: &[TxnPlan] = &[
    INGEST_PLAN,
    FIRST_CURRENT_PLAN,
    CONFIRM_UI_PLAN,
    CONFIRM_WA_PLAN,
    BIND_PROMPT_PLAN,
    NET_LINE_PLAN,
];
