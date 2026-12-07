#!/usr/bin/env bash
# CR-081 evidence run: the privilege dump before and after 0220_note_grants.sql and its diff (spec AC3),
# a second apply of 0220 (AC4), the toolaah_app probes on note (AC5), the app's privileges on the other
# 0200 relations (requirement 10), and the raw_sql_invoice target (AC6).
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#          bash evidence/CR-081/run.sh <worktree>
# Needs cargo and psql (or docker exec into the server container, PSQL="docker exec -i <c> psql -U
# postgres") on PATH. The server must be a throwaway PostgreSQL 16 cluster: the run creates and drops
# database cr081_priv and the files create cluster roles. Prints the log body; the caller writes the
# header.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2
db=cr081_priv
read -r -a psql <<<"${PSQL:-psql $TOOLAAH_TEST_PG_URL}"
if [[ -n ${PSQL:-} ]]; then psql_db=("${psql[@]}" -d "$db"); else psql_db=(psql "${TOOLAAH_TEST_PG_URL%/*}/$db"); fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
inv=(cargo test -p toolaah-docs --features postgres --test raw_sql_invoice -- --include-ignored)

# Every direct grant on a relation in public, for every grantee (PUBLIC included), sorted.
dump_sql="select coalesce(r.rolname, 'PUBLIC') || '|' || c.relname || '|' || a.privilege_type
  from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  cross join lateral aclexplode(c.relacl) a
  left join pg_roles r on r.oid = a.grantee
  order by 1"
# toolaah_app's effective privileges on every relation in public, sorted (has_table_privilege).
app_sql="select c.relname || '|' || p
  from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  cross join unnest(array['SELECT', 'INSERT', 'UPDATE', 'DELETE', 'TRUNCATE', 'REFERENCES', 'TRIGGER']) p
  where c.relkind in ('r', 'p', 'v', 'm', 'f') and has_table_privilege('toolaah_app', c.oid, p)
  order by 1"

on_db() { "${psql_db[@]}" -X -q -v ON_ERROR_STOP=1 "$@"; }

apply() {
  on_db -f - <"$1" 2>&1 | grep -v '^NOTICE:'
  return "${PIPESTATUS[0]}"
}

dump() {
  on_db -Atc "$dump_sql" >"$tmp/$1.acl"
  on_db -Atc "$app_sql" >"$tmp/$1.app"
  echo "acl rows: $(wc -l <"$tmp/$1.acl"), toolaah_app effective rows: $(wc -l <"$tmp/$1.app")"
}

# One statement as toolaah_app in a transaction that is rolled back; prints the SQLSTATE.
probe() {
  echo "probe $1: $2"
  printf '%s\n' "set role toolaah_app;" "begin;" "$2;" '\echo SQLSTATE=:SQLSTATE' "rollback;" |
    on_db -v ON_ERROR_STOP=0 -v VERBOSITY=verbose -f - 2>&1 | grep -oE '(SQLSTATE=.*|ERROR: .*)'
}

echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $wt"
echo "rustc: $(rustc --version)"
echo "server: $("${psql[@]}" -Atc 'select version()')"

echo
echo "# Fresh database $db; contracts/sql 0000..0219 applied in name order as the owner"
"${psql[@]}" -X -q -c "set client_min_messages = warning" -c "drop database if exists $db" -c "create database $db" || exit 1
mapfile -t files < <(printf '%s\n' contracts/sql/*.sql | LC_ALL=C sort)
n=0
for f in "${files[@]}"; do
  [[ $f == contracts/sql/0220_* ]] && continue
  apply "$f" >/dev/null || { echo "apply failed: $f"; apply "$f"; exit 1; }
  n=$((n + 1))
done
echo "applied: $n files before 0220 (last: $(printf '%s\n' "${files[@]}" | grep -v '/0220_' | tail -1))"
echo "toolaah_app on note before 0220:"
on_db -Atc "$app_sql" | grep '^note|' || echo "(none)"
dump before

echo
echo "# AC3: apply 0220 as the owner, dump again, diff (- before, + after)"
echo "\$ psql -f contracts/sql/0220_note_grants.sql"
apply contracts/sql/0220_note_grants.sql
echo "exit=$?"
dump after1
echo "--- diff of every direct grant (grantee|relation|privilege)"
diff "$tmp/before.acl" "$tmp/after1.acl" | grep '^[<>]' | sed 's/^< /- /; s/^> /+ /'
echo "--- diff of toolaah_app effective privileges (relation|privilege)"
diff "$tmp/before.app" "$tmp/after1.app" | grep '^[<>]' | sed 's/^< /- /; s/^> /+ /'

echo
echo "# AC4: apply 0220 a second time; the dumps must not change"
echo "\$ psql -f contracts/sql/0220_note_grants.sql"
apply contracts/sql/0220_note_grants.sql
echo "exit=$?"
dump after2
cmp -s "$tmp/after1.acl" "$tmp/after2.acl" && echo "acl dump identical to the first post-0220 dump" ||
  diff "$tmp/after1.acl" "$tmp/after2.acl"
cmp -s "$tmp/after1.app" "$tmp/after2.app" && echo "toolaah_app dump identical to the first post-0220 dump" ||
  diff "$tmp/after1.app" "$tmp/after2.app"

echo
echo "# AC5: toolaah_app probes on note (rolled back; only 42501 is a privilege refusal)"
echo "toolaah_app on note after 0220:"
on_db -Atc "$app_sql" | grep '^note|'
probe SELECT "select count(*) from note"
probe "SELECT FOR UPDATE" "select id from note for update"
probe INSERT "insert into note (issuer_id, fy, status) values (0, '2026-27', 'ISSUED')"
probe UPDATE "update note set updated_at = now()"
probe DELETE "delete from note"
probe TRUNCATE "truncate note"

echo
echo "# Requirement 10: toolaah_app on the other 0200 relations (note_number, settlement; no note_series table)"
on_db -Atc "select relname from pg_class where relname in ('note_number', 'note_series', 'settlement') order by 1"
on_db -Atc "$app_sql" | grep -E '^(note_number|note_series|settlement)\|' || echo "(no toolaah_app privilege)"
probe "SELECT note_number" "select count(*) from note_number"
probe "INSERT note_number" "insert into note_number (series_id, n, state) values (0, 1, 'ISSUED')"
probe "UPDATE note_number" "update note_number set state = 'BURNED'"
probe "SELECT settlement" "select count(*) from settlement"
probe "INSERT settlement" "insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, today_ist) values (0, 0, 0, '\\x00', current_date)"
probe "SELECT settlement FOR SHARE" "select id from settlement for share"

"${psql[@]}" -X -q -c "drop database $db"

echo
echo "# AC6: the raw_sql_invoice target"
echo "\$ ${inv[*]}"
"${inv[@]}" 2>&1 | grep -vE '^\s+(Compiling|Checking) '
echo "exit=${PIPESTATUS[0]}"
