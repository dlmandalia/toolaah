#!/usr/bin/env bash
# Restore drill: restore the latest pgBackRest backup to the end of WAL and/or one PITR to a
# named restore point onto a throwaway local Postgres, then check ledger, rows, acked LSN and RTO.
# See README.md for usage, config keys, the reference format and the exit codes.
set -euo pipefail

readonly MARKER=.toolaah-restore-drill
readonly RTO_BUDGET=1800
readonly CONFIG_KEYS=(stanza pgbackrest_bin pgbackrest_config secret_dir pg_bin_dir target_dir
  target_port db_name db_user protected_data_dirs protected_ports)
readonly NAME_RE='^[A-Za-z_][A-Za-z0-9_-]{0,62}$'
readonly UINT_RE='^(0|[1-9][0-9]*)$'
readonly LSN_RE='^[0-9A-Fa-f]{1,8}/[0-9A-Fa-f]{1,8}$'

TOUCHED=no   # yes once the throwaway target may have been changed
DRILL=''     # drill in progress (latest|pitr)
STEP=''      # step in progress and its start time
STEP_T0=0
T0=0         # start of the info step: the RTO clock
END_T=''     # end of the checks step
STARTED=no   # pg_ctl start was called and no stop since
SOCK=''      # private socket dir (mktemp), removed at cleanup
LAST=no      # this drill is the last one of the run
SUMMARY_STARTED=no
declare -A KV SUM REF_LATEST REF_PITR
SUM_KEYS=()

# ---------------------------------------------------------------- helpers

die() { # reason code step detail
  if [[ $TOUCHED == yes && -n $DRILL ]]; then
    finish_drill fail
  fi
  printf 'restore-drill: %s (exit %d) step=%s: %s\n' "$1" "$2" "$3" "$4" >&2
  printf 'target touched: %s\n' "$TOUCHED" >&2
  exit "$2"
}

# Every tool runs with an empty environment plus PATH, HOME and LC_ALL, so no stray
# libpq or pgBackRest variable can redirect it.
tool() { env -i PATH="$PATH" HOME="${HOME:-/}" LC_ALL=C "$@"; }

now() { tool date +%s; }

sum() { # key value
  [[ -v SUM[$1] ]] || SUM_KEYS+=("$1")
  SUM[$1]=$2
}

step_begin() {
  STEP=$1
  STEP_T0=$(now)
}

step_end() {
  local s=$(($(now) - STEP_T0))
  sum "step_${STEP}_seconds" "$s"
  echo "step=$STEP seconds=$s"
  STEP=''
}

# Parses key=value lines into KV. Never sources or evaluates the file.
parse_kv() { # file what
  local file=$1 what=$2 line key val n=0
  KV=()
  [[ -f $file && -r $file ]] || die CONFIG 10 "$what" "cannot read $what file"
  while IFS= read -r line || [[ -n $line ]]; do
    n=$((n + 1))
    [[ $line =~ ^[[:space:]]*(#.*)?$ ]] && continue
    [[ $line == *=* ]] || die CONFIG 10 "$what" "line $n: expected key=value"
    key=${line%%=*}
    val=${line#*=}
    [[ $key =~ ^[a-z_][a-z0-9_.]*$ ]] || die CONFIG 10 "$what" "line $n: invalid key"
    [[ -v KV[$key] ]] && die CONFIG 10 "$what" "line $n: duplicate key $key"
    [[ $val == *[[:cntrl:]]* ]] && die CONFIG 10 "$what" "line $n: control character in $key"
    KV[$key]=$val
  done <"$file"
}

abs_path() { # key value -> resolved path in REPLY
  [[ $2 == /* ]] || die CONFIG 10 config "$1 must be an absolute path"
  REPLY=$(realpath -m -- "$2")
}

# LSN "hi/lo" -> one comparable integer (both halves numeric).
lsn_num() { # lsn
  local hi=${1%/*} lo=${1#*/}
  echo $(((16#$hi << 32) + 16#$lo))
}

# ---------------------------------------------------------------- arguments

CONFIG='' MODE='' REF_LATEST_FILE='' REF_PITR_FILE='' SUMMARY='' KEEP=no
declare -A SEEN
while (($#)); do
  opt=$1
  case $opt in
    --config | --drill | --ref-latest | --ref-pitr | --summary)
      (($# >= 2)) || die USAGE 2 args "$opt needs a value"
      [[ -v SEEN[$opt] ]] && die USAGE 2 args "$opt given twice"
      SEEN[$opt]=1
      case $opt in
        --config) CONFIG=$2 ;;
        --drill) MODE=$2 ;;
        --ref-latest) REF_LATEST_FILE=$2 ;;
        --ref-pitr) REF_PITR_FILE=$2 ;;
        --summary) SUMMARY=$2 ;;
      esac
      shift 2
      ;;
    --keep)
      [[ $KEEP == yes ]] && die USAGE 2 args "--keep given twice"
      KEEP=yes
      shift
      ;;
    *) die USAGE 2 args "unknown argument" ;;
  esac
done
[[ -n $CONFIG ]] || die USAGE 2 args "--config is required"
case $MODE in
  latest) DRILLS=(latest) ;;
  pitr) DRILLS=(pitr) ;;
  both) DRILLS=(latest pitr) ;;
  *) die USAGE 2 args "--drill must be latest, pitr or both" ;;
esac
[[ $MODE == pitr || -n $REF_LATEST_FILE ]] || die USAGE 2 args "--ref-latest is required for --drill $MODE"
[[ $MODE == latest || -n $REF_PITR_FILE ]] || die USAGE 2 args "--ref-pitr is required for --drill $MODE"
SUMMARY=${SUMMARY:-./restore-drill-summary.txt}
[[ -d $(dirname -- "$SUMMARY") ]] || die USAGE 2 args "summary directory does not exist"

# ---------------------------------------------------------------- config

parse_kv "$CONFIG" config
for key in "${!KV[@]}"; do
  [[ " ${CONFIG_KEYS[*]} " == *" $key "* ]] || die CONFIG 10 config "unknown key $key"
done
for key in "${CONFIG_KEYS[@]}"; do
  [[ -v KV[$key] ]] || die CONFIG 10 config "missing key $key"
done
for key in stanza db_name db_user; do
  [[ ${KV[$key]} =~ $NAME_RE ]] || die CONFIG 10 config "invalid $key"
done
STANZA=${KV[stanza]} DB_NAME=${KV[db_name]} DB_USER=${KV[db_user]}
abs_path pgbackrest_bin "${KV[pgbackrest_bin]}" && BACKREST_BIN=$REPLY
abs_path pgbackrest_config "${KV[pgbackrest_config]}" && BACKREST_CONF=$REPLY
abs_path secret_dir "${KV[secret_dir]}" && SECRET_DIR=$REPLY
abs_path pg_bin_dir "${KV[pg_bin_dir]}" && BIN_DIR=$REPLY
abs_path target_dir "${KV[target_dir]}" && T=$REPLY
[[ ${KV[target_port]} =~ ^[0-9]{1,5}$ ]] && ((10#${KV[target_port]} >= 1024 && 10#${KV[target_port]} <= 65535)) ||
  die CONFIG 10 config "target_port must be an integer 1024-65535"
PORT=$((10#${KV[target_port]}))
IFS=, read -ra PROT_DIRS_RAW <<<"${KV[protected_data_dirs]}"
((${#PROT_DIRS_RAW[@]})) || die CONFIG 10 config "protected_data_dirs needs at least one entry"
PROT_DIRS=()
for d in "${PROT_DIRS_RAW[@]}"; do
  abs_path protected_data_dirs "$d"
  PROT_DIRS+=("$REPLY")
done
[[ ${KV[protected_data_dirs]} == *, ]] && die CONFIG 10 config "protected_data_dirs has an empty entry"
IFS=, read -ra PROT_PORTS_RAW <<<"${KV[protected_ports]}"
((${#PROT_PORTS_RAW[@]})) || die CONFIG 10 config "protected_ports needs at least one entry"
[[ ${KV[protected_ports]} == *, ]] && die CONFIG 10 config "protected_ports has an empty entry"
PROT_PORTS=()
for p in "${PROT_PORTS_RAW[@]}"; do
  [[ $p =~ ^[0-9]{1,5}$ ]] && ((10#$p >= 1 && 10#$p <= 65535)) || die CONFIG 10 config "invalid port in protected_ports"
  PROT_PORTS+=($((10#$p)))
done

# ---------------------------------------------------------------- references

load_ref() { # drill file
  local drill=$1 key
  parse_kv "$2" "ref-$drill"
  for key in "${!KV[@]}"; do
    case $key in
      ledger_last_seq | ledger_last_hash | flush_lsn | target_name) ;;
      rows.*) [[ ${key#rows.} =~ ^[a-z_][a-z0-9_]*$ ]] || die CONFIG 10 "ref-$drill" "invalid table name" ;;
      *) die CONFIG 10 "ref-$drill" "unknown key $key" ;;
    esac
  done
  [[ ${KV[ledger_last_seq]-} =~ $UINT_RE ]] || die CONFIG 10 "ref-$drill" "ledger_last_seq missing or invalid"
  [[ ${KV[ledger_last_hash]-} =~ ^[0-9a-f]{64}$ ]] || die CONFIG 10 "ref-$drill" "ledger_last_hash missing or invalid"
  [[ ${KV[flush_lsn]-} =~ $LSN_RE ]] || die CONFIG 10 "ref-$drill" "flush_lsn missing or invalid"
  local rows=0
  for key in "${!KV[@]}"; do
    if [[ $key == rows.* ]]; then
      [[ ${KV[$key]} =~ $UINT_RE ]] || die CONFIG 10 "ref-$drill" "invalid count for $key"
      rows=$((rows + 1))
    fi
  done
  ((rows > 0)) || die CONFIG 10 "ref-$drill" "needs at least one rows.<table> key"
  if [[ $drill == pitr ]]; then
    [[ ${KV[target_name]-} =~ ^[A-Za-z0-9_.:-]{1,63}$ ]] || die CONFIG 10 "ref-$drill" "target_name missing or invalid"
  elif [[ -v KV[target_name] ]]; then
    [[ ${KV[target_name]} =~ ^[A-Za-z0-9_.:-]{1,63}$ ]] || die CONFIG 10 "ref-$drill" "invalid target_name"
  fi
  for key in "${!KV[@]}"; do
    if [[ $drill == latest ]]; then REF_LATEST[$key]=${KV[$key]}; else REF_PITR[$key]=${KV[$key]}; fi
  done
}
[[ $MODE == pitr ]] || load_ref latest "$REF_LATEST_FILE"
[[ $MODE == latest ]] || load_ref pitr "$REF_PITR_FILE"

# ---------------------------------------------------------------- secrets (never read)

mode_private() { # path: no group or other permission bits
  local m
  m=$(stat -c %a -- "$1") && (((8#$m & 8#077) == 0))
}
[[ -d $SECRET_DIR ]] || die SECRET 11 secret "secret_dir missing or not a directory"
mode_private "$SECRET_DIR" || die SECRET 11 secret "secret_dir is group- or world-accessible"
shopt -s nullglob
SECRET_FILES=("$SECRET_DIR"/*.conf)
shopt -u nullglob
((${#SECRET_FILES[@]})) || die SECRET 11 secret "secret_dir has no *.conf file"
for f in "${SECRET_FILES[@]}"; do
  [[ -f $f && -s $f ]] || die SECRET 11 secret "secret file ${f##*/} missing or empty"
  mode_private "$f" || die SECRET 11 secret "secret file ${f##*/} is group- or world-accessible"
done

# ---------------------------------------------------------------- target safety

for p in "${PROT_DIRS[@]}"; do
  if [[ $T == "$p" || $p == / || $T == / || $T == "$p"/* || $p == "$T"/* ]]; then
    die UNSAFE_TARGET 12 safety "target_dir overlaps a protected data dir"
  fi
done
for p in "${PROT_PORTS[@]}"; do
  ((p != PORT)) || die UNSAFE_TARGET 12 safety "target_port is a protected port"
done
[[ -d $(dirname -- "$T") ]] || die UNSAFE_TARGET 12 safety "parent of target_dir does not exist"
if [[ -e $T || -L $T ]]; then
  [[ -d $T ]] || die UNSAFE_TARGET 12 safety "target_dir exists and is not a directory"
  if [[ ! -f $T/$MARKER ]]; then
    [[ -e $T/postmaster.pid ]] && die UNSAFE_TARGET 12 safety "target_dir has postmaster.pid and no drill marker"
    [[ -z $(ls -A -- "$T") ]] || die UNSAFE_TARGET 12 safety "target_dir is not empty and has no drill marker"
  fi
fi

# ---------------------------------------------------------------- tools

[[ -f $BACKREST_BIN && -x $BACKREST_BIN ]] || die TOOL_MISSING 13 tools "pgbackrest_bin missing or not executable"
for t in pg_ctl psql pg_isready; do
  [[ -f $BIN_DIR/$t && -x $BIN_DIR/$t ]] || die TOOL_MISSING 13 tools "$t missing or not executable in pg_bin_dir"
done

# A server answering on the port is refused unless it is a drill instance of the marked target.
if tool "$BIN_DIR/pg_isready" -q -h /var/run/postgresql,/tmp,localhost -p "$PORT"; then rc=0; else rc=$?; fi
case $rc in
  2) ;;
  0 | 1)
    if [[ ! -f $T/$MARKER || ! -f $T/postmaster.pid ]] || [[ $(sed -n 4p -- "$T/postmaster.pid") != "$PORT" ]]; then
      die UNSAFE_TARGET 12 safety "a server is already running on target_port"
    fi
    ;;
  *) die UNSAFE_TARGET 12 safety "cannot tell whether target_port is free" ;;
esac

# ---------------------------------------------------------------- drill

BR_ARGS=(--config="$BACKREST_CONF" --config-include-path="$SECRET_DIR" --stanza="$STANZA")

psql_q() { # sql
  tool "$BIN_DIR/psql" -X -A -t -v ON_ERROR_STOP=1 -h "$SOCK" -p "$PORT" -U "$DB_USER" -d "$DB_NAME" -c "$1"
}

wipe_target() {
  if [[ -f $T/$MARKER ]]; then
    rm -rf -- "$T"
  fi
}

cleanup() {
  if [[ $STARTED == yes ]]; then
    tool "$BIN_DIR/pg_ctl" -D "$T" -m fast stop >&2 || true
    STARTED=no
  fi
  if [[ $KEEP == no || $LAST == no ]]; then
    wipe_target || true
  fi
  if [[ -n $SOCK ]]; then
    rm -rf -- "$SOCK" || true
    SOCK=''
  fi
}

write_summary() {
  local k
  {
    for k in "${SUM_KEYS[@]}"; do
      printf '%s=%s\n' "$k" "${SUM[$k]}"
    done
  } >>"$SUMMARY"
}

finish_drill() { # pass|fail
  local result=$1 end
  [[ $result == fail ]] && LAST=yes
  end=${END_T:-$(now)}
  [[ -n $STEP ]] && step_end
  sum total_seconds $((end - T0))
  step_begin cleanup
  cleanup
  step_end
  sum result "$result"
  if [[ $SUMMARY_STARTED == no ]]; then
    : >"$SUMMARY"
    SUMMARY_STARTED=yes
  fi
  write_summary
  echo "drill=$DRILL total_seconds=${SUM[total_seconds]} result=$result"
  DRILL=''
}

# An unexpected error mid-drill still stops the instance and removes the marked target.
on_exit() {
  if [[ $TOUCHED == yes && -n $DRILL ]]; then
    cleanup >/dev/null 2>&1 || true
  fi
}
trap on_exit EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

run_drill() { # latest|pitr
  local d=$1 out line label='' tok target_name='' started k t v
  local refname=REF_LATEST
  [[ $d == pitr ]] && refname=REF_PITR
  local -n ref=$refname
  DRILL=$d END_T='' SUM=() SUM_KEYS=()
  [[ $d == pitr ]] && target_name=${ref[target_name]}

  sum drill "$d"
  sum backup_label ''
  if [[ $d == pitr ]]; then sum recovery_target "name:$target_name"; else sum recovery_target end-of-wal; fi
  started=$(tool date -u +%Y-%m-%dT%H:%M:%SZ)
  sum started_utc "$started"
  echo "drill=$d started_utc=$started"
  for k in check_ledger check_rows check_acked check_rto; do sum "$k" skipped; done
  sum expected_last_seq "${ref[ledger_last_seq]}"
  sum actual_last_seq ''
  sum expected_last_hash "${ref[ledger_last_hash]}"
  sum actual_last_hash ''
  sum expected_flush_lsn "${ref[flush_lsn]}"
  sum actual_replay_lsn ''
  for k in $(printf '%s\n' "${!ref[@]}" | sort); do
    if [[ $k == rows.* ]]; then
      sum "rows_${k#rows.}_expected" "${ref[$k]}"
      sum "rows_${k#rows.}_actual" ''
    fi
  done

  # info: the newest backup label is the last token of the last "backup: <label>" line.
  T0=$(now)
  step_begin info
  out=$(tool "$BACKREST_BIN" "${BR_ARGS[@]}" info) || die NO_BACKUP 20 info "repository info failed"
  while IFS= read -r line; do
    if [[ $line =~ (^|[[:space:]])backup:[[:space:]]+[^[:space:]] ]]; then
      read -ra tok <<<"$line"
      label=${tok[-1]}
    fi
  done <<<"$out"
  [[ $label =~ ^[A-Za-z0-9_.-]+$ ]] || die NO_BACKUP 20 info "no backup found in the repository"
  sum backup_label "$label"
  step_end

  # The target is created (mode 700, with the marker) only now, after every preflight check.
  if [[ -e $T && ! -f $T/$MARKER ]]; then
    die UNSAFE_TARGET 12 safety "target_dir appeared without a drill marker"
  fi
  TOUCHED=yes
  if [[ -e $T ]]; then
    if [[ -f $T/postmaster.pid ]]; then
      tool "$BIN_DIR/pg_ctl" -D "$T" -m fast stop >&2 || true
    fi
    wipe_target
  fi
  mkdir -m 700 -- "$T"
  : >"$T/$MARKER"
  SOCK=$(mktemp -d /tmp/restore-drill.XXXXXX)
  [[ $SOCK =~ ^/tmp/restore-drill\.[A-Za-z0-9]+$ ]] || die RESTORE_FAILED 21 restore "unexpected socket dir name"
  printf 'local all all trust\n' >"$SOCK/pg_hba.conf"

  step_begin restore
  local rargs=(--pg1-path="$T" --set="$label" --archive-mode=off)
  if [[ $d == pitr ]]; then
    rargs+=(--type=name --target="$target_name" --target-action=promote)
  else
    rargs+=(--type=default)
  fi
  tool "$BACKREST_BIN" "${BR_ARGS[@]}" "${rargs[@]}" restore >&2 || die RESTORE_FAILED 21 restore "restore exited non-zero"
  step_end

  local died_reason=START_FAILED died_code=23
  [[ $d == pitr ]] && died_reason=TARGET_UNREACHABLE died_code=22

  # start: isolated from the repo, the primary, the standby and the network.
  step_begin start
  local opts="-c port=$PORT -c listen_addresses='' -c unix_socket_directories='$SOCK'"
  opts+=" -c archive_mode=off -c synchronous_standby_names='' -c primary_conninfo=''"
  opts+=" -c hba_file='$SOCK/pg_hba.conf'"
  local left=$((RTO_BUDGET - ($(now) - T0)))
  ((left > 0)) || left=1
  STARTED=yes
  tool "$BIN_DIR/pg_ctl" -D "$T" -w -t "$left" -l "$SOCK/postgres.log" -o "$opts" start >&2 ||
    die "$died_reason" "$died_code" start "the restored instance did not start"
  step_end

  step_begin recovery
  while :; do
    out=$(psql_q 'select pg_is_in_recovery()') || die "$died_reason" "$died_code" recovery "the instance stopped during recovery"
    [[ $out == f ]] && break
    if (($(now) - T0 >= RTO_BUDGET)); then
      die STILL_IN_RECOVERY 24 recovery "still in recovery when the ${RTO_BUDGET} s budget ran out"
    fi
    sleep 1
  done
  step_end

  # checks: all four run and are recorded; the first failing one gives the exit code.
  step_begin checks
  local fail_reason='' fail_code=0 fail_detail=''
  record_fail() {
    [[ -n $fail_reason ]] && return 0
    fail_reason=$1 fail_code=$2 fail_detail=$3
  }

  local seq='' hash=''
  if out=$(psql_q "select last_seq, encode(last_hash,'hex') from ledger_head where id = 1"); then
    seq=${out%%|*}
    [[ $out == *'|'* ]] && hash=${out#*|}
  fi
  sum actual_last_seq "$seq"
  sum actual_last_hash "$hash"
  if [[ $seq == "${ref[ledger_last_seq]}" && $hash == "${ref[ledger_last_hash]}" ]]; then
    sum check_ledger pass
  else
    sum check_ledger fail
    record_fail CHECK_LEDGER 30 "ledger_head seq or hash differs from the reference"
  fi

  local rows_ok=yes
  for k in $(printf '%s\n' "${!ref[@]}" | sort); do
    [[ $k == rows.* ]] || continue
    t=${k#rows.}
    if out=$(psql_q "select count(*) from $t") && [[ $out =~ ^[0-9]+$ ]]; then v=$out; else v=missing; fi
    sum "rows_${t}_actual" "$v"
    [[ $v == "${ref[$k]}" ]] || rows_ok=no
  done
  if [[ $rows_ok == yes ]]; then
    sum check_rows pass
  else
    sum check_rows fail
    record_fail CHECK_ROWS 31 "a table count differs from the reference or the table is missing"
  fi

  local lsn=''
  out=$(psql_q 'select pg_last_wal_replay_lsn()') && lsn=$out
  sum actual_replay_lsn "$lsn"
  if [[ $lsn =~ $LSN_RE ]] && (($(lsn_num "$lsn") >= $(lsn_num "${ref[flush_lsn]}"))); then
    sum check_acked pass
  else
    sum check_acked fail
    record_fail CHECK_ACKED 32 "replay LSN is below the reference flush_lsn"
  fi

  END_T=$(now)
  if ((END_T - T0 <= RTO_BUDGET)); then
    sum check_rto pass
  else
    sum check_rto fail
    record_fail CHECK_RTO 33 "drill took $((END_T - T0)) s, over ${RTO_BUDGET} s"
  fi
  step_end

  [[ -z $fail_reason ]] || die "$fail_reason" "$fail_code" checks "$fail_detail"
  finish_drill pass
}

for i in "${!DRILLS[@]}"; do
  ((i == ${#DRILLS[@]} - 1)) && LAST=yes
  run_drill "${DRILLS[$i]}"
done
