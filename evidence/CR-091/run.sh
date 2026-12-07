#!/usr/bin/env bash
# CR-091 evidence run: the proof on 0000..0222 (requirement 1: the toolaah_app probes on do_number,
# note_number and settlement, its effective privileges on every table and sequence in public), the
# privilege dump before and after 0224_number_settlement_grants.sql and its diff (AC6), a second apply
# (AC6), the probes again, the raw_sql_invoice target (AC3) and the other Postgres suites (AC7).
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#        TOOLAAH_TEST_DB_URL=postgres://postgres@127.0.0.1:<port>/toolaah_test \
#          bash evidence/CR-091/run.sh <worktree>
# Needs cargo and psql (or docker exec into the server container, PSQL="docker exec -i <c> psql -U
# postgres") on PATH. The server must be a throwaway PostgreSQL 16 cluster: the run creates and drops
# database cr091_priv and the files create cluster roles. Prints the log body; the caller writes the
# header. With SUITES=0 the other Postgres suites are not run.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2
db=cr091_priv
mig=contracts/sql/0224_number_settlement_grants.sql
read -r -a psql <<<"${PSQL:-psql $TOOLAAH_TEST_PG_URL}"
if [[ -n ${PSQL:-} ]]; then psql_db=("${psql[@]}" -d "$db"); else psql_db=(psql "${TOOLAAH_TEST_PG_URL%/*}/$db"); fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
inv=(cargo test -p toolaah-docs --features postgres --test raw_sql_invoice -- --include-ignored)

# Every direct grant on a relation in public, for every grantee (PUBLIC included), sorted. A NULL
# relacl (never granted) is read as the owner's default, so a first GRANT on a table shows only what
# it adds, not the owner's privileges PostgreSQL then writes out explicitly.
dump_sql="select coalesce(r.rolname, 'PUBLIC') || '|' || c.relname || '|' || a.privilege_type
  from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  cross join lateral aclexplode(coalesce(c.relacl, acldefault(case c.relkind when 'S' then 's' else 'r' end::\"char\", c.relowner))) a
  left join pg_roles r on r.oid = a.grantee
  order by 1"
# Every direct column grant in public, for every grantee, sorted.
col_sql="select coalesce(r.rolname, 'PUBLIC') || '|' || c.relname || '.' || att.attname || '|' || a.privilege_type
  from pg_attribute att
  join pg_class c on c.oid = att.attrelid
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  cross join lateral aclexplode(att.attacl) a
  left join pg_roles r on r.oid = a.grantee
  where att.attacl is not null
  order by 1"
# toolaah_app's effective privileges on every relation in public, sorted (has_table_privilege).
app_sql="select c.relname || '|' || p
  from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  cross join unnest(array['SELECT', 'INSERT', 'UPDATE', 'DELETE', 'TRUNCATE', 'REFERENCES', 'TRIGGER']) p
  where c.relkind in ('r', 'p', 'v', 'm', 'f') and has_table_privilege('toolaah_app', c.oid, p)
  order by 1"
# toolaah_app's column-level UPDATE on the three CR-091 tables (has_column_privilege).
app_col_sql="select c.relname || '.' || att.attname || '|UPDATE'
  from pg_attribute att
  join pg_class c on c.oid = att.attrelid
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  where c.relname in ('do_number', 'note_number', 'settlement') and att.attnum > 0
    and not att.attisdropped and has_column_privilege('toolaah_app', c.oid, att.attnum, 'UPDATE')
  order by 1"
# Tables and views in public where toolaah_app has no privilege at all, and sequences without USAGE.
denied_sql="select 'relation|' || c.relname from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  where c.relkind in ('r', 'p', 'v', 'm', 'f')
    and not has_table_privilege('toolaah_app', c.oid, 'SELECT, INSERT, UPDATE, DELETE')
    and not has_any_column_privilege('toolaah_app', c.oid, 'SELECT, INSERT, UPDATE')
  union all
  select 'sequence|' || c.relname from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  where case when c.relkind = 'S' then not has_sequence_privilege('toolaah_app', c.oid, 'USAGE') else false end
  order by 1"

on_db() { "${psql_db[@]}" -X -q -v ON_ERROR_STOP=1 "$@"; }

apply() {
  on_db -f - <"$1" 2>&1 | grep -v '^NOTICE:'
  return "${PIPESTATUS[0]}"
}

dump() {
  on_db -Atc "$dump_sql" >"$tmp/$1.acl"
  on_db -Atc "$col_sql" >"$tmp/$1.col"
  on_db -Atc "$app_sql" >"$tmp/$1.app"
  on_db -Atc "$app_col_sql" >"$tmp/$1.appcol"
  echo "acl rows: $(wc -l <"$tmp/$1.acl"), column acl rows: $(wc -l <"$tmp/$1.col"), toolaah_app effective rows: $(wc -l <"$tmp/$1.app"), toolaah_app column UPDATE rows on the three tables: $(wc -l <"$tmp/$1.appcol")"
}

pm() { diff "$1" "$2" | grep '^[<>]' | sed 's/^< /- /; s/^> /+ /'; }

# One statement as toolaah_app in a transaction that is rolled back; prints the SQLSTATE.
probe() {
  echo "probe $1: $2"
  printf '%s\n' "set role toolaah_app;" "begin;" "$2;" '\echo SQLSTATE=:SQLSTATE' "rollback;" |
    on_db -v ON_ERROR_STOP=0 -v VERBOSITY=verbose -f - 2>&1 | grep -oE '(SQLSTATE=.*|ERROR: .*)'
}

# The statements the DO pack / revise, note issue / cancel and settle paths run (Context of the spec),
# with literal values for the fixtures seeded below.
probes() {
  probe "do_number INSERT (toolaah-do link.rs:26 DO_NUMBER_INSERT_SQL)" \
    "INSERT INTO do_number (series_id, n, rev, state, doc_version_id) VALUES ($do_series, 2, 0, 'ISSUED', NULL)"
  probe "do_number SELECT state (toolaah-do store.rs:281)" \
    "SELECT state FROM do_number WHERE series_id = $do_series AND n = 1 AND rev = 0"
  probe "do_number LEFT JOIN (toolaah-do store.rs:301)" \
    "SELECT d.version, dn.n, dn.rev FROM doc d JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver LEFT JOIN do_number dn ON dn.doc_version_id = dv.id AND dn.state = 'ISSUED' WHERE d.id = 1 AND d.kind = 'DO' AND dv.state = 'ISSUED'"
  probe "do_number burn (toolaah-do store.rs:429)" \
    "UPDATE do_number SET state = 'BURNED' WHERE series_id = $do_series AND n = 1 AND rev = 0 AND state = 'ISSUED'"
  probe "do_number revision INSERT (toolaah-do store.rs:445)" \
    "INSERT INTO do_number (series_id, n, rev, state, doc_version_id) VALUES ($do_series, 1, 1, 'ISSUED', NULL)"
  probe "note_number NUMBER_INSERT (toolaah-notes store.rs)" \
    "INSERT INTO note_number (series_id, n, rev, state, note_id) VALUES ($dn_series, 2, 0, 'ISSUED', $note) ON CONFLICT (series_id, n, rev) DO NOTHING"
  probe "note_number MAX_REV" \
    "SELECT rev::bigint FROM note_number WHERE series_id = $dn_series AND n = 1 ORDER BY rev DESC LIMIT 1"
  probe "note_number BURN" \
    "UPDATE note_number SET state = 'BURNED' WHERE series_id = $dn_series AND n = 1"
  probe "note LEFT JOIN note_number (NOTE_LOCKED_READ)" \
    "SELECT note.id, nn.series_id, nn.n, nn.rev FROM note LEFT JOIN note_number nn ON nn.note_id = note.id WHERE note.id = $note"
  probe "settlement SETTLEMENT_INSERT (toolaah-notes store.rs)" \
    "INSERT INTO settlement (trade_id, ask_id, cut_msg_id, qty, sell_net_paise, buyback_net_paise, diff_paise_per_kg, sqoff_mcx_paise, amount_rupee, trade_version, settle_dup_key, dup_ord, today_ist, at) VALUES ($trade, $ask2, 'm2', 1, 1, 1, 1, 1, 1, 1, decode('bb', 'hex'), 0, date '2026-12-07', now()) ON CONFLICT (settle_dup_key, dup_ord) DO NOTHING RETURNING id"
  probe "settlement SETTLEMENT_GET / by ask_id" \
    "SELECT id, amount_rupee FROM settlement WHERE id = $settlement OR ask_id = $ask"
  probe "settlement JOIN (toolaah-trade pg/stores.rs:23)" \
    "SELECT 'note', n.id FROM note n JOIN settlement s ON s.id = n.settlement_id WHERE s.trade_id = $trade"
  probe "settlement SETTLEMENT_SHARE (toolaah-docs invoice/sql.rs:68)" \
    "SELECT id FROM settlement WHERE trade_id = ANY(ARRAY[$trade]::bigint[]) ORDER BY id FOR SHARE"
  probe "DELETE do_number" "delete from do_number"
  probe "DELETE note_number" "delete from note_number"
  probe "DELETE settlement" "delete from settlement"
  probe "TRUNCATE do_number" "truncate do_number"
  probe "TRUNCATE note_number" "truncate note_number"
  probe "TRUNCATE settlement" "truncate settlement"
  probe "UPDATE do_number.n" "update do_number set n = n + 1"
  probe "UPDATE note_number.n" "update note_number set n = n + 1"
  probe "UPDATE settlement.amount_rupee" "update settlement set amount_rupee = 0"
}

echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $wt"
echo "rustc: $(rustc --version)"
echo "server: $("${psql[@]}" -Atc 'select version()')"

echo
echo "# Requirement 1: fresh database $db; contracts/sql 0000..0222 (every file before 0224) applied in name order as the owner"
"${psql[@]}" -X -q -c "set client_min_messages = warning" -c "drop database if exists $db" -c "create database $db" || exit 1
mapfile -t files < <(printf '%s\n' contracts/sql/*.sql | LC_ALL=C sort)
n=0
for f in "${files[@]}"; do
  [[ ${f##*/} < 0224 ]] || continue
  apply "$f" >/dev/null || { echo "apply failed: $f"; apply "$f"; exit 1; }
  n=$((n + 1))
  last=$f
done
echo "applied: $n files before 0224 (last: $last)"
# Owner-seeded fixtures: an issuer, its DO and DN series, a party, trade, two settle_prem asks, a DN,
# its note_number (n 1) and a do_number (n 1), and one settlement.
read -r do_series dn_series trade ask ask2 note settlement < <(on_db -At -F ' ' <<'SQL'
insert into issuer (legal_co, gstin, fy_series) values ('LKS-CR091', 'G1', '2026-27');
insert into series (issuer_id, kind, fy, next_no) select id, k, '2026-27', 1 from issuer, (values ('DO'), ('DN')) v (k) where legal_co = 'LKS-CR091';
insert into legal_entity (name, gstin) values ('LKS-CR091', '24AAAAA0000A1Z5');
insert into party (code, display_name, legal_entity_id) select 'P-CR091', 'Party 1', id from legal_entity where name = 'LKS-CR091';
insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile, price_state, serial, ref, source, trade_day)
  select 'sell', 'silver', 'OUTRIGHT', p.id, c.id, 10000, '{}'::jsonb, 'OPEN_PRICED', 1, 'S-CR091', 'ui', date '2026-12-01'
  from party p, commodity c where p.code = 'P-CR091' and c.code = 'silver';
insert into ask (q_no, kind, chat_jid, payload, state) values ('Q-CR091-1', 'settle_prem', 'jid', '{}', 'OPEN'), ('Q-CR091-2', 'settle_prem', 'jid', '{}', 'OPEN');
insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, today_ist)
  select t.id, a.id, 1000, decode('aa', 'hex'), date '2026-12-07' from trade t, ask a where t.ref = 'S-CR091' and a.q_no = 'Q-CR091-1';
insert into note (issuer_id, fy, kind, status, amount_rupee, settlement_id)
  select i.id, '2026-27', 'DN', 'ISSUED', 500, s.id from issuer i, settlement s where i.legal_co = 'LKS-CR091';
insert into do_number (series_id, n, state) select s.id, 1, 'ISSUED' from series s join issuer i on i.id = s.issuer_id where i.legal_co = 'LKS-CR091' and s.kind = 'DO';
insert into note_number (series_id, n, state, note_id) select s.id, 1, 'ISSUED', (select id from note) from series s join issuer i on i.id = s.issuer_id where i.legal_co = 'LKS-CR091' and s.kind = 'DN';
select (select s.id from series s join issuer i on i.id = s.issuer_id where i.legal_co = 'LKS-CR091' and s.kind = 'DO'),
  (select s.id from series s join issuer i on i.id = s.issuer_id where i.legal_co = 'LKS-CR091' and s.kind = 'DN'),
  (select id from trade where ref = 'S-CR091'), (select id from ask where q_no = 'Q-CR091-1'),
  (select id from ask where q_no = 'Q-CR091-2'), (select id from note), (select id from settlement);
SQL
)
echo "fixtures: do series $do_series, dn series $dn_series, trade $trade, asks $ask $ask2, note $note, settlement $settlement"
echo "toolaah_app on do_number, note_number, settlement before 0224:"
on_db -Atc "$app_sql" | grep -E '^(do_number|note_number|settlement)\|' || echo "(none)"
on_db -Atc "$app_col_sql" | grep . || echo "(no column UPDATE)"
echo "toolaah_app: relations in public with no privilege at all, and sequences without USAGE:"
on_db -Atc "$denied_sql" || true
echo "toolaah_app effective privileges on every relation in public (relation|privilege):"
on_db -Atc "$app_sql"
echo "probes before 0224 (rolled back; only 42501 is a privilege refusal):"
probes
dump before

echo
echo "# AC6: apply 0224 as the owner, dump again, diff (- before, + after)"
echo "\$ psql -f $mig"
apply "$mig"
echo "exit=$?"
dump after1
echo "--- diff of every direct grant (grantee|relation|privilege)"
pm "$tmp/before.acl" "$tmp/after1.acl"
echo "--- diff of every direct column grant (grantee|relation.column|privilege)"
pm "$tmp/before.col" "$tmp/after1.col"
echo "--- diff of toolaah_app effective privileges (relation|privilege)"
pm "$tmp/before.app" "$tmp/after1.app"
echo "--- diff of toolaah_app column UPDATE on the three tables (has_column_privilege)"
pm "$tmp/before.appcol" "$tmp/after1.appcol"

echo
echo "# AC6: apply 0224 a second time; the dumps must not change"
echo "\$ psql -f $mig"
apply "$mig"
echo "exit=$?"
dump after2
for k in acl col app appcol; do
  cmp -s "$tmp/after1.$k" "$tmp/after2.$k" && echo "$k dump identical to the first post-0224 dump" ||
    diff "$tmp/after1.$k" "$tmp/after2.$k"
done

echo
echo "# Probes after 0224 (rolled back; only 42501 is a privilege refusal)"
echo "toolaah_app: relations in public with no privilege at all, and sequences without USAGE:"
on_db -Atc "$denied_sql" || true
probes

"${psql[@]}" -X -q -c "drop database $db"

echo
echo "# AC3: the raw_sql_invoice target"
echo "\$ ${inv[*]}"
"${inv[@]}" 2>&1 | grep -vE '^\s+(Compiling|Checking) '
echo "exit=${PIPESTATUS[0]}"

[[ ${SUITES:-1} == 0 ]] && exit 0
echo
echo "# AC7: the other Postgres suites (TOOLAAH_TEST_DB_URL ${TOOLAAH_TEST_DB_URL:+set}${TOOLAAH_TEST_DB_URL:-UNSET})"
# toolaah-read's g61_2_remainder_full_1e6 (10^6 cases) is excluded from the standard run with
# --skip g61_2_remainder_full, as its doc comment says.
for c in toolaah-do toolaah-notes toolaah-delivery toolaah-read; do
  skip=()
  [[ $c == toolaah-read ]] && skip=(--skip g61_2_remainder_full)
  echo "\$ cargo test -p $c --features postgres -- --include-ignored ${skip[*]}"
  cargo test -p "$c" --features postgres -- --include-ignored "${skip[@]}" 2>&1 | grep -E '^(test result|     Running|SKIP|error|failures)'
  echo "exit=${PIPESTATUS[0]}"
done
