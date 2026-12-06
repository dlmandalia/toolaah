//! Every statement of the delivery txn, in step order (12-delta-v061-txn.md §3; sql/0214-0216).
//! `Tx::fetch_i64` reads column 0 of the first row as `bigint`, so each read returns one value and
//! sets are walked with `> $2 ORDER BY .. LIMIT 1` cursors. Id sets are bound as one
//! `$1::text::bigint[]` literal (`Param` has no array type).

/// Step 0: `lock_timeout` 1 s for every statement of this txn (txn §3 header; local to the txn).
pub const LOCK_TIMEOUT_SQL: &str = "SELECT set_config('lock_timeout', '1000ms', true)";

/// Step 0: the `msg_claim` fence on `$1` (the claim key): the U2.56 statement with
/// `attempt_id::bigint` (`msg_claim.attempt_id` is `int` and `Tx::fetch_i64` decodes only `bigint`).
pub const MSG_CLAIM_FENCE_SQL: &str =
    "SELECT attempt_id::bigint FROM msg_claim WHERE key = $1 FOR UPDATE";

/// Steps 1-2, plain read: the trade of allocation `$1` (`allocation.trade_id` is never updated).
pub const ALLOC_TRADE_SQL: &str = "SELECT trade_id FROM allocation WHERE id = $1";

/// Steps 1-2, plain read: the bar weight of allocation `$1` (1e-4 base unit).
pub const ALLOC_WEIGHT_SQL: &str =
    "SELECT b.weight FROM allocation a JOIN bar b ON b.id = a.bar_id WHERE a.id = $1";

/// Steps 1-2, plain read: `package_qty` of allocation `$1`; no row for gold (0211, v057 r3).
pub const ALLOC_PACKAGE_QTY_SQL: &str =
    "SELECT package_qty FROM allocation WHERE id = $1 AND package_qty IS NOT NULL";

/// Steps 1-2, plain read: the party (`counterparty_id`) of trade `$1` when it is a live sell trade;
/// no row for buy or void (data §0 scope; `trg_dnt_member`).
pub const TRADE_SELL_PARTY_SQL: &str =
    "SELECT counterparty_id FROM trade WHERE id = $1 AND side = 'sell' AND NOT void";

/// Steps 1-2, plain read: `commodity_id` of trade `$1`.
pub const TRADE_COMMODITY_SQL: &str = "SELECT commodity_id FROM trade WHERE id = $1";

/// Steps 1-2, plain read: `qty` of trade `$1`.
pub const TRADE_QTY_SQL: &str = "SELECT qty FROM trade WHERE id = $1";

/// Steps 1-2, plain read: `delivered_qty` of trade `$1` before the step 4 release (0216 view;
/// unchanged from 0209).
pub const DELIVERED_SQL: &str = "SELECT delivered_qty FROM trade_delivery_v WHERE trade_id = $1";

/// Steps 1-2, plain read: the next live net (SP, CF, PD) of trade `$1` above net id `$2`.
pub const LIVE_NET_NEXT_SQL: &str = "SELECT n.id FROM delivery_net_trade dnt JOIN delivery_net n ON n.id = dnt.net_id WHERE dnt.trade_id = $1 AND n.status IN ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX') AND n.id > $2 ORDER BY n.id LIMIT 1";

/// Steps 1-2, plain read: 1 AWAIT_PICK, 2 CARRIED, 3 PRICE_DIFF_AWAIT_FIX, 0 any other status.
pub const NET_STATUS_SQL: &str = "SELECT CASE status WHEN 'AWAIT_PICK' THEN 1 WHEN 'CARRIED' THEN 2 WHEN 'PRICE_DIFF_AWAIT_FIX' THEN 3 ELSE 0 END::bigint FROM delivery_net WHERE id = $1";

/// Steps 1-2, plain read: the next member trade of net `$1` above trade id `$2`.
pub const NET_MEMBER_NEXT_SQL: &str = "SELECT trade_id FROM delivery_net_trade WHERE net_id = $1 AND trade_id > $2 ORDER BY trade_id LIMIT 1";

/// Step 2 (M4): the ONE trade lock statement of the txn, `$1` = `$lock_set` as `{id,..}`. Run with
/// `Tx::execute` so every row is locked; the row count is the number of trades locked.
pub const TRADE_LOCK_SQL: &str =
    "SELECT id FROM trade WHERE id = ANY($1::text::bigint[]) ORDER BY id FOR UPDATE";

/// Step 3, plain read under trade X (R-5 fast path): the net on (`$1` DO, `$2` party, sell, `$3`
/// commodity), if any.
pub const NET_KEY_EXISTS_SQL: &str = "SELECT id FROM delivery_net WHERE do_id = $1 AND party_id = $2 AND side = 'sell' AND commodity_id = $3";

/// Step 4: locks this handover's allocations, `$1` = ids as `{id,..}`, in one statement.
pub const ALLOC_LOCK_SQL: &str =
    "SELECT id FROM allocation WHERE id = ANY($1::text::bigint[]) ORDER BY id FOR UPDATE";

/// Step 4: the locked allocation's state as `handover` reads it; anything else is -1.
pub const ALLOC_STATE_SQL: &str = "\
SELECT CASE state
    WHEN 'PREVIEW' THEN 0
    WHEN 'COMMITTED' THEN 1
    WHEN 'BILLED' THEN 2
    WHEN 'RELEASED' THEN 3
    WHEN 'RECEIVED' THEN 4
    WHEN 'REVERSED' THEN 5
    ELSE -1
END::bigint
FROM allocation WHERE id = $1";

/// Step 4: the locked allocation's version.
pub const ALLOC_VERSION_SQL: &str = "SELECT version::bigint FROM allocation WHERE id = $1";

/// Step 4: the DO the allocation is already stamped with; no row when unstamped (0215, Q-2).
pub const ALLOC_DO_SQL: &str = "SELECT do_id FROM allocation WHERE id = $1 AND do_id IS NOT NULL";

/// Step 4: releases allocation `$1` on handover date `$2`, stamps DO `$3`, at version `$4`. 0 rows
/// means the version moved (or another DO stamped it in between).
pub const RELEASE_SQL: &str = "UPDATE allocation SET state = 'RELEASED', delivery_date = $2::date, do_id = $3, version = version + 1, updated_at = now() WHERE id = $1 AND version = $4 AND (do_id IS NULL OR do_id = $3)";

/// Step 5 (M4): the ONE net lock statement, `$1` = `$nets` as `{id,..}`; run with `Tx::execute`.
pub const NET_LOCK_SQL: &str =
    "SELECT id FROM delivery_net WHERE id = ANY($1::text::bigint[]) ORDER BY id FOR UPDATE";

/// Step 5, under the net lock: `net_e4` of net `$1`.
pub const NET_E4_SQL: &str = "SELECT net_e4 FROM delivery_net WHERE id = $1";

/// Step 5, under the net lock: the credit already on net `$1`.
pub const NET_CREDITED_SQL: &str =
    "SELECT COALESCE(SUM(credit_e4), 0)::bigint FROM delivery_net_credit WHERE net_id = $1";

/// Step 5: credit `$4` on member (`$1` net, `$2` trade) for delivery `$3` (the DO id; R-4 PK).
pub const CREDIT_INSERT_SQL: &str = "INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ($1, $2, $3, $4) ON CONFLICT (net_id, trade_id, receipt_id) DO NOTHING";

/// Step 5: `p_rem` reached 0, net `$1` SP/CF > FULFILLED.
pub const NET_FULFIL_SQL: &str = "UPDATE delivery_net SET status = 'FULFILLED' WHERE id = $1 AND status IN ('AWAIT_PICK', 'CARRIED')";

/// Step 6: one new net, `$1` DO, `$2` party, `$3` commodity, `$4` net_e4, `$5` petis, `$6` w_e4,
/// `$7` status by sign. Deliberately no conflict clause: a second net on the key is 23505 on
/// `delivery_net_do_party_side_commodity_key`, which is 2033 and drops the whole txn.
pub const NET_INSERT_SQL: &str = "INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES ($1, $2, 'sell', $3, $4, $5::int, $6, $7) RETURNING id";

/// Step 6: one member, `$1` net, `$2` trade, `$3` petis, `$4` w_e4, `$5` d_e4, `$6` resid_e4.
pub const MEMBER_INSERT_SQL: &str = "INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES ($1, $2, $3::int, $4, $5, $6)";

/// Step 6, plain read: the chain root of the current invoice of (`$1` party, `$2` DO), if any.
pub const INVOICE_ROOT_SQL: &str = "SELECT chain_root_id FROM invoice WHERE party_id = $1 AND do_id = $2 AND is_current AND chain_root_id IS NOT NULL";

/// Step 6 (M7): links net `$1` to chain root `$2` once.
pub const NET_INVOICE_INSERT_SQL: &str = "INSERT INTO delivery_net_invoice (net_id, invoice_chain_root_id) VALUES ($1, $2) ON CONFLICT (net_id) DO NOTHING";

/// Step 8: the U2.56 ASK series upsert for issuer `$1`.
pub const ASK_SERIES_UPSERT_SQL: &str = crate::carry_settle_ask::ASK_SERIES_UPSERT_SQL;

/// Step 8: the U2.56 ASK series lock with `next_no::bigint` (`series.next_no` is `int` and
/// `Tx::fetch_i64` decodes only `bigint`; same text as `pg::ASK_SERIES_LOCK_BIGINT_SQL`, which is
/// behind the `postgres` feature).
pub const ASK_SERIES_LOCK_SQL: &str = "SELECT next_no::bigint FROM series WHERE issuer_id = $1 AND kind = 'ASK' AND fy = to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY') FOR UPDATE";

/// Step 8: the U2.56 ASK series bump for issuer `$1`, once per new ask.
pub const ASK_SERIES_BUMP_SQL: &str = crate::carry_settle_ask::ASK_SERIES_BUMP_SQL;

/// Step 9: the OPEN net ask, `$1` q_no, `$2` kind (`net_fix` / `carry_settle`), `$3` chat_jid, `$4`
/// net id; payload holds `net_id` only. 0 rows when the net already has its OPEN ask
/// (`ux_ask_open_net`).
pub const NET_ASK_INSERT_SQL: &str = "INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ($1, $2, $3, jsonb_build_object('net_id', $4::bigint), 'OPEN') ON CONFLICT ((payload->>'net_id')) WHERE kind IN ('carry_settle', 'net_fix') AND state = 'OPEN' DO NOTHING";

/// Step 9 (m11c): the only expiry writer here, for a net moved SP > FULFILLED at step 5; `$1` is
/// the net id as text.
pub const NET_ASK_EXPIRE_SQL: &str = "UPDATE ask SET state='EXPIRED', version = version + 1, updated_at = now() WHERE kind='carry_settle' AND payload->>'net_id'=$1::text AND state='OPEN'";
