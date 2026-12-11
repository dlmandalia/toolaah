//! Fixture plans modelled step by step on 12-delta-v061-txn.md §3 (handover + credit) and
//! txn2.md §1-§5 (bill path B, fix, link, pick, settle). Unlocked reads stay in the plans so each
//! path reads like the LLD; the lint drops them.

use crate::plan::{TxnPlan, arm};

// Step 0 fence and claim DONE (a re-touch of the fenced row).
pub const CLAIM_LOCK: &str = "SELECT attempt_id FROM msg_claim WHERE key = $1 FOR UPDATE";
pub const CLAIM_DONE: &str = "UPDATE msg_claim SET state = 'DONE' WHERE key = $1";

/// txn §1: the ONE trade lock statement, `$1` = the lock set.
pub const TRADE_LOCK: &str = "SELECT id FROM trade WHERE id = ANY($1) ORDER BY id FOR UPDATE";
/// txn §1: the ONE net lock statement, `$1` = the live nets.
pub const NET_LOCK: &str = "SELECT id FROM delivery_net WHERE id = ANY($1) ORDER BY id FOR UPDATE";

// txn §3 steps 1-3: unlocked candidate reads, before and after the trade lock.
pub const CAND_READ: &str = "SELECT t.id FROM trade t WHERE t.id = ANY($1) AND t.side = 'sell' AND NOT EXISTS (SELECT 1 FROM delivery_net_trade dnt JOIN delivery_net n ON n.id = dnt.net_id WHERE dnt.trade_id = t.id AND n.status IN ('AWAIT_PICK', 'CARRIED'))";
pub const LIVE_NETS_READ: &str = "SELECT n.id FROM delivery_net_trade dnt JOIN delivery_net n ON n.id = dnt.net_id WHERE dnt.trade_id = ANY($1) AND n.status IN ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX')";
pub const NET_KEY_READ: &str = "SELECT id FROM delivery_net WHERE do_id = $1 AND party_id = $2 AND side = 'sell' AND commodity_id = $3";

// txn §3 step 4.
pub const RECEIPT_INSERT: &str = "INSERT INTO receipt (do_id, party_id) VALUES ($1, $2)";
pub const BAR_INSERT: &str = "INSERT INTO bar (receipt_id, weight) VALUES ($1, $2)";
pub const ALLOCATION_INSERT: &str =
    "INSERT INTO allocation (trade_id, bar_id, do_id, state) VALUES ($1, $2, $3, 'RELEASED')";

// txn §3 step 5 credit.
pub const CREDIT_INSERT: &str = "INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ($1, $2, $3, $4) ON CONFLICT (net_id, trade_id, receipt_id) DO NOTHING";
pub const NET_FULFIL: &str = "UPDATE delivery_net SET status = 'FULFILLED' WHERE id = $1 AND status IN ('AWAIT_PICK', 'CARRIED')";

// txn §3 step 6 new nets, no ON CONFLICT on the net.
pub const NET_INSERT: &str = "INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES ($1, $2, 'sell', $3, $4, $5, $6, $7)";
pub const MEMBER_INSERT: &str = "INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES ($1, $2, $3, $4, $5, $6)";
pub const LINK_INSERT: &str = "INSERT INTO delivery_net_invoice (net_id, invoice_chain_root_id) VALUES ($1, $2) ON CONFLICT (net_id) DO NOTHING";
pub const LINK_READ: &str =
    "SELECT invoice_chain_root_id FROM delivery_net_invoice WHERE net_id = $1";

// txn §3 step 7 FR-55 (v053) for trades outside this txn's new nets.
pub const EXCESS_INSERT: &str = "INSERT INTO excess_entry (trade_id, qty) VALUES ($1, $2)";
pub const DOC_LOCK: &str = "SELECT id FROM doc WHERE id = $1 FOR UPDATE";
pub const DOC_VERSION_READ: &str = "SELECT id FROM doc_version WHERE doc_id = $1 AND is_current";
pub const INVOICE_LOCK_CURRENT: &str = "SELECT id, invoice_no, issuer_id, issued_at FROM invoice WHERE chain_root_id = $1 AND is_current FOR UPDATE";
pub const INVOICE_LINE_INSERT: &str =
    "INSERT INTO invoice_line (invoice_id, net_id, amount_p) VALUES ($1, $2, $3)";

// Step 8 series and the issued-invoice note (txn2 §1 B3-B5, §5 step 5-6).
pub const SERIES_LOCK: &str = "SELECT id FROM series WHERE issuer_id = $1 AND kind = $2 FOR UPDATE";
pub const SERIES_BUMP: &str = "UPDATE series SET next_no = next_no + 1 WHERE id = $1";
pub const NOTE_INSERT: &str = "INSERT INTO note (kind, net_kind, net_id, linked_inv_no, amount_p, status) VALUES ($1, $2, $3, $4, $5, 'ISSUED')";
pub const NOTE_NUMBER_INSERT: &str = "INSERT INTO note_number (note_id, no) VALUES ($1, $2)";

// Step 9 asks.
pub const NET_ASK_INSERT: &str = "INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ($1, $2, $3, jsonb_build_object('net_id', $4::bigint), 'OPEN') ON CONFLICT ((payload->>'net_id')) WHERE kind IN ('carry_settle', 'net_fix') AND state = 'OPEN' DO NOTHING";
pub const NET_ASK_EXPIRE: &str = "UPDATE ask SET state = 'EXPIRED' WHERE kind = 'carry_settle' AND payload->>'net_id' = $1::text AND state = 'OPEN'";
pub const FIX_ASK_ANSWER: &str = "UPDATE ask SET answer = $2, state = 'ANSWERED' WHERE id = $1 AND kind = 'net_fix' AND payload->>'net_id' = $3::text AND state = 'OPEN' AND answer IS NULL";
pub const FIX_ASK_STORE: &str = "UPDATE ask SET answer = $2 WHERE id = $1 AND kind = 'net_fix' AND payload->>'net_id' = $3::text AND state = 'OPEN' AND answer IS NULL";
pub const FIX_ASK_CLOSE: &str = "UPDATE ask SET state = 'ANSWERED' WHERE id = $1 AND kind = 'net_fix' AND payload->>'net_id' = $2::text AND state = 'OPEN'";
pub const PICK_ASK_CLOSE: &str = "UPDATE ask SET state = 'ANSWERED' WHERE id = $1 AND kind = 'carry_settle' AND payload->>'net_id' = $2::text AND state = 'OPEN'";

// Steps 10-12 outbox and head CTE (the event INSERT takes the ledger_head slot).
pub const OUTBOX_INSERT: &str = "INSERT INTO outbox (kind, payload) VALUES ($1, $2)";
pub const LEDGER_HEAD: &str = "SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE";
pub const EVENT_INSERT: &str = "INSERT INTO event (seq, action, after) VALUES ($1, $2, $3)";

// txn2 §2-§5 net CASes and reads.
pub const NET_CAS_EXTRA_BILLED: &str = "UPDATE delivery_net SET status = 'EXTRA_BILLED', fix_mcx_p = $2, fix_prem_p = $3, fix_rate_p = $4 WHERE id = $1 AND status = 'AWAIT_FIX'";
pub const NET_CAS_CARRIED: &str =
    "UPDATE delivery_net SET status = 'CARRIED' WHERE id = $1 AND status = 'AWAIT_PICK'";
pub const NET_CAS_PRICE_DIFF: &str = "UPDATE delivery_net SET status = 'PRICE_DIFF_AWAIT_FIX' WHERE id = $1 AND status = 'AWAIT_PICK'";
pub const NET_CAS_SETTLED: &str = "UPDATE delivery_net SET status = 'SETTLED', fix_mcx_p = $2, fix_prem_p = $3, fix_rate_p = $4 WHERE id = $1 AND status = 'PRICE_DIFF_AWAIT_FIX'";
pub const P_REM_READ: &str = "SELECT (-n.net_e4 - COALESCE((SELECT SUM(credit_e4) FROM delivery_net_credit WHERE net_id = n.id), 0))::bigint AS p_rem FROM delivery_net n WHERE n.id = $1";
pub const RATE_READ: &str = "SELECT rate_p FROM trade WHERE id = ANY($1)";
/// txn2 §5 step 4, the N1 stamp on rows the members lock already holds.
pub const N1_STAMP: &str = "UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = (dnt.resid_e4 - COALESCE(cr.c, 0))::bigint, version = version + 1 FROM delivery_net_trade dnt LEFT JOIN (SELECT trade_id, SUM(credit_e4)::bigint c FROM delivery_net_credit WHERE net_id = $1 GROUP BY trade_id) cr ON cr.trade_id = dnt.trade_id WHERE dnt.net_id = $1 AND trade.id = dnt.trade_id AND dnt.resid_e4 - COALESCE(cr.c, 0) > 0 AND trade.closed_short_at IS NULL";

pub const ROLLBACK: &str = "ROLLBACK";

const DELIVER: &[&str] = &[RECEIPT_INSERT, BAR_INSERT, ALLOCATION_INSERT];
const CREDIT: &[&str] = &[NET_LOCK, CREDIT_INSERT, NET_FULFIL];
const NEW_NET: &[&str] = &[NET_INSERT, MEMBER_INSERT, MEMBER_INSERT];
const FR55: &[&str] = &[
    EXCESS_INSERT,
    DOC_LOCK,
    DOC_VERSION_READ,
    INVOICE_LOCK_CURRENT,
    INVOICE_LINE_INSERT,
];
const SERIES: &[&str] = &[SERIES_LOCK, SERIES_BUMP];
const HEAD: &[&str] = &[LEDGER_HEAD, EVENT_INSERT];
const DONE_HEAD: &[&str] = &[CLAIM_DONE, LEDGER_HEAD, EVENT_INSERT];
/// txn2 §1 B1-B2.
const BILL_LOCKS: &[&str] = &[DOC_LOCK, DOC_VERSION_READ, INVOICE_LOCK_CURRENT];
/// txn2 §1 issued: B3 series, B4 note, B5 note_number.
const DN_NOTE: &[&str] = &[SERIES_LOCK, SERIES_BUMP, NOTE_INSERT, NOTE_NUMBER_INSERT];

/// txn §3 handover: early return under trade X, credit only (FU net expires its ask), new net with
/// and without a link, and the 23505 -> 2033 whole-txn rollback.
pub fn handover() -> TxnPlan {
    TxnPlan {
        name: "handover",
        prefix: vec![
            CLAIM_LOCK,
            CAND_READ,
            LIVE_NETS_READ,
            TRADE_LOCK,
            CAND_READ,
            LIVE_NETS_READ,
            NET_KEY_READ,
        ],
        arms: vec![
            arm("early_return", &[&[ROLLBACK]]),
            arm(
                "credit_only",
                &[DELIVER, CREDIT, FR55, SERIES, &[NET_ASK_EXPIRE]],
            ),
            arm(
                "new_net_linked",
                &[
                    DELIVER,
                    NEW_NET,
                    &[LINK_INSERT],
                    FR55,
                    SERIES,
                    &[NET_ASK_INSERT],
                ],
            ),
            arm(
                "new_net_unlinked",
                &[DELIVER, NEW_NET, SERIES, &[NET_ASK_INSERT]],
            ),
            arm("unique_2033", &[DELIVER, &[NET_INSERT, ROLLBACK]]),
            arm(
                "ask_conflict_500",
                &[DELIVER, NEW_NET, SERIES, &[NET_ASK_INSERT, ROLLBACK]],
            ),
        ],
        suffix: vec![OUTBOX_INSERT, CLAIM_DONE, LEDGER_HEAD, EVENT_INSERT],
    }
}

/// txn §3 with both: credit an older live net, then a new net for other trades.
pub fn mixed_credit_new_net() -> TxnPlan {
    TxnPlan {
        name: "mixed_credit_new_net",
        prefix: vec![CLAIM_LOCK, CAND_READ, TRADE_LOCK, CAND_READ],
        arms: vec![arm(
            "credit_then_new_net",
            &[
                DELIVER,
                CREDIT,
                NEW_NET,
                &[LINK_INSERT],
                FR55,
                SERIES,
                &[NET_ASK_EXPIRE, NET_ASK_INSERT],
            ],
        )],
        suffix: vec![OUTBOX_INSERT, CLAIM_DONE, LEDGER_HEAD, EVENT_INSERT],
    }
}

/// txn §3 step 5 over several trades and nets: one lock statement each, one credit row per
/// (net, trade).
pub fn multi_trade_credit() -> TxnPlan {
    TxnPlan {
        name: "multi_trade_credit",
        prefix: vec![CLAIM_LOCK, LIVE_NETS_READ, TRADE_LOCK, LIVE_NETS_READ],
        arms: vec![arm(
            "credit_three_members",
            &[
                &[
                    RECEIPT_INSERT,
                    BAR_INSERT,
                    BAR_INSERT,
                    ALLOCATION_INSERT,
                    ALLOCATION_INSERT,
                ],
                &[
                    NET_LOCK,
                    CREDIT_INSERT,
                    CREDIT_INSERT,
                    CREDIT_INSERT,
                    NET_FULFIL,
                    NET_FULFIL,
                ],
                &[NET_ASK_EXPIRE],
            ],
        )],
        suffix: vec![OUTBOX_INSERT, CLAIM_DONE, LEDGER_HEAD, EVENT_INSERT],
    }
}

/// M4: the trade lock of a delivery whose trade set is given in any order. The set is bound as one
/// array and the statement orders by id, so the statement and the lock order never depend on it.
pub fn lower_trade_lock(set: &[i64]) -> (&'static str, Vec<i64>) {
    let mut ids = set.to_vec();
    ids.sort_unstable();
    ids.dedup();
    (TRADE_LOCK, ids)
}

/// A credit delivery over `set` (M4 case).
pub fn delivery_over(name: &'static str, set: &[i64]) -> (TxnPlan, Vec<i64>) {
    let (lock, ids) = lower_trade_lock(set);
    let plan = TxnPlan {
        name,
        prefix: vec![CLAIM_LOCK, LIVE_NETS_READ, lock, LIVE_NETS_READ],
        arms: vec![arm("credit", &[DELIVER, CREDIT])],
        suffix: vec![OUTBOX_INSERT, CLAIM_DONE, LEDGER_HEAD, EVENT_INSERT],
    };
    (plan, ids)
}

/// txn2 §2 fix reply with bill path B (§1): link present on an unissued or issued invoice, the
/// R-3 supersede re-run that still finds 0 rows, no link, and any other status.
pub fn fix() -> TxnPlan {
    TxnPlan {
        name: "fix",
        prefix: vec![CLAIM_LOCK, TRADE_LOCK, NET_LOCK, LINK_READ],
        arms: vec![
            arm(
                "link_unissued",
                &[
                    &[NET_CAS_EXTRA_BILLED],
                    BILL_LOCKS,
                    &[INVOICE_LINE_INSERT, FIX_ASK_ANSWER],
                    DONE_HEAD,
                ],
            ),
            arm(
                "link_issued",
                &[
                    &[NET_CAS_EXTRA_BILLED],
                    BILL_LOCKS,
                    DN_NOTE,
                    &[FIX_ASK_ANSWER],
                    DONE_HEAD,
                ],
            ),
            arm(
                "link_supersede_503",
                &[
                    &[NET_CAS_EXTRA_BILLED],
                    BILL_LOCKS,
                    &[INVOICE_LOCK_CURRENT, ROLLBACK],
                ],
            ),
            arm("no_link", &[&[FIX_ASK_STORE, CLAIM_DONE]]),
            arm("other_status_2030", &[&[ROLLBACK]]),
        ],
        suffix: vec![],
    }
}

/// txn2 §3 link wake: link only, idempotent re-link, other root, and the wake that bills (unissued
/// and issued) or loses the net CAS.
pub fn link_wake() -> TxnPlan {
    TxnPlan {
        name: "link_wake",
        prefix: vec![TRADE_LOCK, NET_LOCK, LINK_INSERT],
        arms: vec![
            arm("link_only", &[]),
            arm("same_root", &[&[LINK_READ]]),
            arm("other_root_500", &[&[LINK_READ, ROLLBACK]]),
            arm(
                "wake_unissued",
                &[
                    &[NET_CAS_EXTRA_BILLED],
                    BILL_LOCKS,
                    &[INVOICE_LINE_INSERT, FIX_ASK_CLOSE],
                    HEAD,
                ],
            ),
            arm(
                "wake_issued",
                &[
                    &[NET_CAS_EXTRA_BILLED],
                    BILL_LOCKS,
                    DN_NOTE,
                    &[FIX_ASK_CLOSE],
                    HEAD,
                ],
            ),
            arm("wake_cas_lost", &[&[NET_CAS_EXTRA_BILLED]]),
        ],
        suffix: vec![],
    }
}

/// txn2 §4 pick on a `carry_settle` ask: carry, or price diff with its new `net_fix` ask.
pub fn pick() -> TxnPlan {
    TxnPlan {
        name: "pick",
        prefix: vec![CLAIM_LOCK, TRADE_LOCK],
        arms: vec![
            arm(
                "carry",
                &[&[NET_CAS_CARRIED, P_REM_READ, PICK_ASK_CLOSE], DONE_HEAD],
            ),
            arm(
                "price_diff",
                &[
                    &[RATE_READ, NET_CAS_PRICE_DIFF, P_REM_READ],
                    SERIES,
                    &[PICK_ASK_CLOSE, NET_ASK_INSERT, CLAIM_DONE],
                ],
            ),
            arm("price_diff_rate_2031", &[&[RATE_READ, ROLLBACK]]),
            arm(
                "price_diff_ask_500",
                &[
                    &[RATE_READ, NET_CAS_PRICE_DIFF, P_REM_READ],
                    SERIES,
                    &[PICK_ASK_CLOSE, NET_ASK_INSERT, ROLLBACK],
                ],
            ),
        ],
        suffix: vec![],
    }
}

/// txn2 §5 settle at PD: the net CAS gates the N1 stamp (`UPDATE trade` on held rows), then the
/// NET_SHORT note when the amount is not 0.
pub fn settle() -> TxnPlan {
    TxnPlan {
        name: "settle",
        prefix: vec![CLAIM_LOCK, TRADE_LOCK, NET_CAS_SETTLED, P_REM_READ],
        arms: vec![
            arm(
                "note",
                &[
                    &[RATE_READ, N1_STAMP],
                    SERIES,
                    &[NOTE_INSERT, NOTE_NUMBER_INSERT, FIX_ASK_CLOSE],
                    DONE_HEAD,
                ],
            ),
            arm(
                "zero_amount",
                &[&[RATE_READ, N1_STAMP, FIX_ASK_CLOSE], DONE_HEAD],
            ),
            arm("p_rem_500", &[&[ROLLBACK]]),
            arm("rate_2031", &[&[RATE_READ, ROLLBACK]]),
        ],
        suffix: vec![],
    }
}

/// R-3 pass: a link INSERT with no trade lock takes only the FK KEY SHARE.
pub fn r3_pass() -> TxnPlan {
    TxnPlan {
        name: "r3_pass",
        prefix: vec![LINK_INSERT, LINK_READ],
        arms: vec![arm("link", &[])],
        suffix: vec![LEDGER_HEAD, EVENT_INSERT],
    }
}

/// Every passing plan.
pub fn passing() -> Vec<TxnPlan> {
    vec![
        handover(),
        mixed_credit_new_net(),
        multi_trade_credit(),
        delivery_over("delivery_a", &[7, 3, 5]).0,
        delivery_over("delivery_b", &[3, 5, 7]).0,
        fix(),
        link_wake(),
        pick(),
        settle(),
        r3_pass(),
    ]
}

/// A one-arm plan over `steps`.
pub fn bad(name: &'static str, steps: &[&'static str]) -> TxnPlan {
    TxnPlan {
        name,
        prefix: vec![],
        arms: vec![arm("only", &[steps])],
        suffix: vec![],
    }
}
