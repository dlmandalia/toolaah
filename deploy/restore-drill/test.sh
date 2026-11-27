#!/usr/bin/env bash
# Tests for restore-drill.sh against fake pgbackrest, pg_ctl, psql, pg_isready and date.
# No real Postgres, pgBackRest, B2 or network. Usage: bash deploy/restore-drill/test.sh
# Prints PASS <name> or FAIL <name>: <why> per case and exits non-zero if any case fails.
set -uo pipefail

HERE=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
DRILL=$HERE/restore-drill.sh
ROOT=$(mktemp -d)
trap 'rm -rf -- "$ROOT"' EXIT

FAILED=0
ok() { printf 'PASS %s\n' "$1"; }
bad() {
  printf 'FAIL %s: %s\n' "$1" "$2"
  FAILED=1
}
verdict() { # name why
  if [[ -z $2 ]]; then ok "$1"; else bad "$1" "$2"; fi
}

ZW=restore_drill_errors_typed_zero_writes
MOCK=restore_drill_implements_port_against_mock
HASH=9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
LABEL=20261126-010000F_20261127-010000I
mapfile -t SECRET_VALUES < <(sed -n 's/^[^=#[]*=//p' "$HERE/fixtures/secret.conf")

# A fresh sandbox per case: fakes in bin/, fake state in state/, a fake protected dir,
# a fake repo, secret files, fixture config and references, and the call log.
new_sandbox() {
  S=$(mktemp -d "$ROOT/s.XXXXXX")
  mkdir -p "$S/bin" "$S/state/rows" "$S/protected/primary" "$S/protected/standby" \
    "$S/repo/backup/base/1" "$S/secrets" "$S/out"
  cp "$HERE"/fakes/* "$S/bin/"
  chmod 755 "$S/bin/"*
  local f
  for f in drill.conf ref-latest ref-pitr; do
    sed "s|@S@|$S|g" "$HERE/fixtures/$f.in" >"$S/$f"
  done
  cp "$HERE/fixtures/info.txt" "$S/state/info_out"
  echo 1795000000 >"$S/state/clock"
  echo "42|$HASH" >"$S/state/ledger"
  echo 0/3000060 >"$S/state/replay_lsn"
  echo 1200 >"$S/state/rows/orders"
  echo 4242 >"$S/state/rows/ledger_events"
  echo 16 >"$S/protected/primary/PG_VERSION"
  echo 16 >"$S/protected/standby/PG_VERSION"
  echo 16 >"$S/repo/backup/PG_VERSION"
  echo page >"$S/repo/backup/base/1/1259"
  printf '[global]\nrepo1-type=s3\n' >"$S/pgbackrest.conf"
  cp "$HERE/fixtures/secret.conf" "$S/secrets/b2.conf"
  chmod 600 "$S/secrets/b2.conf"
  chmod 700 "$S/secrets"
  : >"$S/calls.log"
}

set_key() { # file key value: replace the key's line
  local tmp=$1.tmp
  awk -v k="$2" -v line="$2=$3" 'index($0, k "=") == 1 { print line; next } { print }' "$1" >"$tmp"
  mv "$tmp" "$1"
}
add_line() { printf '%s\n' "$2" >>"$1"; }

args() { # latest|pitr|both
  local a=(--config "$S/drill.conf" --drill "$1" --summary "$S/out/summary.txt")
  [[ $1 != pitr ]] && a+=(--ref-latest "$S/ref-latest")
  [[ $1 != latest ]] && a+=(--ref-pitr "$S/ref-pitr")
  ARGS=("${a[@]}")
}

# Runs the drill with stray PG*/PGBACKREST_* values in the environment.
run() {
  (cd "$S" && PATH="$S/bin:$PATH" PGBACKREST_REPO1_PATH=/evil/repo PGHOST=evil.example \
    PGPORT=1 PGPASSWORD=hunter2 bash "$DRILL" "$@") >"$S.out" 2>"$S.err"
  RC=$?
  local v f
  for v in "${SECRET_VALUES[@]}"; do
    for f in "$S.out" "$S.err" "$S/calls.log" "$S/out/summary.txt"; do
      if [[ -f $f ]] && grep -qF -- "$v" "$f"; then
        bad "$ZW (no secret in output)" "secret value found in ${f##*/}"
      fi
    done
  done
}

# The call sequence, one word per call: isready, info, restore, start, stop, q:<query>.
# date calls are left out and repeated recovery polls count once.
kinds() {
  local tool a envs k out=()
  while IFS=$'\t' read -r tool a envs; do
    case $tool in
      date) continue ;;
      pg_isready) k=isready ;;
      pgbackrest | pg_ctl)
        k=${a% }
        k=${k##*[}
        k=${k%]}
        ;;
      psql)
        case $a in
          *pg_is_in_recovery*) k=q:recovery ;;
          *ledger_head*) k=q:ledger ;;
          *'count(*)'*) k=q:count ;;
          *pg_last_wal_replay_lsn*) k=q:lsn ;;
          *) k=q:other ;;
        esac
        ;;
      *) k=$tool ;;
    esac
    [[ $k == q:recovery && ${#out[@]} -gt 0 && ${out[-1]} == q:recovery ]] && continue
    out+=("$k")
  done <"$S/calls.log"
  echo "${out[*]}"
}

# Whole-sandbox listing (types, modes, contents) without the call log.
snap_all() {
  (cd "$S" && find . -path ./calls.log -prune -o -printf '%y %m %p\n' | sort &&
    find . -path ./calls.log -prune -o -type f -print0 | sort -z | xargs -0 -r sha256sum)
}
# Same, without the parts a late failure may change: fake state, the summary and the target.
snap_safe() {
  (cd "$S" && find . \( -path ./calls.log -o -path ./state -o -path ./out -o -path ./target \) -prune \
    -o -printf '%y %m %p\n' | sort &&
    find . \( -path ./calls.log -o -path ./state -o -path ./out -o -path ./target \) -prune \
      -o -type f -print0 | sort -z | xargs -0 -r sha256sum)
}

summary_has() { [[ -f $S/out/summary.txt ]] && grep -qx -- "$1" "$S/out/summary.txt"; }
summary_count() { if [[ -f $S/out/summary.txt ]]; then grep -cx -- "$1" "$S/out/summary.txt"; else echo 0; fi; }

# Codes 2-20: right code and reason, no later step, nothing written anywhere.
expect_early() { # label code reason calls -- drill args
  local label=$1 code=$2 reason=$3 want=$4 before after why=''
  shift 4
  before=$(snap_all)
  run "$@"
  after=$(snap_all)
  [[ $RC == "$code" ]] || why+="exit $RC, want $code; "
  grep -qF "restore-drill: $reason (exit $code) step=" "$S.err" || why+="no '$reason (exit $code)' line; "
  grep -qx 'target touched: no' "$S.err" || why+="no 'target touched: no'; "
  [[ $(kinds) == "$want" ]] || why+="calls [$(kinds)], want [$want]; "
  [[ $before == "$after" ]] || why+="sandbox changed; "
  [[ -e $S/out/summary.txt ]] && why+="summary written; "
  [[ -e $S/pwned ]] && why+="payload ran; "
  verdict "$ZW ($label)" "$why"
}

# Codes 21-24: right code and reason, no later step, only the target (removed again) and
# the summary changed.
expect_late() { # label code reason calls -- drill args
  local label=$1 code=$2 reason=$3 want=$4 before after why=''
  shift 4
  before=$(snap_safe)
  run "$@"
  after=$(snap_safe)
  [[ $RC == "$code" ]] || why+="exit $RC, want $code; "
  grep -qF "restore-drill: $reason (exit $code) step=" "$S.err" || why+="no '$reason (exit $code)' line; "
  grep -qx 'target touched: yes' "$S.err" || why+="no 'target touched: yes'; "
  [[ $(kinds) == "$want" ]] || why+="calls [$(kinds)], want [$want]; "
  [[ $before == "$after" ]] || why+="protected dir, repo, config or secrets changed; "
  [[ -e $S/target ]] && why+="target not removed; "
  summary_has result=fail || why+="summary lacks result=fail; "
  verdict "$ZW ($label)" "$why"
}

HAPPY_LATEST='isready info restore start q:recovery q:ledger q:count q:count q:lsn stop'
DRILL_CALLS='info restore start q:recovery q:ledger q:count q:count q:lsn stop'

# ---------------------------------------------------------------- AT-NFR-10-a
new_sandbox
args both
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
for step in info restore start recovery checks cleanup; do
  n=$(grep -cE "^step=$step seconds=[0-9]+$" "$S.out")
  [[ $n == 2 ]] || why+="step=$step lines: $n; "
done
[[ $(grep -cE '^drill=latest total_seconds=[0-9]+ result=pass$' "$S.out") == 1 ]] || why+="no latest total line; "
[[ $(grep -cE '^drill=pitr total_seconds=[0-9]+ result=pass$' "$S.out") == 1 ]] || why+="no pitr total line; "
[[ $(grep -m1 -oE '^drill=(latest|pitr) total' "$S.out") == 'drill=latest total' ]] || why+="latest did not run first; "
[[ $(summary_count check_rto=pass) == 2 ]] || why+="check_rto=pass not in both blocks; "
[[ $(grep -c '^drill=' "$S/out/summary.txt" 2>/dev/null) == 2 ]] || why+="summary blocks != 2; "
[[ $(kinds) == "isready $DRILL_CALLS $DRILL_CALLS" ]] || why+="calls [$(kinds)]; "
verdict "AT-NFR-10-a (both drills pass within RTO)" "$why"

new_sandbox
echo 1801 >"$S/state/jump_on_ledger"
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 33 ]] || why+="exit $RC, want 33; "
grep -qF 'restore-drill: CHECK_RTO (exit 33) step=checks' "$S.err" || why+="no CHECK_RTO line; "
summary_has check_rto=fail || why+="no check_rto=fail; "
summary_has check_ledger=pass || why+="other checks not recorded; "
summary_has result=fail || why+="no result=fail; "
grep -qE '^drill=latest total_seconds=18[0-9][0-9] result=fail$' "$S.out" || why+="no failing total line; "
verdict "AT-NFR-10-a (clock jump 1801 s fails RTO)" "$why"

# ---------------------------------------------------------------- AT-NFR-8-a
acked_case() { # replay flush want(pass|fail)
  new_sandbox
  echo "$1" >"$S/state/replay_lsn"
  set_key "$S/ref-latest" flush_lsn "$2"
  args latest
  run "${ARGS[@]}"
  local why=''
  if [[ $3 == pass ]]; then
    [[ $RC == 0 ]] || why+="exit $RC, want 0; "
    summary_has check_acked=pass || why+="no check_acked=pass; "
  else
    [[ $RC == 32 ]] || why+="exit $RC, want 32; "
    grep -qF 'restore-drill: CHECK_ACKED (exit 32) step=checks' "$S.err" || why+="no CHECK_ACKED line; "
    summary_has check_acked=fail || why+="no check_acked=fail; "
  fi
  summary_has "actual_replay_lsn=$1" || why+="actual_replay_lsn not recorded; "
  summary_has "expected_flush_lsn=$2" || why+="expected_flush_lsn not recorded; "
  verdict "AT-NFR-8-a (replay $1 vs flush $2: $3)" "$why"
}
acked_case 0/3000060 0/3000060 pass
acked_case 0/3000061 0/3000060 pass
acked_case 0/A0000000 0/9FFFFFFF pass
acked_case 0/a0000000 0/9FFFFFFF pass
acked_case 1/0 0/FFFFFFFF pass
acked_case 0/10000000 0/9FFFFFF pass
acked_case 10/0 9/FFFFFFFF pass
acked_case 0/305FFFF 0/3000060 pass
acked_case 0/9FFFFFFF 0/A0000000 fail
acked_case 0/9FFFFFF 0/10000000 fail
acked_case 0/FFFFFFFF 1/0 fail
acked_case 0/300005F 0/3000060 fail

# ---------------------------------------------------------------- AT-NFR-18-a
new_sandbox
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
for kv in check_ledger=pass check_rows=pass check_acked=pass check_rto=pass result=pass \
  expected_last_seq=42 actual_last_seq=42 "expected_last_hash=$HASH" "actual_last_hash=$HASH" \
  rows_orders_expected=1200 rows_orders_actual=1200 rows_ledger_events_expected=4242 \
  rows_ledger_events_actual=4242 "backup_label=$LABEL" recovery_target=end-of-wal drill=latest; do
  summary_has "$kv" || why+="no $kv; "
done
verdict "AT-NFR-18-a (ledger and rows match)" "$why"

ledger_case() { # label state_ledger code check_key
  new_sandbox
  echo "$2" >"$S/state/ledger"
  args latest
  run "${ARGS[@]}"
  local why=''
  [[ $RC == 30 ]] || why+="exit $RC, want 30; "
  grep -qF 'restore-drill: CHECK_LEDGER (exit 30) step=checks' "$S.err" || why+="no CHECK_LEDGER line; "
  summary_has check_ledger=fail || why+="no check_ledger=fail; "
  summary_has check_rows=pass || why+="rows check not recorded; "
  summary_has check_acked=pass || why+="acked check not recorded; "
  summary_has result=fail || why+="no result=fail; "
  [[ -e $S/target ]] && why+="target not removed; "
  verdict "AT-NFR-18-a ($1)" "$why"
}
ledger_case 'hash differs' "42|${HASH%?}9"
ledger_case 'seq differs' "41|$HASH"

new_sandbox
echo 1201 >"$S/state/rows/orders"
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 31 ]] || why+="exit $RC, want 31; "
grep -qF 'restore-drill: CHECK_ROWS (exit 31) step=checks' "$S.err" || why+="no CHECK_ROWS line; "
summary_has check_rows=fail || why+="no check_rows=fail; "
summary_has rows_orders_actual=1201 || why+="no rows_orders_actual=1201; "
summary_has check_ledger=pass || why+="ledger check not recorded; "
verdict "AT-NFR-18-a (table count off by one)" "$why"

new_sandbox
rm "$S/state/rows/ledger_events"
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 31 ]] || why+="exit $RC, want 31; "
grep -qF 'restore-drill: CHECK_ROWS (exit 31) step=checks' "$S.err" || why+="no CHECK_ROWS line; "
summary_has check_rows=fail || why+="no check_rows=fail; "
summary_has rows_ledger_events_actual=missing || why+="missing table not recorded; "
verdict "AT-NFR-18-a (referenced table missing)" "$why"

# ---------------------------------------------------------------- port against mock
new_sandbox
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
[[ $(kinds) == "$HAPPY_LATEST" ]] || why+="calls [$(kinds)], want [$HAPPY_LATEST]; "
verdict "$MOCK (latest call order)" "$why"

why=''
restore_line=$(grep -P '^pgbackrest\t.*\[restore\] \t' "$S/calls.log")
for a in "--config=$S/pgbackrest.conf" "--config-include-path=$S/secrets" --stanza=toolaah \
  "--pg1-path=$S/target" "--set=$LABEL" --archive-mode=off --type=default; do
  [[ $restore_line == *"[$a]"* ]] || why+="restore lacks $a; "
done
info_line=$(grep -P '^pgbackrest\t.*\[info\] \t' "$S/calls.log")
for a in "--config=$S/pgbackrest.conf" "--config-include-path=$S/secrets" --stanza=toolaah; do
  [[ $info_line == *"[$a]"* ]] || why+="info lacks $a; "
done
others=$(grep -P '^pgbackrest\t' "$S/calls.log" | grep -vP '\[(info|restore)\] \t')
[[ -z $others ]] && [[ $(grep -cP '^pgbackrest\t' "$S/calls.log") == 2 ]] || why+="pgbackrest command other than info/restore; "
verdict "$MOCK (pgbackrest info and restore arguments)" "$why"

why=''
start_line=$(grep -P '^pg_ctl\t.*\[start\] \t' "$S/calls.log")
[[ $start_line == *"[-D] [$S/target]"* ]] || why+="start lacks -D target; "
[[ $start_line == *"[-w]"* ]] || why+="start lacks -w; "
sock=$(grep -oP "unix_socket_directories='\K[^']*" <<<"$start_line")
for o in "port=6543" "listen_addresses=''" "unix_socket_directories='" "archive_mode=off" \
  "synchronous_standby_names=''" "primary_conninfo=''" "hba_file='$sock/"; do
  [[ $start_line == *"$o"* ]] || why+="start lacks $o; "
done
[[ -n $sock && $sock != "$S/target"* ]] || why+="socket dir missing or inside target; "
[[ -n $sock && ! -e $sock ]] || why+="socket dir not removed; "
stop_line=$(grep -P '^pg_ctl\t.*\[stop\] \t' "$S/calls.log")
[[ $stop_line == *"[-D] [$S/target]"* && $stop_line == *"[-m] [fast]"* ]] || why+="stop is not -D target -m fast; "
[[ -e $S/target ]] && why+="target not removed; "
verdict "$MOCK (pg_ctl start isolation options and stop)" "$why"

why=''
for q in "select pg_is_in_recovery()" "select last_seq, encode(last_hash,'hex') from ledger_head where id = 1" \
  "select count(*) from orders" "select count(*) from ledger_events" "select pg_last_wal_replay_lsn()"; do
  grep -qF -- "[-X] [-A] [-t] [-v] [ON_ERROR_STOP=1] [-h] [$sock] [-p] [6543] [-U] [toolaah_drill] [-d] [toolaah] [-c] [$q]" \
    "$S/calls.log" || why+="no psql call for: $q; "
done
verdict "$MOCK (psql queries over the private socket)" "$why"

why=''
grep -vqP '\tenv=$' "$S/calls.log" && why+="a fake received PG*/PGBACKREST_* variables: $(grep -vP '\tenv=$' "$S/calls.log" | head -1); "
grep -qE 'evil|hunter2' "$S/calls.log" "$S.out" "$S.err" && why+="stray env value reached a tool; "
verdict "$MOCK (no PG*/PGBACKREST_* env reaches tools)" "$why"

new_sandbox
args pitr
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
[[ $(kinds) == "isready $DRILL_CALLS" ]] || why+="calls [$(kinds)]; "
restore_line=$(grep -P '^pgbackrest\t.*\[restore\] \t' "$S/calls.log")
for a in "--set=$LABEL" --archive-mode=off --type=name --target=drill_mark_20261127 --target-action=promote; do
  [[ $restore_line == *"[$a]"* ]] || why+="restore lacks $a; "
done
[[ $restore_line == *'[--type=default]'* ]] && why+="pitr restore uses --type=default; "
summary_has recovery_target=name:drill_mark_20261127 || why+="no recovery_target=name:...; "
verdict "$MOCK (pitr restore arguments)" "$why"

new_sandbox
args latest
run "${ARGS[@]}" --keep
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
[[ $(kinds) == "$HAPPY_LATEST" ]] || why+="calls [$(kinds)]; "
[[ -f $S/target/.toolaah-restore-drill && -f $S/target/PG_VERSION ]] || why+="kept target missing marker or data; "
[[ -e $S/target/postmaster.pid ]] && why+="kept instance still running; "
[[ $(stat -c %a "$S/target" 2>/dev/null) == 700 ]] || why+="target mode is not 700; "
verdict "$MOCK (--keep stops the instance and keeps the marked target)" "$why"

: >"$S/calls.log"
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
[[ $(kinds) == "$HAPPY_LATEST" ]] || why+="calls [$(kinds)]; "
[[ -e $S/target ]] && why+="target not removed; "
verdict "$MOCK (re-run over a kept marked target)" "$why"

# ---------------------------------------------------------------- typed errors, zero writes
new_sandbox
args latest
expect_early 'bad argument' 2 USAGE '' "${ARGS[@]}" --bogus

new_sandbox
expect_early 'missing --ref-latest' 2 USAGE '' --config "$S/drill.conf" --drill latest --summary "$S/out/summary.txt"

new_sandbox
args latest
ARGS[1]=$S/nope.conf
expect_early 'missing config' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
add_line "$S/drill.conf" colour=blue
args latest
expect_early 'unknown key' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
add_line "$S/drill.conf" stanza=toolaah
args latest
expect_early 'duplicate key' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
set_key "$S/drill.conf" stanza 'bad name'
args latest
expect_early 'stanza with a space' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
set_key "$S/drill.conf" target_dir relative/target
args latest
expect_early 'relative path' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
set_key "$S/ref-latest" ledger_last_hash XYZ
args latest
expect_early 'reference with a bad hash' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
sed -i '/^target_name=/d' "$S/ref-pitr"
args pitr
expect_early 'pitr reference without target_name' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
set_key "$S/drill.conf" db_name "\$(touch $S/pwned)"
args latest
expect_early 'config $(...) payload rejected' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
set_key "$S/drill.conf" stanza "\`touch $S/pwned\`"
args latest
expect_early 'config backtick payload rejected' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
set_key "$S/ref-pitr" target_name "\$(touch $S/pwned)"
args pitr
expect_early 'reference $(...) payload rejected' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
add_line "$S/ref-latest" "rows.\`touch $S/pwned\`=1"
args latest
expect_early 'reference backtick table rejected' 10 CONFIG '' "${ARGS[@]}"

new_sandbox
rm -r "$S/secrets"
args latest
expect_early 'missing secret_dir' 11 SECRET '' "${ARGS[@]}"

new_sandbox
chmod 644 "$S/secrets/b2.conf"
args latest
expect_early 'secret file mode 644' 11 SECRET '' "${ARGS[@]}"

new_sandbox
: >"$S/secrets/b2.conf"
args latest
expect_early 'empty secret file' 11 SECRET '' "${ARGS[@]}"

new_sandbox
chmod 750 "$S/secrets"
args latest
expect_early 'secret dir group-accessible' 11 SECRET '' "${ARGS[@]}"

new_sandbox
set_key "$S/drill.conf" target_dir "$S/protected/primary"
args latest
expect_early 'target equal to a protected dir' 12 UNSAFE_TARGET '' "${ARGS[@]}"

new_sandbox
ln -s "$S/protected/standby" "$S/link"
set_key "$S/drill.conf" target_dir "$S/link/drill"
args latest
expect_early 'target inside a protected dir via a symlink' 12 UNSAFE_TARGET '' "${ARGS[@]}"

new_sandbox
set_key "$S/drill.conf" target_dir "$S/protected/../protected"
args latest
expect_early 'target containing protected dirs via ..' 12 UNSAFE_TARGET '' "${ARGS[@]}"

new_sandbox
set_key "$S/drill.conf" target_port 5433
args latest
expect_early 'target port protected' 12 UNSAFE_TARGET '' "${ARGS[@]}"

new_sandbox
mkdir "$S/target"
echo data >"$S/target/somefile"
args latest
expect_early 'non-empty unmarked target dir' 12 UNSAFE_TARGET '' "${ARGS[@]}"

new_sandbox
mkdir "$S/target"
echo 4242 >"$S/target/postmaster.pid"
args latest
expect_early 'unmarked target with postmaster.pid' 12 UNSAFE_TARGET '' "${ARGS[@]}"

new_sandbox
echo 0 >"$S/state/isready_exit"
args latest
expect_early 'server already on the port' 12 UNSAFE_TARGET isready "${ARGS[@]}"

new_sandbox
echo 1 >"$S/state/isready_exit"
args latest
expect_early 'server rejecting on the port' 12 UNSAFE_TARGET isready "${ARGS[@]}"

new_sandbox
rm "$S/bin/pgbackrest"
args latest
expect_early 'missing pgbackrest_bin' 13 TOOL_MISSING '' "${ARGS[@]}"

new_sandbox
chmod 644 "$S/bin/psql"
args latest
expect_early 'psql not executable' 13 TOOL_MISSING '' "${ARGS[@]}"

new_sandbox
cp "$HERE/fixtures/info-empty.txt" "$S/state/info_out"
args latest
expect_early 'info with no backup' 20 NO_BACKUP 'isready info' "${ARGS[@]}"

new_sandbox
echo 1 >"$S/state/info_exit"
args latest
expect_early 'info fails' 20 NO_BACKUP 'isready info' "${ARGS[@]}"

new_sandbox
echo 1 >"$S/state/restore_exit"
args latest
expect_late 'restore exits 1' 21 RESTORE_FAILED 'isready info restore' "${ARGS[@]}"

new_sandbox
echo die >"$S/state/recovery_mode"
args pitr
expect_late 'pitr instance dies in recovery' 22 TARGET_UNREACHABLE 'isready info restore start q:recovery stop' "${ARGS[@]}"

new_sandbox
echo 1 >"$S/state/start_exit"
args pitr
expect_late 'pitr instance fails to start' 22 TARGET_UNREACHABLE 'isready info restore start stop' "${ARGS[@]}"

new_sandbox
echo 1 >"$S/state/start_exit"
args latest
expect_late 'latest instance fails to start' 23 START_FAILED 'isready info restore start stop' "${ARGS[@]}"

new_sandbox
echo die >"$S/state/recovery_mode"
args latest
expect_late 'latest instance dies in recovery' 23 START_FAILED 'isready info restore start q:recovery stop' "${ARGS[@]}"

new_sandbox
echo forever >"$S/state/recovery_mode"
args latest
expect_late 'still in recovery at budget end' 24 STILL_IN_RECOVERY 'isready info restore start q:recovery stop' "${ARGS[@]}"

new_sandbox
echo 1 >"$S/state/restore_exit"
args both
expect_late 'both: latest fails, pitr never runs' 21 RESTORE_FAILED 'isready info restore' "${ARGS[@]}"

new_sandbox
echo once >"$S/state/recovery_mode"
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
[[ $(grep -cF '[select pg_is_in_recovery()]' "$S/calls.log") == 2 ]] || why+="recovery not polled until f; "
verdict "$ZW (recovery polled until it ends)" "$why"

new_sandbox
set_key "$S/drill.conf" target_dir "$S/target-\$(touch pwned)\`touch pwned\`"
add_line "$S/drill.conf" "# \$(touch $S/pwned)"
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
[[ -e $S/pwned ]] && why+="payload ran; "
grep -qF "[--pg1-path=$S/target-\$(touch pwned)\`touch pwned\`]" "$S/calls.log" || why+="path not passed literally; "
verdict "$ZW (payload in a path is a literal)" "$why"

new_sandbox
add_line "$S/drill.conf" "# comment line"
add_line "$S/drill.conf" ""
args latest
run "${ARGS[@]}"
why=''
[[ $RC == 0 ]] || why+="exit $RC; "
verdict "$ZW (comments and blank lines are allowed)" "$why"

exit "$FAILED"
