#!/usr/bin/env bash
# toolaah manual failover (M34, NFR-10, RTO 30 min; 03-hld-deploy.md §3, ADR-006).
# Run by the operator on the standby host (VPS, WSL shell where Docker runs):
#
#   ops/promote.sh --config <promote.conf> --site-config <site.toml>
#
# Steps, in order, after the operator types PROMOTE:
#   1 fence    stop the old primary's Postgres over ssh; confirmed only when
#              pg_isready reports it is not accepting connections
#   2 promote  pg_ctl promote in the standby container, wait out of recovery
#   3 switch   set role = "primary" in site.toml, compose up core, wait readyz
# Steps that are already done are skipped, so a re-run continues where it stopped.
#
# promote.conf: key=value lines, # comments and blank lines. Parsed, never sourced.
# No env vars are read for config or secrets (ADR-014); no Postgres password is
# needed (local superuser access through docker compose exec).
#   old_primary_host     required  old primary's tailnet host name
#   old_primary_pg_port  5432
#   fence_cmd            docker compose -p toolaah stop toolaah-postgres
#                        (run over ssh on the old primary)
#   ssh_bin              ssh
#   docker_bin           docker
#   pg_isready_bin       pg_isready
#   curl_bin             curl
#   compose_file         required  compose file on this (standby) host
#   compose_project      toolaah
#   pg_service           toolaah-postgres
#   pg_data_dir          /var/lib/postgresql/data
#   core_service         toolaah-core
#   core_profile         primary
#   readyz_url           required  e.g. http://127.0.0.1:8080/readyz
#   recovery_timeout_s   120
#   ready_timeout_s      300
#   poll_interval_s      5
# Values: hosts, names, paths and URLs match ^[A-Za-z0-9._/:@-]+$; numbers are
# digits only; fence_cmd is words of that set separated by single spaces.
#
# Exit codes (stderr: "promote: FAILED step=.. code=.. reason=.." then "next: .."):
#   0 OK, 2 USAGE, 3 CONFIG_INVALID, 4 OPERATOR_DECLINED, 10 FENCE_NOT_CONFIRMED,
#   20 PROMOTE_FAILED, 21 STILL_IN_RECOVERY, 30 SITE_CONFIG_WRITE_FAILED,
#   31 CORE_UP_FAILED, 32 CORE_NOT_READY
set -uo pipefail

RTO_BUDGET_S=1800

declare -A DEFAULTS=(
  [old_primary_host]=''
  [old_primary_pg_port]=5432
  [fence_cmd]='docker compose -p toolaah stop toolaah-postgres'
  [ssh_bin]=ssh
  [docker_bin]=docker
  [pg_isready_bin]=pg_isready
  [curl_bin]=curl
  [compose_file]=''
  [compose_project]=toolaah
  [pg_service]=toolaah-postgres
  [pg_data_dir]=/var/lib/postgresql/data
  [core_service]=toolaah-core
  [core_profile]=primary
  [readyz_url]=''
  [recovery_timeout_s]=120
  [ready_timeout_s]=300
  [poll_interval_s]=5
)
REQUIRED=(old_primary_host compose_file readyz_url)
NUMERIC=(old_primary_pg_port recovery_timeout_s ready_timeout_s poll_interval_s)
WORD_RE='^[A-Za-z0-9._/:@-]+$'
WORDS_RE='^[A-Za-z0-9._/:@-]+( [A-Za-z0-9._/:@-]+)*$'

declare -A REASON=(
  [2]=USAGE [3]=CONFIG_INVALID [4]=OPERATOR_DECLINED [10]=FENCE_NOT_CONFIRMED
  [20]=PROMOTE_FAILED [21]=STILL_IN_RECOVERY [30]=SITE_CONFIG_WRITE_FAILED
  [31]=CORE_UP_FAILED [32]=CORE_NOT_READY
)
declare -A NEXT=(
  [2]='run ops/promote.sh --help and pass --config and --site-config'
  [3]='fix promote.conf or site.toml as printed above, then re-run; nothing was changed'
  [4]='nothing was changed; re-run and type PROMOTE to go ahead'
  [10]='old primary still accepts connections; power it off or block it on the tailnet, then re-run'
  [20]='check the standby container (docker compose ps, logs of the postgres service), then re-run'
  [21]='standby is still in recovery; check the postgres service logs, wait, then re-run'
  [30]='site.toml was not changed; make it writable (owner, mode, free space), then re-run'
  [31]='DB is promoted and site.toml says primary; check docker compose logs of the core service, then re-run'
  [32]='DB is promoted and core was started; check core logs and readyz, then re-run'
)

usage() {
  cat <<'EOF'
Usage: ops/promote.sh --config <promote.conf> --site-config <site.toml>
       ops/promote.sh --help

Manual failover, run on the standby host: fence the old primary, promote the
standby, set role = "primary" in site.toml and bring core up. Asks for PROMOTE
on stdin before changing anything.

promote.conf keys (key=value; # comments; parsed, never sourced):
  old_primary_host     required  old primary's tailnet host name
  old_primary_pg_port  default 5432
  fence_cmd            default "docker compose -p toolaah stop toolaah-postgres"
  ssh_bin              default ssh
  docker_bin           default docker
  pg_isready_bin       default pg_isready
  curl_bin             default curl
  compose_file         required  compose file on this host
  compose_project      default toolaah
  pg_service           default toolaah-postgres
  pg_data_dir          default /var/lib/postgresql/data
  core_service         default toolaah-core
  core_profile         default primary
  readyz_url           required  e.g. http://127.0.0.1:8080/readyz
  recovery_timeout_s   default 120
  ready_timeout_s      default 300
  poll_interval_s      default 5

Exit codes: 0 OK, 2 USAGE, 3 CONFIG_INVALID, 4 OPERATOR_DECLINED,
10 FENCE_NOT_CONFIRMED, 20 PROMOTE_FAILED, 21 STILL_IN_RECOVERY,
30 SITE_CONFIG_WRITE_FAILED, 31 CORE_UP_FAILED, 32 CORE_NOT_READY
EOF
}

# fail <step> <code> [detail]: print the detail (stdout), the exit contract
# lines (stderr) and exit.
fail() {
  local step=$1 code=$2
  [[ -n ${3:-} ]] && echo "promote: $3"
  echo "promote: FAILED step=$step code=$code reason=${REASON[$code]}" >&2
  echo "next: ${NEXT[$code]}" >&2
  exit "$code"
}

# ---- arguments --------------------------------------------------------------
config=''
site=''
while (($# > 0)); do
  case $1 in
    --help)
      (($# == 1)) || fail usage 2 '--help takes no other arguments'
      usage
      exit 0
      ;;
    --config | --site-config)
      (($# >= 2)) || fail usage 2 "$1 needs a value"
      if [[ $1 == --config ]]; then
        [[ -z $config ]] || fail usage 2 '--config given twice'
        config=$2
      else
        [[ -z $site ]] || fail usage 2 '--site-config given twice'
        site=$2
      fi
      [[ -n $2 ]] || fail usage 2 "$1 needs a value"
      shift 2
      ;;
    *) fail usage 2 "unknown argument: $1" ;;
  esac
done
[[ -n $config && -n $site ]] || fail usage 2 'both --config and --site-config are required'

t0=$SECONDS
echo "promote: start $(date -u +%Y-%m-%dT%H:%M:%SZ)"

# ---- promote.conf (parsed line by line, never sourced) ----------------------
[[ -f $config && -r $config ]] || fail config 3 "config file not found or not readable: $config"
declare -A cfg=()
lineno=0
while IFS= read -r line || [[ -n $line ]]; do
  lineno=$((lineno + 1))
  [[ $line =~ ^[[:space:]]*(#.*)?$ ]] && continue
  [[ $line =~ ^([a-z_]+)=(.*)$ ]] || fail config 3 "$config:$lineno: not a key=value line"
  key=${BASH_REMATCH[1]}
  val=${BASH_REMATCH[2]}
  [[ -v DEFAULTS[$key] ]] || fail config 3 "$config:$lineno: unknown key $key"
  [[ ! -v cfg[$key] ]] || fail config 3 "$config:$lineno: duplicate key $key"
  cfg[$key]=$val
done <"$config"
for key in "${REQUIRED[@]}"; do
  [[ -n ${cfg[$key]:-} ]] || fail config 3 "$config: missing required key $key"
done
for key in "${!DEFAULTS[@]}"; do
  [[ -v cfg[$key] ]] || cfg[$key]=${DEFAULTS[$key]}
done
for key in "${!cfg[@]}"; do
  val=${cfg[$key]}
  if [[ " ${NUMERIC[*]} " == *" $key "* ]]; then
    [[ $val =~ ^[0-9]+$ ]] || fail config 3 "$config: $key must be digits only"
  elif [[ $key == fence_cmd ]]; then
    [[ $val =~ $WORDS_RE ]] || fail config 3 "$config: $key has characters outside [A-Za-z0-9._/:@-] or extra spaces"
  else
    [[ $val =~ $WORD_RE ]] || fail config 3 "$config: $key has characters outside [A-Za-z0-9._/:@-]"
  fi
done
# Force base 10 so a leading zero is not read as octal.
port=$((10#${cfg[old_primary_pg_port]}))
recovery_timeout=$((10#${cfg[recovery_timeout_s]}))
ready_timeout=$((10#${cfg[ready_timeout_s]}))
interval=$((10#${cfg[poll_interval_s]}))

# ---- site.toml: exactly one top-level role line, standby or primary ---------
[[ -f $site && ! -L $site ]] || fail config 3 "site config is not a regular file: $site"
[[ -r $site ]] || fail config 3 "site config not readable: $site"
role=''
role_count=0
role_line=0
lineno=0
while IFS= read -r line || [[ -n $line ]]; do
  lineno=$((lineno + 1))
  [[ $line =~ ^[[:space:]]*\[ ]] && break
  if [[ $line =~ ^[[:space:]]*role[[:space:]]*= ]]; then
    role_count=$((role_count + 1))
    role_line=$lineno
    role=''
    if [[ $line =~ ^[[:space:]]*role[[:space:]]*=[[:space:]]*\"(standby|primary)\"[[:space:]]*(#.*)?$ ]]; then
      role=${BASH_REMATCH[1]}
    fi
  fi
done <"$site"
((role_count == 1)) || fail config 3 "$site: expected exactly one top-level role line, found $role_count"
[[ -n $role ]] || fail config 3 "$site:$role_line: role must be \"standby\" or \"primary\""

# ---- command arrays ---------------------------------------------------------
host=${cfg[old_primary_host]}
read -r -a fence_words <<<"${cfg[fence_cmd]}"
remote_cmd=$(printf '%q ' "${fence_words[@]}")
remote_cmd=${remote_cmd% }
pg_check=("${cfg[pg_isready_bin]}" -h "$host" -p "$port")
fence=("${cfg[ssh_bin]}" -n -o BatchMode=yes -- "$host" "$remote_cmd")
compose=("${cfg[docker_bin]}" compose -p "${cfg[compose_project]}" -f "${cfg[compose_file]}")
in_recovery=("${compose[@]}" exec -T "${cfg[pg_service]}" psql -U postgres -tAc 'select pg_is_in_recovery()')
pg_promote=("${compose[@]}" exec -T -u postgres "${cfg[pg_service]}" pg_ctl promote -D "${cfg[pg_data_dir]}")
core_up=("${compose[@]}" --profile "${cfg[core_profile]}" up -d "${cfg[core_service]}")
readyz=("${cfg[curl_bin]}" -fsS -o /dev/null "${cfg[readyz_url]}")

# ---- plan and confirmation --------------------------------------------------
cat <<EOF
promote: plan
  old primary host:          $host (pg port $port)
  standby compose project:   ${cfg[compose_project]} (${cfg[compose_file]})
  site.toml:                 $site (role now "$role")
  step 1 fence:    ssh $host '$remote_cmd', then pg_isready must report not accepting
  step 2 promote:  pg_ctl promote in ${cfg[pg_service]}, wait until out of recovery
  step 3 switch:   set role = "primary" in site.toml, up ${cfg[core_service]}, wait for ${cfg[readyz_url]}
Type PROMOTE to go ahead; anything else stops with no change.
EOF
answer=''
IFS= read -r answer || fail confirm 4 'no confirmation (end of input)'
[[ $answer == PROMOTE ]] || fail confirm 4 'operator did not type PROMOTE'

# step_done <name> <done|skipped> <start seconds>
step_done() { echo "promote: step $1 $2 in $((SECONDS - $3))s"; }

# recovery_state: print t or f, or return non-zero when the query fails.
recovery_state() {
  local out
  out=$("${in_recovery[@]}") || return 1
  out=${out//[[:space:]]/}
  [[ $out == t || $out == f ]] || return 1
  printf '%s' "$out"
}

# ---- step 1: fence ----------------------------------------------------------
s=$SECONDS
"${pg_check[@]}" >/dev/null 2>&1
rc=$?
if ((rc == 2 || rc == 3)); then
  echo "fence: already fenced, skipped"
  step_done fence skipped "$s"
else
  echo "fence: old primary accepts connections (pg_isready exit $rc); running fence_cmd over ssh"
  if ! "${fence[@]}"; then
    echo "promote: WARNING ssh or fence_cmd failed; checking whether the old primary is down anyway" >&2
  fi
  "${pg_check[@]}" >/dev/null 2>&1
  rc=$?
  ((rc == 2 || rc == 3)) || fail fence 10 "old primary still answers pg_isready (exit $rc)"
  echo "fence: confirmed (pg_isready exit $rc)"
  step_done fence done "$s"
fi

# ---- step 2: promote --------------------------------------------------------
s=$SECONDS
state=$(recovery_state) || fail promote 20 'could not read pg_is_in_recovery() from the standby'
if [[ $state == f ]]; then
  echo "promote: already primary, skipped"
  step_done promote skipped "$s"
else
  "${pg_promote[@]}" || fail promote 20 'pg_ctl promote failed'
  deadline=$((SECONDS + recovery_timeout))
  while :; do
    state=$(recovery_state) || state=''
    [[ $state == f ]] && break
    ((SECONDS >= deadline)) && fail promote 21 "still in recovery after ${recovery_timeout}s"
    sleep "$interval"
  done
  echo "promote: standby is out of recovery"
  step_done promote done "$s"
fi

# ---- step 3: switch site.toml and bring core up -----------------------------
s=$SECONDS
if [[ $role == primary ]]; then
  echo "site-config: already primary, skipped"
else
  # Atomic edit: temp file in the same dir, same mode, mv over the original.
  dir=$(dirname "$site")
  tmp=$(mktemp "$dir/.site.toml.XXXXXX" 2>/dev/null) || fail site-config 30 "cannot create a temp file in $dir"
  if ! { sed -E "${role_line}s/^([[:space:]]*role[[:space:]]*=[[:space:]]*)\"standby\"/\\1\"primary\"/" "$site" >"$tmp" &&
    chmod --reference="$site" "$tmp" && mv -f "$tmp" "$site"; }; then
    rm -f "$tmp"
    fail site-config 30 "could not write $site"
  fi
  echo "site-config: role set to primary in $site"
fi
"${core_up[@]}" || fail core-up 31 'docker compose up of the core service failed'
deadline=$((SECONDS + ready_timeout))
until "${readyz[@]}"; do
  ((SECONDS >= deadline)) && fail core-ready 32 "readyz did not succeed within ${ready_timeout}s"
  sleep "$interval"
done
echo "core: ready"
step_done switch-up done "$s"

total=$((SECONDS - t0))
echo "promote: total ${total}s (budget ${RTO_BUDGET_S}s)"
if ((total <= RTO_BUDGET_S)); then
  echo "promote: within RTO budget"
else
  echo "promote: OVER RTO budget"
fi
