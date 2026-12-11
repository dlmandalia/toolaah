#!/usr/bin/env bash
# CR-089 failure 3 (spec requirement 4): the database error behind the 9001 of
# pending_delivery_route_real_pg_report. Creates a throwaway database on TOOLAAH_TEST_PG_URL,
# applies exactly the files of the route test's `const SQL` list (read from
# crates/toolaah-core-bin/tests/pending_delivery_route.rs, in order), inserts the route test's
# seed, runs the text of crates/toolaah-read/src/pending_delivery/report.sql with $1 null in a READ
# ONLY REPEATABLE READ transaction, prints the SQLSTATE and message, and drops the database.
# As toolaah_app (the route test applies and reads as the app role) when it can log in, else as the
# URL role. Nothing in the read crate maps this error: psql prints the server's own text.
#
# Run: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#        bash evidence/CR-089/route_repro.sh <worktree>
# ROUTE_REF (default 942db5ec, the round 1 base) is the commit the route test's list is read from:
# PR #672 (merge 034f3204) replaced the `const SQL` list with every migration, so the list exists
# only before it. The migrations and report.sql are read from the worktree.
# Without psql on PATH: PSQL='docker exec -i <container> psql' (the container's local socket; the
# URL's host and port are then ignored).
set -uo pipefail

wt=${1:?usage: route_repro.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2
read -r -a psql <<<"${PSQL:-psql}"

re='^postgres(ql)?://([^:@/]+)(:([^@]*))?@([^:/]+)(:([0-9]+))?/([^?]*)'
[[ $TOOLAAH_TEST_PG_URL =~ $re ]] || { echo "cannot parse TOOLAAH_TEST_PG_URL"; exit 2; }
url_user=${BASH_REMATCH[2]}
export PGHOST=${BASH_REMATCH[5]} PGPORT=${BASH_REMATCH[7]:-5432}
[[ -n ${BASH_REMATCH[4]} ]] && export PGPASSWORD=${BASH_REMATCH[4]}
admin_db=${BASH_REMATCH[8]:-postgres}

route=crates/toolaah-core-bin/tests/pending_delivery_route.rs
route_ref=${ROUTE_REF:-942db5ec}
mapfile -t files < <(git show "$route_ref:$route" | sed -n '/const SQL: &\[&str\] = &\[/,/^ *\];/p' | grep -oE '[0-9]{4}_[a-z0-9_]+\.sql')
echo "route test const SQL ($route_ref:$route): ${#files[@]} files"
printf '  %s\n' "${files[@]}"
[[ ${#files[@]} -eq 14 ]] || { echo "expected 14 files"; exit 1; }

db=toolaah_cr089_route_$$
admin() { "${psql[@]}" -U "$url_user" -d "$admin_db" -v ON_ERROR_STOP=1 -qAt "$@"; }
if "${psql[@]}" -U toolaah_app -d "$admin_db" -qAtc 'select 1' >/dev/null 2>&1; then
  role=toolaah_app
else
  role=$url_user
fi
echo "server: $(admin -c 'select version()')"
echo "role: $role"
admin -c "create database $db owner $role" || exit 1
trap 'admin -c "drop database if exists $db with (force)"; echo "dropped $db"' EXIT
as_role() { "${psql[@]}" -U "$role" -d "$db" -v ON_ERROR_STOP=1 -qAt "$@"; }

for f in "${files[@]}"; do
  as_role -f - <"contracts/sql/$f" >/dev/null || { echo "apply $f failed"; exit 1; }
done
echo "applied ${#files[@]} files"

# The route test's seed: party A buys 100000 silver with 40000 delivered; party B sells 20000 gold.
as_role <<'SQL' || { echo "seed failed"; exit 1; }
with le as (insert into legal_entity (name, gstin) values ('Asha Silver Traders', '27AAAAA0000A1Z5') returning id)
insert into party (code, display_name, legal_entity_id) select 'A', 'Asha Silver Traders', id from le;
with le as (insert into legal_entity (name, gstin) values ('Bala Gold House', '27AAAAA0000A1Z5') returning id)
insert into party (code, display_name, legal_entity_id) select 'B', 'Bala Gold House', id from le;
insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile,
    promised_date, price_state, serial, ref, source, trade_day, void)
values
    ('buy', 'regular', 'FIXED_MCX', (select id from party where code = 'A'),
     (select id from commodity where code = 'silver'), 100000, '{}'::jsonb, date '2026-12-10',
     'OPEN_UNPRICED', 1, 'T-1', 'ui', date '2026-12-05', false),
    ('sell', 'regular', 'FIXED_MCX', (select id from party where code = 'B'),
     (select id from commodity where code = 'gold'), 20000, '{}'::jsonb, date '2026-12-10',
     'OPEN_UNPRICED', 1, 'T-2', 'ui', date '2026-12-05', false);
with r as (insert into receipt (trade_id, received_at) select id, now() from trade where ref = 'T-1' returning id),
b as (insert into bar (commodity_id, lot, seq, weight, receipt_id)
      select (select id from commodity where code = 'silver'), 'L1', 1, 40000, id from r returning id)
insert into allocation (bar_id, trade_id, state, delivery_date)
select b.id, (select id from trade where ref = 'T-1'), 'RELEASED', date '2026-12-05' from b;
SQL
echo "seeded: $(as_role -c 'select count(*) from trade') trades, $(as_role -c 'select count(*) from allocation') allocation"

echo
echo "REPORT_SQL (crates/toolaah-read/src/pending_delivery/report.sql), \$1 null, as $role:"
{
  echo '\set VERBOSITY verbose'
  echo 'begin transaction isolation level repeatable read read only;'
  echo 'prepare report(bigint) as'
  cat crates/toolaah-read/src/pending_delivery/report.sql
  echo ';'
  echo '\if :ERROR'
  echo '\else'
  echo 'execute report(null);'
  echo '\endif'
  echo '\echo SQLSTATE :LAST_ERROR_SQLSTATE'
  echo '\echo MESSAGE :LAST_ERROR_MESSAGE'
  echo 'rollback;'
} | "${psql[@]}" -U "$role" -d "$db" -qAt 2>&1
