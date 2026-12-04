#!/usr/bin/env bash
# U2.54 check: applies every contracts/sql migration in order to a throwaway PostgreSQL 16 database,
# loads the PRD v0.56 pending-delivery fixture and checks migration 0209 (trade_delivery_v, m4 CHECK,
# immutability and 2028 triggers) and the report statement crates/toolaah-read/src/pending_delivery/report.sql
# (04-lld/10-delta-v053-data.md v0.5 §1-4, 10-delta-v053-txn.md §2, §5).
#
# Usage: bash evidence/U2.54/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U2.54/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
#
# The OPEN carry_settle ask needs the 0210 ask kind (U2.56, not on main yet): the fixture widens the
# ask kind CHECK in the throwaway database only.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u254_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
REPORT_SQL="$(cat "$ROOT/crates/toolaah-read/src/pending_delivery/report.sql")"

base="${SU_URL%%\?*}"
query="${SU_URL#"$base"}"
if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
  echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
  exit 2
fi
CHECK_URL="${base%/*}/$CHECK_DB$query"

admin() { psql -X -d "$SU_URL" -q -v ON_ERROR_STOP=1 -c "set client_min_messages = warning" -c "$1"; }

# Runs each argument as one statement in a single session on the check db.
run_sql() {
  local args=() s
  for s in "$@"; do args+=(-c "$s"); done
  psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=verbose "${args[@]}" 2>&1
}

# expect_value <expected output> <sql>...
expect_value() {
  local expected=$1 out
  shift
  out=$(run_sql "$@") || { echo "  $out" >&2; return 1; }
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out]" >&2; return 1; }
}

# expect_error <text the error must contain> <sql>: the statement fails and changes nothing.
expect_error() {
  local want=$1 out
  shift
  if out=$(run_sql "$@"); then
    echo "  expected an error with [$want], statement succeeded" >&2
    return 1
  fi
  [[ $out == *"$want"* ]] || { echo "  expected [$want] got [$out]" >&2; return 1; }
}

# The report for party $1 ('null' for all parties), rows as psql -At prints them.
report() {
  run_sql "prepare report(bigint) as $REPORT_SQL" "execute report($1)"
}

# PRD v0.56 fixture (silver = commodity 1, qty 1e-4 kg). Party 1 = A, party 2 = B.
#  1-3 A sell 50 / 45 / 5 kg: delivered 20 / 15 / 0 -> 100 - 35 = 65, 'No date' 5.
#  4   A buy 30 kg, its own section.          5 B sell 20 kg INCOMPLETE, 'No date'.
#  6   A sell 7 kg, delivered 6.8, FR-159 settled (stamped below): absent.
#  7   B buy 7 kg, delivered 6.8, FR-158 carry (ask answered): pending 0.2, no flag.
#  8   B sell 7 kg, delivered 6.8, FR-56 OPEN carry_settle ask: pending 0.2, flagged.
#  9   A buy 7 kg, delivered 7.2, FR-55 extra: pending 0, not -0.2; absent.
# 10   A sell 1 kg, void: absent.
FIXTURE=(
  "insert into legal_entity (id, name, gstin) overriding system value values (1, 'Own', '24AAAAA0000A1Z5')"
  "insert into party (id, code, display_name, legal_entity_id) overriding system value
     values (1, 'A', 'Party A', 1), (2, 'B', 'Party B', 1)"
  "insert into trade (id, side, trade_type, pricing_type, counterparty_id, commodity_id, qty,
       gst_incl_price_paise, tax_profile, promised_date, price_state, serial, ref, void, source, trade_day)
     overriding system value values
     (1,  'sell', 'OUTRIGHT',   'OUTRIGHT', 1, 1, 500000, 7000000, '{}', '2026-12-10', 'OPEN_PRICED', 1, 'S-1', false, 'ui', '2026-11-01'),
     (2,  'sell', 'OUTRIGHT',   'OUTRIGHT', 1, 1, 450000, 7000000, '{}', '2026-12-20', 'OPEN_PRICED', 2, 'S-2', false, 'ui', '2026-11-02'),
     (3,  'sell', 'OUTRIGHT',   'OUTRIGHT', 1, 1,  50000, 7000000, '{}', null,         'OPEN_PRICED', 3, 'S-3', false, 'ui', '2026-11-03'),
     (4,  'buy',  'OUTRIGHT',   'OUTRIGHT', 1, 1, 300000, 7000000, '{}', '2026-12-15', 'OPEN_PRICED', 1, 'B-1', false, 'ui', '2026-11-04'),
     (5,  'sell', 'INCOMPLETE', 'OUTRIGHT', 2, 1, 200000, 7000000, '{}', null,         'OPEN_PRICED', 4, 'S-4', false, 'ui', '2026-11-05'),
     (6,  'sell', 'OUTRIGHT',   'OUTRIGHT', 1, 1,  70000, 7000000, '{}', '2026-12-01', 'OPEN_PRICED', 5, 'S-5', false, 'ui', '2026-11-06'),
     (7,  'buy',  'OUTRIGHT',   'OUTRIGHT', 2, 1,  70000, 7000000, '{}', '2026-12-01', 'OPEN_PRICED', 2, 'B-2', false, 'ui', '2026-11-07'),
     (8,  'sell', 'OUTRIGHT',   'OUTRIGHT', 2, 1,  70000, 7000000, '{}', '2026-12-05', 'OPEN_PRICED', 6, 'S-6', false, 'ui', '2026-11-08'),
     (9,  'buy',  'OUTRIGHT',   'OUTRIGHT', 1, 1,  70000, 7000000, '{}', '2026-12-01', 'OPEN_PRICED', 3, 'B-3', false, 'ui', '2026-11-09'),
     (10, 'sell', 'OUTRIGHT',   'OUTRIGHT', 1, 1,  10000, 7000000, '{}', null,         'OPEN_PRICED', 7, 'S-7', true,  'ui', '2026-11-10')"
  "insert into receipt (id, trade_id, received_at) overriding system value values (1, 4, now())"
  "insert into bar (id, commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id)
     overriding system value values
     (1, 1, 'L1', 1, 200000, 1, 'Brand', 1),
     (2, 1, 'L1', 2, 150000, 1, 'Brand', 1),
     (3, 1, 'L1', 3,  68000, 1, 'Brand', 1),
     (4, 1, 'L1', 4,  68000, 1, 'Brand', 1),
     (5, 1, 'L1', 5,  68000, 1, 'Brand', 1),
     (6, 1, 'L1', 6,  72000, 1, 'Brand', 1),
     (7, 1, 'L1', 7,  10000, 1, 'Brand', 1),
     (8, 1, 'L1', 8,  10000, 1, 'Brand', 1),
     (9, 1, 'L1', 9,  10000, 1, 'Brand', 1)"
  "insert into allocation (id, bar_id, trade_id, state, delivery_date) overriding system value values
     (1, 1, 1, 'RELEASED', '2026-11-20'),
     (2, 2, 2, 'RELEASED', '2026-11-20'),
     (3, 3, 6, 'RELEASED', '2026-11-20'),
     (4, 4, 7, 'RELEASED', '2026-11-20'),
     (5, 5, 8, 'RELEASED', '2026-11-20'),
     (6, 6, 9, 'RELEASED', '2026-11-20')"
  "alter table ask drop constraint ask_kind_check"
  "alter table ask add constraint ask_kind_check check (kind in ('alias', 'merge', 'gst', 'unit', 'ambiguous', 'do', 'file', 'dup', 'carry_settle'))"
  "insert into ask (q_no, kind, chat_jid, payload, state) values
     ('Q-1', 'carry_settle', 'lks@g.us', '{\"trade_id\": \"7\"}', 'ANSWERED'),
     ('Q-2', 'carry_settle', 'lks@g.us', '{\"trade_id\": \"8\"}', 'OPEN'),
     ('Q-3', 'carry_settle', 'lks@g.us', '{\"trade_id\": \"6\"}', 'ANSWERED')"
)

# The CR-034 settle stamp (crates/toolaah-delivery/src/extra_short/closed_short_stamp.rs) on trade 6.
STAMP="update trade set closed_short_at = clock_timestamp(), short_closed_qty = 2000, version = version + 1
  where id = 6 and closed_short_at is null"

# ---- checks -----------------------------------------------------------------

check_apply() {
  local f
  for f in "$SQL_DIR"/[0-9][0-9][0-9][0-9]_*.sql; do
    psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null 2>&1 \
      || { echo "  $(basename "$f") failed to apply" >&2; return 1; }
  done
  expect_value "trade_id|bigint
allocated_peti|bigint
delivered_peti|bigint
delivered_qty|bigint
pending|bigint
unallocated|bigint
status|text
closed_short|boolean
short_closed_qty|bigint
short_awaiting_decision|boolean" "select column_name, data_type from information_schema.columns
      where table_schema = 'public' and table_name = 'trade_delivery_v' order by ordinal_position"
}

check_fixture() {
  run_sql "${FIXTURE[@]}" >/dev/null && expect_value 1 "with s as ($STAMP returning 1) select count(*) from s"
}

check_view_rows() {
  expect_value "1|200000|300000|PART_DELIVERED|f|0|f
2|150000|300000|PART_DELIVERED|f|0|f
3|0|50000|OPEN|f|0|f
4|0|300000|OPEN|f|0|f
5|0|200000|OPEN|f|0|f
6|68000|0|DELIVERED|t|2000|f
7|68000|2000|PART_DELIVERED|f|0|f
8|68000|2000|PART_DELIVERED|f|0|t
9|72000|0|DELIVERED|f|0|f
10|0|10000|OPEN|f|0|f" "select trade_id, delivered_qty, pending, status, closed_short, short_closed_qty,
      short_awaiting_decision from trade_delivery_v order by trade_id"
}

check_non_short_rows_unchanged() {
  # 0003 formula on every row that is neither settled nor extra.
  expect_value 0 "select count(*) from trade_delivery_v d join trade t on t.id = d.trade_id
      where not d.closed_short and d.delivered_qty <= t.qty
        and (d.pending <> t.qty - d.delivered_qty
          or d.status <> case when d.delivered_qty = 0 then 'OPEN'
                              when t.qty - d.delivered_qty > 0 then 'PART_DELIVERED'
                              else 'DELIVERED' end)"
}

check_report_all() {
  expect_value "0|0|0|1|buy|1|2026-12-15|300000|0|300000|0|f
0|1|0|1|buy|1||300000|0|300000|0|f
0|1|1|1|buy|||300000|0|300000|0|f
0|0|0|1|sell|1|2026-12-10|500000|200000|300000|0|f
0|0|0|1|sell|1|2026-12-20|450000|150000|300000|0|f
0|0|0|1|sell|1||50000|0|50000|0|f
0|1|0|1|sell|1||1000000|350000|650000|0|f
0|1|1|1|sell|||1000000|350000|650000|0|f
0|0|0|2|buy|1|2026-12-01|70000|68000|2000|0|f
0|1|0|2|buy|1||70000|68000|2000|0|f
0|1|1|2|buy|||70000|68000|2000|0|f
0|0|0|2|sell|1|2026-12-05|70000|68000|2000|0|t
0|0|0|2|sell|1||200000|0|200000|200000|f
0|1|0|2|sell|1||270000|68000|202000|200000|t
0|1|1|2|sell|||270000|68000|202000|200000|t
1|1|1||buy|||370000|68000|302000|0|f
1|1|1||sell|||1270000|418000|852000|200000|t" "prepare report(bigint) as $REPORT_SQL" "execute report(null)"
}

check_report_party_a() {
  expect_value "0|0|0|1|buy|1|2026-12-15|300000|0|300000|0|f
0|1|0|1|buy|1||300000|0|300000|0|f
0|1|1|1|buy|||300000|0|300000|0|f
0|0|0|1|sell|1|2026-12-10|500000|200000|300000|0|f
0|0|0|1|sell|1|2026-12-20|450000|150000|300000|0|f
0|0|0|1|sell|1||50000|0|50000|0|f
0|1|0|1|sell|1||1000000|350000|650000|0|f
0|1|1|1|sell|||1000000|350000|650000|0|f
1|1|1||buy|||300000|0|300000|0|f
1|1|1||sell|||1000000|350000|650000|0|f" "prepare report(bigint) as $REPORT_SQL" "execute report(1)"
}

check_report_a_has_no_b() {
  local out
  out=$(report 1) || return 1
  ! grep -q '^0|[01]|[01]|2|' <<<"$out"
}

check_readers_r4() {
  expect_value "1|2|3|4|5|7|8" "select string_agg(trade_id::text, '|' order by trade_id) from v_pending" \
    && expect_value "6|0|DELIVERED
9|0|DELIVERED" "select trade_id, pending, status from v_trade_position where trade_id in (6, 9) order by trade_id"
}

check_fr17_and_greatest() {
  expect_value "0|t" "select count(*) filter (where d.delivered_qty <= t.qty
          and d.delivered_qty + d.pending + d.short_closed_qty <> t.qty),
        sum(d.pending) = sum(greatest(t.qty - d.delivered_qty - d.short_closed_qty, 0))
      from trade_delivery_v d join trade t on t.id = d.trade_id"
}

check_invariant() {
  # Over predicate rows: SUM(qty) - SUM(delivered) = SUM(pending) per side, and grand = sum of sections.
  expect_value "buy|t|t
sell|t|t" "with p as (select t.side, t.counterparty_id, t.qty, d.delivered_qty, d.pending
        from trade t join trade_delivery_v d on d.trade_id = t.id
        where not t.void and not d.closed_short and d.pending > 0),
      s as (select side, counterparty_id, sum(pending) as pending from p group by side, counterparty_id)
      select p.side, sum(p.qty) - sum(p.delivered_qty) = sum(p.pending),
        sum(p.pending) = (select sum(pending) from s where s.side = p.side)
      from p group by p.side order by p.side"
}

check_immutability() {
  expect_error "P0001: trg_trade_closed_short_immut" "update trade set closed_short_at = now() - interval '1 day' where id = 6" \
    && expect_error "P0001: trg_trade_closed_short_immut" "update trade set closed_short_at = null, short_closed_qty = 0 where id = 6" \
    && expect_error "P0001: trg_trade_closed_short_immut" "update trade set short_closed_qty = 1000 where id = 6" \
    && expect_value 0 "with s as ($STAMP returning 1) select count(*) from s" \
    && expect_value 1 "with s as (update trade set promised_date = '2026-12-31', version = version + 1 where id = 6 returning 1)
        select count(*) from s" \
    && expect_value "2000" "select short_closed_qty from trade where id = 6"
}

check_m4_pair() {
  expect_error "23514" "update trade set closed_short_at = now() where id = 1" \
    && expect_error "23514" "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty,
        tax_profile, price_state, serial, ref, source, trade_day, short_closed_qty)
        values ('buy', 'OUTRIGHT', 'OUTRIGHT', 1, 1, 10, '{}', 'OPEN_PRICED', 99, 'B-99', 'ui', '2026-11-11', 5)"
}

check_2028_guard() {
  expect_error "P0001: 2028 TRADE_CLOSED_SHORT" "insert into allocation (bar_id, trade_id, state, delivery_date) values (7, 6, 'PREVIEW', '2026-12-02')" \
    && expect_error "P0001: 2028 TRADE_CLOSED_SHORT" "update allocation set state = 'RECEIVED' where id = 3" \
    && expect_error "P0001: 2028 TRADE_CLOSED_SHORT" "insert into receipt (trade_id, received_at) values (6, now())" \
    && expect_value "2" "with s as (insert into allocation (id, bar_id, trade_id, state, delivery_date) overriding system value
        values (7, 8, 7, 'PREVIEW', '2026-12-02'), (8, 9, 8, 'PREVIEW', '2026-12-02') returning 1) select count(*) from s"
}

# ---- run --------------------------------------------------------------------

admin "drop database if exists $CHECK_DB" >/dev/null
admin "create database $CHECK_DB" >/dev/null

failed=0
check() {
  if "$2"; then
    echo "PASS $1"
  else
    echo "FAIL $1"
    failed=1
  fi
}

check sql_all_migrations_apply_view_columns_additive check_apply
check fixture_prd_v056_loads_and_settle_stamps_one_row check_fixture
check view_greatest_pending_settled_carry_awaiting_extra check_view_rows
check view_non_short_non_extra_rows_unchanged check_non_short_rows_unchanged
check report_all_parties_grouping_rows check_report_all
check report_party_a_only check_report_party_a
check report_party_a_has_no_party_b_rows check_report_a_has_no_b
check r4_v_pending_and_v_trade_position check_readers_r4
check fr17_and_all_row_greatest_identity check_fr17_and_greatest
check predicate_invariant_and_grand_equals_sections check_invariant
check immutability_trigger_p0001_and_allowed_updates check_immutability
check m4_check_stamp_and_qty_pair check_m4_pair
check guard_2028_on_stamped_trade_only check_2028_guard

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
