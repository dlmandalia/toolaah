#!/usr/bin/env bash
# CR-199 equivalence and concurrency checks for contracts/sql/0227_due_scan_perf.sql on a throwaway
# postgres:16 container (cr199-equiv-<pid>, trust auth, no published port, removed by the EXIT trap).
#   bash evidence/CR-199/equiv.sh [worktree]
# a. grants of toolaah_app / toolaah_ro and the trade_delivery_v columns before and after 0227.
# b. the bench seed, then a row-by-row EXCEPT ALL diff of trade_delivery_v against trade_delivery_v_0216,
#    built from the text of contracts/sql/0216_trade_delivery_v_net.sql with only the view name changed.
# c. the diff after each write of a mix, and once inside an open transaction before COMMIT.
# d. a second apply of 0227, then the diff.
# With every diff: trade_alloc_sum against a recompute from trade, allocation, bar and delivery_net_trade
# (outside a transaction), the open dated sells of trade_delivery_v_0216 missing from trade_open_sell_v
# (must be 0), and the three due-scan constants of this branch against the same constants at the base
# commit on trade_delivery_v_0216 (queries.py; rows and md5 must match).
# e. two toolaah_app sessions that hold trade FOR SHARE on T and U and insert allocations in opposite
#    order; both must COMMIT with no 40P01, then the diff.
# Prints "FAIL ..." for every failed check and ends with "equiv: PASS" or "equiv: FAIL"; exit 0 only on PASS.
# Never names, starts or connects to a long-lived container and never reads the test PG URL variables.
set -uo pipefail

root=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
sql="$root/contracts/sql"
# CR-199 base commit: the due-scan constants before requirement 8.
qbase=9ca3bdb5
dates=2026-12-21,2099-12-31
mig="$sql/0227_due_scan_perf.sql"
name="cr199-equiv-$$"
work=$(mktemp -d)
fails=0

cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

fail() {
  echo "FAIL $*"
  fails=$((fails + 1))
}

su_psql() {
  docker exec -i "$name" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d postgres "$@"
}

app_psql() {
  docker exec -i "$name" psql -X -q -v ON_ERROR_STOP=1 -U toolaah_app -d postgres "$@"
}

# diff LABEL: both EXCEPT ALL counts must be 0, then the summary and scan checks.
diff_check() {
  local label=$1 out
  out=$(su_psql -At -c 'select a, b from cr199_diff()') || {
    fail "diff $label: query failed"
    return
  }
  echo "diff $label: view-minus-0216=${out%|*} 0216-minus-view=${out#*|}"
  [[ $out == "0|0" ]] || fail "diff $label: $out"
  out=$(su_psql -At -c 'select a, b from cr199_sum_diff()') || {
    fail "summary $label: query failed"
    return
  }
  echo "  summary vs recompute: stored-minus-recompute=${out%|*} recompute-minus-stored=${out#*|}"
  [[ $out == "0|0" ]] || fail "summary $label: $out"
  scan_check "$label" "$(su_psql -At <"$work/q.sql"; su_psql -At -c 'select cr199_open_missing()')"
}

# scan_check LABEL OUTPUT: queries.py lines (old = new) and the open-missing count (0).
scan_check() {
  local label=$1 line n=0 bad=0 missing
  while IFS= read -r line; do
    IFS='|' read -r q on om nn nm <<<"$line"
    n=$((n + 1))
    [[ $on == "$nn" && $om == "$nm" ]] || {
      bad=$((bad + 1))
      echo "  query differs: $q old $on rows, new $nn rows"
    }
  done < <(grep '|' <<<"$2")
  missing=$(grep -v '|' <<<"$2" | tail -1)
  echo "  open sells missing from trade_open_sell_v: $missing; due-scan constants new vs base: $n compared, $bad differ"
  [[ $missing == 0 ]] || fail "open sells missing $label: $missing"
  [[ $n -gt 0 && $bad == 0 ]] || fail "due-scan constants $label: $bad of $n differ"
}

# queries PARTY...: rebuild $work/q.sql for the parties (comma-separated) and $dates.
queries() {
  python3 -I "$root/evidence/CR-199/queries.py" "$root" "$qbase" "$1" "$dates" >"$work/q.sql" || {
    echo "queries.py failed"
    exit 2
  }
}

echo "== container $name (postgres:16, trust auth, no published port)"
docker run -d --name "$name" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  postgres:16 >/dev/null || exit 2
for _ in $(seq 60); do docker logs "$name" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
for _ in $(seq 60); do docker exec "$name" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
echo "server: $(docker exec "$name" postgres --version)"

echo
echo "== a. migrations up to 0226 (superuser, byte-wise name order)"
count=0
while IFS= read -r f; do
  base=$(basename "$f")
  [[ $base < 0227 ]] || continue
  su_psql <"$f" >/dev/null 2>"$work/apply.err" || {
    cat "$work/apply.err"
    echo "apply failed: $base"
    exit 2
  }
  count=$((count + 1))
done < <(LC_ALL=C ls -1 "$sql"/*.sql)
echo "applied $count files, last $(LC_ALL=C ls -1 "$sql"/*.sql | while read -r f; do b=$(basename "$f"); [[ $b < 0227 ]] && echo "$b"; done | tail -1)"

snapshot() {
  su_psql <<SQL
create table cr199_grants_$1 as
    select grantee, table_name, privilege_type from information_schema.role_table_grants
    where grantee in ('toolaah_app', 'toolaah_ro') and table_schema = 'public';
create table cr199_cols_$1 as
    select table_name, column_name, ordinal_position, data_type from information_schema.columns
    where table_schema = 'public' and table_name in ('trade_delivery_v', 'v_pending', 'v_trade_position');
SQL
}
snapshot before

echo
echo "== apply 0227_due_scan_perf.sql"
su_psql <"$mig" >/dev/null 2>"$work/apply.err" || {
  cat "$work/apply.err"
  echo "apply failed: 0227_due_scan_perf.sql"
  exit 2
}
snapshot after
echo "grants lost (toolaah_app, toolaah_ro):"
lost=$(su_psql -At -c "select grantee || ' ' || privilege_type || ' on ' || table_name from
  (select * from cr199_grants_before except select * from cr199_grants_after) x order by 1")
echo "${lost:-(none)}"
[[ -z $lost ]] || fail "grants lost"
echo "grants added (toolaah_app, toolaah_ro):"
su_psql -At -c "select grantee || ' ' || privilege_type || ' on ' || table_name from
  (select * from cr199_grants_after except select * from cr199_grants_before) x order by 1"
echo "column changes (trade_delivery_v, v_pending, v_trade_position: name, position, type):"
cols=$(su_psql -At -c "select 'before ' || x::text from (select * from cr199_cols_before except select * from cr199_cols_after) x
  union all select 'after ' || y::text from (select * from cr199_cols_after except select * from cr199_cols_before) y order by 1")
echo "${cols:-(none)}"
[[ -z $cols ]] || fail "column changes"
su_psql -At -c "select 'trade_delivery_v columns: ' || string_agg(column_name || ':' || data_type, ', ' order by ordinal_position)
  from cr199_cols_after where table_name = 'trade_delivery_v'"

echo
echo "== b. seed (ops/bench/due_scan/seed.sql) and trade_delivery_v_0216 from the 0216 file text"
start=$(date +%s)
su_psql <"$root/ops/bench/due_scan/seed.sql" >/dev/null || exit 2
echo "seeded and analyzed in $(($(date +%s) - start)) s"
n=$(grep -c '^create or replace view trade_delivery_v as$' "$sql/0216_trade_delivery_v_net.sql")
[[ $n == 1 ]] || {
  echo "0216 view header not found once ($n)"
  exit 2
}
sed 's/^create or replace view trade_delivery_v as$/create or replace view trade_delivery_v_0216 as/' \
  "$sql/0216_trade_delivery_v_net.sql" | su_psql >/dev/null || exit 2
su_psql <<'SQL' >/dev/null || exit 2
grant select on trade_delivery_v_0216 to toolaah_app;
create function cr199_diff(out a bigint, out b bigint) language sql stable as $$
    select (select count(*) from (select * from trade_delivery_v except all select * from trade_delivery_v_0216) x),
           (select count(*) from (select * from trade_delivery_v_0216 except all select * from trade_delivery_v) y)
$$;
grant execute on function cr199_diff() to toolaah_app;
-- trade_alloc_sum against a recompute from its sources (the 0227 backfill, from the 0216 view).
create function cr199_sum_diff(out a bigint, out b bigint) language sql stable as $$
    with r as (
        select t.id trade_id, v.allocated_peti, v.delivered_peti, v.delivered_qty, t.qty - v.unallocated allocated_qty,
            t.qty, t.short_closed_qty, t.closed_short_at is not null closed_short, t.side = 'sell' sell, t.void,
            t.promised_date is not null dated,
            coalesce((select max(n.resid_e4) from delivery_net_trade n where n.trade_id = t.id), 0) resid_e4,
            t.side = 'sell' and not t.void and t.promised_date is not null and v.pending > 0
                and v.status in ('OPEN', 'PART_DELIVERED') open_sell
        from trade t join trade_delivery_v_0216 v on v.trade_id = t.id
    ), s as (
        select trade_id, allocated_peti, delivered_peti, delivered_qty, allocated_qty, qty, short_closed_qty,
            closed_short, sell, void, dated, resid_e4, open_sell
        from trade_alloc_sum
    )
    select (select count(*) from (select * from s except all select * from r) x),
           (select count(*) from (select * from r except all select * from s) y)
$$;
-- Open dated sells of the 0216 view (the due-scan predicate without the date bound) missing from
-- trade_open_sell_v in the caller's transaction.
create function cr199_open_missing() returns bigint language sql stable as $$
    select count(*) from trade t join trade_delivery_v_0216 v on v.trade_id = t.id
    where t.side = 'sell' and not t.void and t.promised_date is not null and v.pending > 0
        and v.status in ('OPEN', 'PART_DELIVERED')
        and t.id not in (select trade_id from trade_open_sell_v)
$$;
grant execute on function cr199_open_missing() to toolaah_app;
-- Write fixtures: free silver bars (no allocation) on an existing receipt, for the inserts below.
insert into bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, supplier_party_id)
select b.commodity_id, 'CR199-FREE', g, 'CR199-F' || g, b.weight, b.receipt_id, b.brand, b.supplier_party_id
from (select * from bar where commodity_id = (select id from commodity where code = 'silver') order by id limit 1) b
cross join generate_series(1, 6) g;
SQL
party=$(su_psql -At -c "select counterparty_id from trade group by 1 order by count(*) desc, 1 limit 1")
parties=$party
queries "$parties"
echo "bench party $party; due-scan constants at base $qbase vs this branch, dates $dates"
su_psql -At -c "select 'rows: trade_delivery_v ' || (select count(*) from trade_delivery_v) || ', trade_delivery_v_0216 '
  || (select count(*) from trade_delivery_v_0216) || ', trade_alloc_sum ' || (select count(*) from trade_alloc_sum)"
diff_check seed

echo
echo "== c. writes (allocation writes as toolaah_app)"
# An open silver sell with pending, no allocation clash and no stamp.
open_sell=$(su_psql -At -c "select t.id from trade t join trade_delivery_v_0216 v on v.trade_id = t.id
  join commodity c on c.id = t.commodity_id
  where t.side = 'sell' and not t.void and c.code = 'silver' and v.status = 'OPEN' and v.pending > 0
  order by t.id limit 1")
bar1=$(su_psql -At -c "select id from bar where lot = 'CR199-FREE' and seq = 1")
echo "open sell $open_sell, free bar $bar1"
parties=$parties,$(su_psql -At -c "select counterparty_id from trade where id = $open_sell")
queries "$parties"
alloc=$(app_psql -At -c "insert into allocation (bar_id, trade_id, state, delivery_date, package_qty)
  values ($bar1, $open_sell, 'COMMITTED', date '2026-12-21', 300000) returning id" | head -1) || fail "allocation insert"
diff_check "allocation insert (COMMITTED, trade $open_sell)"
app_psql -c "update allocation set state = 'RELEASED', version = version + 1 where id = $alloc" >/dev/null \
  || fail "update RELEASED"
diff_check "allocation RELEASED"
app_psql -c "update allocation set state = 'REVERSED', version = version + 1 where id = $alloc" >/dev/null \
  || fail "update REVERSED"
diff_check "allocation REVERSED"
alloc_live=$(app_psql -At -c "insert into allocation (bar_id, trade_id, state, delivery_date, package_qty)
  values ($bar1, $open_sell, 'RELEASED', date '2026-12-21', 300000) returning id" | head -1) || fail "allocation insert 2"
diff_check "allocation insert (RELEASED, same bar)"
su_psql -c "delete from allocation where id = $alloc_live" >/dev/null || fail "allocation delete"
diff_check "allocation delete (superuser)"
wbar=$(su_psql -At -c "select a.bar_id from allocation a where a.state = 'RELEASED'
  and exists (select 1 from allocation r where r.bar_id = a.bar_id and r.state = 'REVERSED') order by a.bar_id limit 1")
su_psql -c "update bar set weight = weight + 7 where id = $wbar" >/dev/null || fail "bar weight"
diff_check "bar.weight +7 (bar $wbar, RELEASED and REVERSED allocations, superuser)"
# Net member: a part-delivered silver sell with a RELEASED peti allocation, stamped with the net's DO.
read -r net_trade net_party net_comm net_alloc < <(su_psql -At -F ' ' -c "select t.id, t.counterparty_id, t.commodity_id, a.id
  from trade t join trade_delivery_v_0216 v on v.trade_id = t.id join commodity c on c.id = t.commodity_id
  join allocation a on a.trade_id = t.id and a.state = 'RELEASED' and a.package_qty is not null
  where t.side = 'sell' and not t.void and c.code = 'silver' and v.status = 'PART_DELIVERED' and v.pending > 0
  order by t.id, a.id limit 1")
su_psql >/dev/null <<SQL || fail "net insert"
update allocation set do_id = 919901 where id = $net_alloc;
begin;
insert into delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
values (919901, $net_party, 'sell', $net_comm, -100000, 1, 300000, 'AWAIT_PICK');
insert into delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4)
values (currval('delivery_net_id_seq'), $net_trade, 1, 300000, -100000, 100000);
commit;
SQL
parties=$parties,$net_party
queries "$parties"
diff_check "delivery_net + delivery_net_trade insert (trade $net_trade, resid_e4 100000)"
# Short-close stamp: a part-delivered sell, short = qty - delivered.
short_trade=$(su_psql -At -c "select v.trade_id from trade_delivery_v_0216 v join trade t on t.id = v.trade_id
  where t.side = 'sell' and not t.void and v.status = 'PART_DELIVERED' and t.id <> $net_trade order by t.id limit 1")
app_psql -c "update trade t set closed_short_at = now(), short_closed_qty = t.qty - v.delivered_qty
  from trade_delivery_v_0216 v where v.trade_id = t.id and t.id = $short_trade" >/dev/null || fail "short stamp"
diff_check "short-close stamp (trade $short_trade)"
qty_trade=$(su_psql -At -c "select v.trade_id from trade_delivery_v_0216 v join trade t on t.id = v.trade_id
  where t.side = 'sell' and not t.void and v.status = 'PART_DELIVERED' and t.id not in ($net_trade, $short_trade)
  order by t.id limit 1")
app_psql -c "update trade set qty = qty + 300000 where id = $qty_trade" >/dev/null || fail "trade.qty"
diff_check "trade.qty +300000 (trade $qty_trade)"

echo
echo "== c. inside one open toolaah_app transaction, before COMMIT: an allocation insert, and two delivered"
echo "   due sells reopened (trade.qty +300000; a RELEASED allocation to REVERSED), whose stored open_sell is false"
bar2=$(su_psql -At -c "select id from bar where lot = 'CR199-FREE' and seq = 2")
read -r reopen_qty reopen_rev rev_alloc < <(su_psql -At -F ' ' -c "with d as (select t.id from trade t
  join trade_delivery_v_0216 v on v.trade_id = t.id
  where t.side = 'sell' and not t.void and t.promised_date <= date '2026-12-21' and t.closed_short_at is null
    and v.status = 'DELIVERED' and t.counterparty_id = $party
    and t.id <> all (array[$open_sell, $net_trade, $short_trade, $qty_trade]) order by t.id limit 2)
  select min(d.id), max(d.id), (select min(a.id) from allocation a where a.trade_id = max(d.id) and a.state = 'RELEASED') from d")
parties=$parties,$(su_psql -At -c "select counterparty_id from trade where id = $short_trade"),$(su_psql -At -c "select counterparty_id from trade where id = $qty_trade")
queries "$parties"
echo "trade.qty on $reopen_qty, allocation $rev_alloc of $reopen_rev to REVERSED"
out=$({
  cat <<SQL
begin;
insert into allocation (bar_id, trade_id, state, delivery_date, package_qty)
values ($bar2, $open_sell, 'RELEASED', date '2026-12-21', 300000);
update trade set qty = qty + 300000 where id = $reopen_qty;
update allocation set state = 'REVERSED', version = version + 1 where id = $rev_alloc;
select 'in-txn ' || a || '|' || b from cr199_diff();
select 'in-txn trade ' || trade_id || ' delivered_peti ' || delivered_peti || ' pending ' || pending
from trade_delivery_v where trade_id = $open_sell;
select 'in-txn 0216 ' || trade_id || ' delivered_peti ' || delivered_peti || ' pending ' || pending
from trade_delivery_v_0216 where trade_id = $open_sell;
select 'in-txn reopened ' || s.trade_id || ': 0216 ' || v.status || ' pending ' || v.pending
  || ', stored open_sell ' || s.open_sell || ', in trade_open_sell_v ' || (s.trade_id in (select trade_id from trade_open_sell_v))
from trade_alloc_sum s join trade_delivery_v_0216 v on v.trade_id = s.trade_id
where s.trade_id in ($reopen_qty, $reopen_rev) order by 1;
SQL
  cat "$work/q.sql"
  echo "select 'in-txn missing ' || cr199_open_missing();"
  echo "commit;"
} | app_psql -At) || fail "open transaction"
grep '^in-txn' <<<"$out"
in_txn=$(grep '^in-txn [0-9]' <<<"$out" | head -1)
echo "diff in open transaction: view-minus-0216=${in_txn#in-txn } (view-minus-0216|0216-minus-view)"
[[ $in_txn == "in-txn 0|0" ]] || fail "diff in open transaction: $in_txn"
[[ $(grep -cE '^in-txn reopened .*0216 (OPEN|PART_DELIVERED) pending [1-9].*stored open_sell false, in trade_open_sell_v true' <<<"$out") == 2 ]] \
  || fail "reopened trades not listed by trade_open_sell_v in the open transaction"
scan_check "in open transaction" "$(grep -E '^(DUE_SELL_TRADES|CANDIDATES|NOT_DUE_UNTIL) ' <<<"$out"; sed -n 's/^in-txn missing //p' <<<"$out")"
diff_check "after that COMMIT"

echo
echo "== d. second apply of 0227_due_scan_perf.sql"
su_psql -At -c "select 'before: triggers ' || (select count(*) from pg_trigger where tgname like 'trg_%_sum_%')
  || ', functions ' || (select count(*) from pg_proc where proname like 'trade_alloc_%')
  || ', summary md5 ' || (select md5(string_agg(x::text, ',' order by trade_id)) from trade_alloc_sum x)"
su_psql <"$mig" >/dev/null 2>"$work/apply.err" || {
  cat "$work/apply.err"
  fail "second apply"
}
su_psql -At -c "select 'after:  triggers ' || (select count(*) from pg_trigger where tgname like 'trg_%_sum_%')
  || ', functions ' || (select count(*) from pg_proc where proname like 'trade_alloc_%')
  || ', summary md5 ' || (select md5(string_agg(x::text, ',' order by trade_id)) from trade_alloc_sum x)"
diff_check "after second apply"

echo
echo "== e. opposite-order commits: two toolaah_app sessions, trade FOR SHARE on T and U"
read -r t_id u_id < <(su_psql -At -F ' ' -c "select min(id), max(id) from (select t.id from trade t
  join trade_delivery_v_0216 v on v.trade_id = t.id join commodity c on c.id = t.commodity_id
  where t.side = 'sell' and not t.void and c.code = 'silver' and v.status in ('OPEN', 'PART_DELIVERED')
    and v.pending > 0 and t.id <> all (array[$open_sell, $net_trade, $short_trade, $qty_trade])
  order by t.id limit 2) x")
read -r b3 b4 b5 b6 < <(su_psql -At -F ' ' -c "select string_agg(id::text, ' ' order by seq) from bar
  where lot = 'CR199-FREE' and seq between 3 and 6")
echo "T $t_id, U $u_id; A inserts T then U, B inserts U then T, each holding its first row while the other writes"
session() { # first_trade first_bar second_trade second_bar
  app_psql -v ON_ERROR_STOP=1 <<SQL
\set VERBOSITY verbose
begin;
select id from trade where id in ($t_id, $u_id) order by id for share;
insert into allocation (bar_id, trade_id, state, delivery_date, package_qty) values ($2, $1, 'COMMITTED', date '2026-12-21', 300000);
select pg_sleep(2);
insert into allocation (bar_id, trade_id, state, delivery_date, package_qty) values ($4, $3, 'COMMITTED', date '2026-12-21', 300000);
select pg_sleep(1);
commit;
\echo session committed
SQL
}
session "$t_id" "$b3" "$u_id" "$b4" >"$work/a.log" 2>&1 &
pa=$!
sleep 1
session "$u_id" "$b5" "$t_id" "$b6" >"$work/b.log" 2>&1 &
pb=$!
wait "$pa"
ra=$?
wait "$pb"
rb=$?
for s in a b; do
  r=$([[ $s == a ]] && echo "$ra" || echo "$rb")
  echo "session $s: exit $r, $(grep -c 'session committed' "$work/$s.log") committed, 40P01 lines: $(grep -c '40P01' "$work/$s.log")"
  grep -E 'ERROR|40P01|deadlock' "$work/$s.log" || true
  [[ $r == 0 ]] && grep -q 'session committed' "$work/$s.log" || fail "session $s did not commit"
  ! grep -qE '40P01|deadlock' "$work/$s.log" || fail "session $s deadlock"
done
diff_check "after both opposite-order commits"

echo
if [[ $fails -eq 0 ]]; then
  echo "equiv: PASS"
else
  echo "equiv: FAIL ($fails)"
fi
[[ $fails -eq 0 ]]
