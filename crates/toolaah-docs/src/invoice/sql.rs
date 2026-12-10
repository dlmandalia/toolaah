//! Every statement the invoice txns run (09-delta-v048-txn.md §1-§3, §6; tables in
//! 09-delta-v048-data.md §1, contracts/sql/0206_invoice.sql). The DB adapter runs them as
//! `&'static str` through `toolaah_ports::Tx`; [`super::PLANS`] orders them for the lock lint.
//!
//! The `ADJUST_*` and `NOTE_*` statements belong to the toolaah-notes `invoice_adjust` step, which
//! confirm calls through [`super::InvoiceAdjust`]. They are copied here, byte for byte, so the
//! confirm plan lists the whole txn; toolaah-notes tests check the copies match.

/// Unlocked read of `id, booking_id, invoice_no` for the ids in `$1` (no lock, no slot).
pub const INVOICE_READ: &str =
    "SELECT id, booking_id, invoice_no FROM invoice WHERE id = ANY($1) ORDER BY id";

/// Linked booking rows, shared (F8 `trade`; txn.md §1-§3).
pub const TRADE_SHARE: &str = "SELECT id FROM trade WHERE id = ANY($1) ORDER BY id FOR SHARE";

/// Ingest (txn.md §1): a RECEIVED row, `is_current = false`, `version = 1`.
pub const INVOICE_INSERT: &str = "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, booking_id, do_id, document_date, payload, version) VALUES ($1, $2, $3, 'RECEIVED', false, $4, $5, $6, $7, $8::jsonb, 1) RETURNING id";

/// Ingest (CR-082): the payload's `bars` `[{bar_no, weight}]` (weight at 1e-4) into `invoice_bar`,
/// one multi-row INSERT in the invoice INSERT txn. `$1` the new invoice id, `$2` the payload. The
/// weight is cast in SQL; a missing `bar_no` or a non-integer weight fails the statement. No `bars`
/// key or an empty array inserts nothing. The 0221 guard caps an invoice at 128 bars.
pub const INVOICE_BAR_INSERT: &str = "INSERT INTO invoice_bar (invoice_id, bar_no, weight_e4) SELECT $1, b->>'bar_no', (b->>'weight')::bigint FROM jsonb_array_elements(COALESCE($2::jsonb -> 'bars', '[]'::jsonb)) AS b";

/// The ledger head lock that every txn ends with; the adapter appends the events after it.
pub const LEDGER_HEAD: &str = "SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE";

/// First-CURRENT (txn.md §2): the one RECEIVED row, exclusive.
pub const INVOICE_LOCK_RECEIVED: &str = "SELECT id, status, version, invoice_no, booking_id, chain_root_id, supersedes_id, payload, do_id FROM invoice WHERE id = $1 AND status = 'RECEIVED' FOR UPDATE";

/// First-CURRENT savepoint (txn.md §2).
pub const SAVEPOINT_FIRST_CURRENT: &str = "SAVEPOINT first_current";

/// First-CURRENT CAS (txn.md §2), the R-6 issue statement (12-delta-v061-guards.md §1): one
/// UPDATE that also stamps `issued_at` once, NULL -> `clock_timestamp()`. `$1` id, `$2` expected
/// version. An already-issued row hits 0 rows.
pub const INVOICE_FIRST_CURRENT_CAS: &str = "UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, issued_at = clock_timestamp(), version = version + 1 WHERE id = $1 AND status = 'RECEIVED' AND version = $2 AND issued_at IS NULL";

/// First-CURRENT loser (txn.md §2): back to the savepoint; the invoice row lock is kept.
pub const ROLLBACK_FIRST_CURRENT: &str = "ROLLBACK TO SAVEPOINT first_current";

/// LKS group notice (FR-156 prompt, supersede notice); never to the supplier (api.md §1).
pub const OUTBOX_NOTIFY_LKS: &str =
    "INSERT INTO outbox (kind, dest_class, payload) VALUES ('wa_reply', 'lks_group', $1::jsonb)";

/// WA confirm fence (txn.md §3): the live claim, exclusive. No row means no live claim (2025).
pub const MSG_CLAIM_LOCK: &str = "SELECT attempt_id FROM msg_claim WHERE key = $1 AND state = 'IN_PROGRESS' AND lease_until > clock_timestamp() FOR UPDATE";

/// Confirm (txn.md §3): both invoice rows in one statement, `ORDER BY id`.
pub const INVOICE_LOCK_PAIR: &str = "SELECT id, status, version, invoice_no, booking_id, chain_root_id, supersedes_id, payload, do_id FROM invoice WHERE id IN ($1, $2) ORDER BY id FOR UPDATE";

/// Confirm (txn.md §3, R2-3): the FR-156 token row, shared.
pub const BIND_PROMPT_SHARE: &str =
    "SELECT old_invoice_id, new_invoice_id FROM invoice_bind_prompt WHERE token = $1 FOR SHARE";

/// Confirm (CR-104, ADR-031 §2 option A): the `rev` of the ISSUED `do_number` on the current
/// version of DO `$1` (same join as toolaah-do `current_do`); no row when there is none. Unlocked:
/// `doc` and `doc_version` come before `invoice` in F8, so it cannot lock after the pair lock, and a
/// revision only ever goes up, so a stale read can only give a 2019 that clears on retry. It can
/// never let through a replacement that should be blocked.
pub const DO_CURRENT_REV: &str = "SELECT dn.rev FROM doc d JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver JOIN do_number dn ON dn.doc_version_id = dv.id AND dn.state = 'ISSUED' WHERE d.id = $1 AND d.kind = 'DO'";

/// Confirm CAS 1 (txn.md §3): old CURRENT -> SUPERSEDED. `$1` old, `$2` new, `$3` expected version.
pub const INVOICE_SUPERSEDE_OLD_CAS: &str = "UPDATE invoice SET status = 'SUPERSEDED', is_current = false, superseded_by_id = $2, version = version + 1 WHERE id = $1 AND status = 'CURRENT' AND version = $3";

/// Confirm CAS 2 (txn.md §3): new RECEIVED -> CURRENT, the R-6 issue statement
/// (12-delta-v061-guards.md §1): it also stamps `issued_at` once, NULL -> `clock_timestamp()`.
/// `$1` new, `$2` old, `$3` the old row's `chain_root_id`, `$4` expected version. An
/// already-issued row hits 0 rows. CR-082: the new row inherits the old row's `do_id` here, in its
/// single issue UPDATE after CAS 1 marked the old row SUPERSEDED, so no later UPDATE touches an
/// issued row for the link.
pub const INVOICE_CURRENT_NEW_CAS: &str = "UPDATE invoice SET status = 'CURRENT', is_current = true, supersedes_id = $2, chain_root_id = $3, do_id = COALESCE((SELECT do_id FROM invoice WHERE id = $2), do_id), issued_at = clock_timestamp(), version = version + 1 WHERE id = $1 AND status = 'RECEIVED' AND version = $4 AND issued_at IS NULL";

/// Confirm (txn.md §3): settlements of the linked bookings, shared.
pub const SETTLEMENT_SHARE: &str =
    "SELECT id FROM settlement WHERE trade_id = ANY($1) ORDER BY id FOR SHARE";

/// Adjust step (toolaah-notes): unlocked read of the pair's `invoice_adjust` row (NFR-17 replay).
pub const ADJUST_READ: &str =
    "SELECT id, delta_paise FROM invoice_adjust WHERE old_invoice_id = $1 AND new_invoice_id = $2";

/// Adjust step (toolaah-notes): the ISSUED DNs whose stored invoice ref is the old invoice.
pub const NOTE_LOCK_BY_REF: &str = "SELECT id FROM note WHERE kind = 'DN' AND status = 'ISSUED' AND invoice_id = $1 ORDER BY id FOR UPDATE";

/// Adjust step (toolaah-notes): ISSUED -> ADJUSTED, pointer set once (T5).
pub const NOTE_ADJUST: &str = "UPDATE note SET status = 'ADJUSTED', adjusted_in_invoice_id = $1, version = version + 1, updated_at = now() WHERE id = ANY($2) AND status = 'ISSUED' AND adjusted_in_invoice_id IS NULL";

/// Adjust step (toolaah-notes): one append-only row per pair (T4, `UNIQUE(old, new)`).
pub const ADJUST_INSERT: &str = "INSERT INTO invoice_adjust (old_invoice_id, new_invoice_id, delta_paise, actor, at) VALUES ($1, $2, $3, $4, now()) ON CONFLICT (old_invoice_id, new_invoice_id) DO NOTHING RETURNING id";

/// Confirm (txn.md §3, R2-2): the sheet-mirror row when the sheet was already posted;
/// `idem_key` is `"<old>:<new>"`.
pub const OUTBOX_SHEET_MIRROR: &str = "INSERT INTO outbox (kind, idem_key, payload) VALUES ('invoice_sheet_mirror', $1, $2::jsonb) ON CONFLICT (idem_key) WHERE kind = 'invoice_sheet_mirror' DO NOTHING";

/// FR-156 prompt (txn.md §6): the new RECEIVED row, shared; no CAS.
pub const INVOICE_SHARE_RECEIVED: &str = "SELECT id, status, version, invoice_no, booking_id, chain_root_id, supersedes_id, payload, do_id FROM invoice WHERE id = $1 AND status = 'RECEIVED' FOR SHARE";

/// FR-156 prompt (txn.md §6): the token row; a conflict returns no row.
pub const BIND_PROMPT_INSERT: &str = "INSERT INTO invoice_bind_prompt (token, old_invoice_id, new_invoice_id, at) VALUES ($1, $2, $3, now()) ON CONFLICT (old_invoice_id, new_invoice_id) DO NOTHING RETURNING token";

/// FR-156 prompt repeat: the pair's existing token (unlocked read, NFR-17).
pub const BIND_PROMPT_READ_TOKEN: &str =
    "SELECT token FROM invoice_bind_prompt WHERE old_invoice_id = $1 AND new_invoice_id = $2";

/// Net bill path B2 (12-delta-v061-txn2.md §1): the CURRENT row of the chain, exclusive, before
/// the net line INSERT (R-6 iii).
pub const INVOICE_LOCK_CURRENT_BY_ROOT: &str = "SELECT id, invoice_no, issuer_id, issued_at FROM invoice WHERE chain_root_id = $1 AND is_current FOR UPDATE";

/// One invoice line, per trade (`trade_id`) or per net (`net_id`); exactly one is set (0215
/// `num_nonnulls`). Written at the `invoice` slot; `ux_inv_line_net` allows one line per net.
pub const INVOICE_LINE_INSERT: &str = "INSERT INTO invoice_line (invoice_id, trade_id, net_id, rate_paise, amount_p) VALUES ($1, $2, $3, $4, $5) RETURNING id";

/// Startup check (data.md §4): `(tgname, tgenabled)` of the named triggers.
pub const TRIGGERS: &str = "SELECT tgname::text, tgenabled::text FROM pg_trigger WHERE NOT tgisinternal AND tgname = ANY($1)";
