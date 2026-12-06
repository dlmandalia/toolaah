//! Every statement of the fix reply and the pick, in step order (12-delta-v061-txn2.md §2, §4;
//! sql/0214-0215). `Tx::fetch_i64` reads column 0 of the first row as `bigint`, so each read
//! returns one value (`int` columns are cast), sets are walked with `> $2 ORDER BY .. LIMIT 1`
//! cursors and id sets are bound as one `$1::text::bigint[]` literal (`Param` has no array type).
//! Net ids compared with `payload->>'net_id'` are bound as text.

/// Both txns: `lock_timeout` 1 s for every statement of the txn (budgets §1: a lock timeout is
/// 3004; local to the txn).
pub const LOCK_TIMEOUT_SQL: &str = crate::delivery_net::LOCK_TIMEOUT_SQL;

/// Step 0 (WA): the `msg_claim` fence on `$1` (the claim key), with `attempt_id::bigint`.
pub const MSG_CLAIM_FENCE_SQL: &str = crate::delivery_net::MSG_CLAIM_FENCE_SQL;

/// Step 1, plain read: the next member trade of net `$1` above trade id `$2`
/// (`delivery_net_trade` rows are immutable).
pub const MEMBER_NEXT_SQL: &str = crate::delivery_net::NET_MEMBER_NEXT_SQL;

/// Step 1 (txn §1): the ONE member lock statement, `$1` = the member ids as `{id,..}`. Run with
/// `Tx::execute` so every row is locked; the row count is the number of trades locked.
pub const TRADE_LOCK_SQL: &str =
    "SELECT id, version FROM trade WHERE id = ANY($1::text::bigint[]) ORDER BY id FOR UPDATE";

/// Step 1, under the member lock: the version of trade `$1`, for the event `version`.
pub const TRADE_VERSION_SQL: &str = "SELECT version::bigint FROM trade WHERE id = $1";

/// Fix step 2: locks net `$1` and reads its status as a code: 1 NET_ZERO, 2 AWAIT_FIX,
/// 3 EXTRA_BILLED, 4 AWAIT_PICK, 5 CARRIED, 6 PRICE_DIFF_AWAIT_FIX, 7 SETTLED, 8 FULFILLED.
pub const NET_LOCK_SQL: &str = "SELECT CASE status WHEN 'NET_ZERO' THEN 1 WHEN 'AWAIT_FIX' THEN 2 WHEN 'EXTRA_BILLED' THEN 3 WHEN 'AWAIT_PICK' THEN 4 WHEN 'CARRIED' THEN 5 WHEN 'PRICE_DIFF_AWAIT_FIX' THEN 6 WHEN 'SETTLED' THEN 7 WHEN 'FULFILLED' THEN 8 ELSE 0 END::bigint FROM delivery_net WHERE id = $1 FOR UPDATE";

/// Plain read of an immutable column (`trg_dn_transition`): `net_e4` of net `$1`.
pub const NET_E4_SQL: &str = crate::delivery_net::NET_E4_SQL;

/// Plain read of an immutable column: `petis` of net `$1`.
pub const NET_PETIS_SQL: &str = "SELECT petis::bigint FROM delivery_net WHERE id = $1";

/// Plain read of an immutable column: `w_e4` of net `$1`.
pub const NET_W_SQL: &str = "SELECT w_e4 FROM delivery_net WHERE id = $1";

/// Fix step 2, unlocked: the invoice chain root net `$1` is linked to, if any.
pub const NET_LINK_SQL: &str =
    "SELECT invoice_chain_root_id FROM delivery_net_invoice WHERE net_id = $1";

/// Fix step 2, plain read before any write: ask `$1` is the OPEN, unanswered `net_fix` ask of net
/// `$2` (text). No row is 2030 with 0 writes; the CAS below still decides.
pub const FIX_ASK_OPEN_READ_SQL: &str = "SELECT id FROM ask WHERE id = $1 AND kind = 'net_fix' AND payload->>'net_id' = $2 AND state = 'OPEN' AND answer IS NULL";

/// Fix step 3 (link present): net `$1` EF > EB with `$2` fix_mcx_p, `$3` fix_prem_p, `$4`
/// fix_rate_p. 0 rows is 2030.
pub const NET_EXTRA_BILLED_CAS_SQL: &str = "UPDATE delivery_net SET status = 'EXTRA_BILLED', fix_mcx_p = $2, fix_prem_p = $3, fix_rate_p = $4 WHERE id = $1 AND status = 'AWAIT_FIX'";

/// Fix step 5 (link present) and the settle hand-off (m4): ask `$1` answered with `$2` (the fix
/// JSON) by `$3`, pinned to kind `net_fix` and net `$4` (text). 0 rows is 2030.
pub const FIX_ASK_ANSWER_CAS_SQL: &str = "UPDATE ask SET answer = $2::jsonb, state = 'ANSWERED', answered_by = $3, version = version + 1, updated_at = now() WHERE id = $1 AND kind = 'net_fix' AND payload->>'net_id' = $4 AND state = 'OPEN' AND answer IS NULL";

/// Fix step 3 (no link, m4): stores `$2` (the fix JSON) by `$3` on ask `$1` of net `$4` (text);
/// the ask stays OPEN for the link wake (txn2 §3). 0 rows is 2030.
pub const FIX_ASK_STORE_SQL: &str = "UPDATE ask SET answer = $2::jsonb, answered_by = $3, version = version + 1, updated_at = now() WHERE id = $1 AND kind = 'net_fix' AND payload->>'net_id' = $4 AND state = 'OPEN' AND answer IS NULL";

/// One outbox row a seam returned, `$1` kind, `$2` payload JSON.
pub const SEAM_OUTBOX_SQL: &str = crate::carry_settle_ask::NOTE_OUTBOX_SQL;

/// Pick step 3: net `$1` SP > `$2` (`CARRIED` or `PRICE_DIFF_AWAIT_FIX`); the CAS takes the row
/// lock. 0 rows is 2030.
pub const PICK_NET_CAS_SQL: &str =
    "UPDATE delivery_net SET status = $2 WHERE id = $1 AND status = 'AWAIT_PICK'";

/// Pick step 3b, under the net CAS: `p_rem = -net_e4 - Σ credit_e4` of net `$1`.
pub const P_REM_SQL: &str = "SELECT (-n.net_e4 - COALESCE((SELECT SUM(credit_e4) FROM delivery_net_credit WHERE net_id = n.id), 0))::bigint FROM delivery_net n WHERE n.id = $1";

/// Pick step 4 (price diff): the U2.56 ASK series upsert for issuer `$1`.
pub const ASK_SERIES_UPSERT_SQL: &str = crate::carry_settle_ask::ASK_SERIES_UPSERT_SQL;

/// Pick step 4 (price diff): the ASK series lock for issuer `$1`, with `next_no::bigint`.
pub const ASK_SERIES_LOCK_SQL: &str = crate::delivery_net::ASK_SERIES_LOCK_SQL;

/// Pick step 4 (price diff): the U2.56 ASK series bump for issuer `$1`.
pub const ASK_SERIES_BUMP_SQL: &str = crate::carry_settle_ask::ASK_SERIES_BUMP_SQL;

/// Pick step 5 (m4): the net `carry_settle` ask `$1` answered with `$2` (the pick JSON) by `$3`,
/// pinned to kind `carry_settle` and net `$4` (text). 0 rows is 2030.
pub const PICK_ASK_ANSWER_CAS_SQL: &str = "UPDATE ask SET state = 'ANSWERED', answer = $2::jsonb, answered_by = $3, version = version + 1, updated_at = now() WHERE id = $1 AND kind = 'carry_settle' AND payload->>'net_id' = $4 AND state = 'OPEN'";

/// Pick step 6 (price diff): the OPEN `net_fix` ask, `$1` q_no, `$2` chat_jid, `$3` net id. 0 rows
/// (`ux_ask_open_net`) is 500 + alert (m3).
pub const NET_FIX_ASK_INSERT_SQL: &str = "INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ($1, 'net_fix', $2, jsonb_build_object('net_id', $3::bigint), 'OPEN') ON CONFLICT ((payload->>'net_id')) WHERE kind IN ('carry_settle', 'net_fix') AND state = 'OPEN' DO NOTHING";

/// Pick step 6 (price diff): the M22 `wa_reply` row for the new ask, `$1` chat_jid, `$2` q_no,
/// `$3` net id, `$4` p_rem e4. The text equals `toolaah_notify::net_ask::net_fix_ask_text(q_no,
/// p_rem, petis, base_unit, false)`; the qty is trimmed with `numeric`, never a float.
pub const NET_FIX_ASK_OUTBOX_SQL: &str = "INSERT INTO outbox (kind, payload) SELECT 'wa_reply', jsonb_build_object('chat_jid', $1::text, 'reply_to', NULL, 'text', $2::text || ' Net short ' || trim_scale($4::bigint / 10000.0)::text || ' ' || btrim(c.base_unit) || ', ' || n.petis::text || ' peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\".') FROM delivery_net n JOIN commodity c ON c.id = n.commodity_id WHERE n.id = $3";

/// Carry, unlocked (m6): the current invoice of the chain net `$1` is linked to, if any.
pub const CURRENT_INVOICE_SQL: &str = "SELECT i.id FROM delivery_net_invoice dni JOIN invoice i ON i.chain_root_id = dni.invoice_chain_root_id AND i.is_current WHERE dni.net_id = $1";

/// Carry, unlocked: the byte length of `invoice_no` of invoice `$1`.
pub const INVOICE_NO_LEN_SQL: &str =
    "SELECT octet_length(invoice_no)::bigint FROM invoice WHERE id = $1";

/// Carry, unlocked: one 8-byte big-endian chunk of `invoice_no` of invoice `$1` from byte `$2`
/// (1-based), zero-padded on the right.
pub const INVOICE_NO_CHUNK_SQL: &str = "SELECT ('x' || rpad(encode(substring(convert_to(invoice_no, 'UTF8') FROM $2::int FOR 8), 'hex'), 16, '0'))::bit(64)::bigint FROM invoice WHERE id = $1";
