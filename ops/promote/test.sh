#!/usr/bin/env bash
# U1.104 tests for ops/promote.sh, against fakes only (no Postgres, VPS or network).
# Usage: bash ops/promote/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/../promote.sh"
fixtures="$here/fixtures"
work=$(mktemp -d)
trap 'chmod -R u+w "$work" 2>/dev/null; rm -rf "$work"' EXIT

failed=0
errs=()

# setup <scenario lines...>: fresh case dir $C with fakes, conf, site.toml copy.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin" "$C/site"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  printf '%s\n' "$@" >"$C/scenario"
  sed "s|@BIN@|$C/bin|" "$fixtures/promote.conf.in" >"$C/promote.conf"
  cp "$fixtures/site.toml" "$C/site/site.toml"
  CONF="$C/promote.conf"
  SITE="$C/site/site.toml"
}

# run_promote <stdin text> <args...>: sets rc; output in $C/out and $C/err.
run_promote() {
  local input=$1
  shift
  printf '%s' "$input" | bash "$script" "$@" >"$C/out" 2>"$C/err"
  rc=$?
}

run_default() { run_promote $'PROMOTE\n' --config "$CONF" --site-config "$SITE"; }

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

has_out() { grep -qE -- "$1" "$C/out"; }
has_err() { grep -qE -- "$1" "$C/err"; }
log_has() { grep -qE -- "$1" "$C/calls.log"; }
log_lacks() { ! grep -qE -- "$1" "$C/calls.log"; }
log_empty() { [[ ! -s $C/calls.log ]]; }
site_is() { cmp -s "$SITE" "$fixtures/$1"; }
no_temp() { [[ $(ls -A "$C/site") == site.toml ]]; }
rc_is() { [[ $rc == "$1" ]]; }

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    if [[ -n ${C:-} && -f $C/err ]]; then sed 's/^/  stderr: /' "$C/err"; fi
    failed=1
  fi
  errs=()
}

# Line number of the first call-log line matching a pattern (0 if none).
first_line() { grep -nE -- "$1" "$C/calls.log" | head -n 1 | cut -d: -f1 || true; }

happy=(pg_isready=0,2 recovery=t,f)

t_happy() {
  setup "${happy[@]}"
  run_default
  check "exit 0 (got $rc)" rc_is 0
  local f p u r
  f=$(first_line '^ssh ')
  p=$(first_line 'pg_ctl promote')
  u=$(first_line ' up -d ')
  r=$(first_line '^curl ')
  check "fence, promote, up, readyz in order ($f,$p,$u,$r)" \
    test "${f:-0}" -gt 0 -a "${p:-0}" -gt "${f:-0}" -a "${u:-0}" -gt "${p:-0}" -a "${r:-0}" -gt "${u:-0}"
  check "site.toml is the fixture with role = primary" site_is site-primary.toml
  check "no temp file left" no_temp
  check "start line with UTC timestamp" has_out '^promote: start [0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$'
  check "three step timing lines" test "$(grep -cE '^promote: step [a-z-]+ (done|skipped) in [0-9]+s$' "$C/out")" -eq 3
  check "total line" has_out '^promote: total [0-9]+s \(budget 1800s\)$'
  check "within RTO budget" has_out 'within RTO budget'
  finish AT-NFR-10-a
}

t_mock() {
  setup "${happy[@]}"
  run_default
  check "exit 0 (got $rc)" rc_is 0
  check "call log equals expected-calls.txt" diff -u "$fixtures/expected-calls.txt" "$C/calls.log"
  finish promote_implements_port_against_mock
}

# err_case <name> <code> <reason> <site fixture> <forbidden call regex|-> <stdin> <args...>
# Scenario lines must already be in $C (setup called by the caller).
err_case() {
  local name=$1 code=$2 reason=$3 sitefx=$4 forbid=$5 input=$6
  shift 6
  run_promote "$input" "$@"
  check "$name: exit $code (got $rc)" rc_is "$code"
  check "$name: reason=$reason" has_err "^promote: FAILED step=[a-z-]+ code=$code reason=$reason$"
  check "$name: next: line" has_err '^next: .+'
  if [[ $forbid == empty ]]; then
    check "$name: no command run" log_empty
  elif [[ $forbid != - ]]; then
    check "$name: no later-step call ($forbid)" log_lacks "$forbid"
  fi
  check "$name: site.toml is $sitefx" site_is "$sitefx"
  check "$name: no temp file left" no_temp
}

t_errors() {
  local P=$'PROMOTE\n'

  setup; err_case usage_bogus 2 USAGE site.toml empty "$P" --bogus
  setup; err_case usage_missing_site 2 USAGE site.toml empty "$P" --config "$CONF"
  setup; err_case usage_no_args 2 USAGE site.toml empty "$P"

  setup; err_case config_missing 3 CONFIG_INVALID site.toml empty "$P" --config "$C/nope.conf" --site-config "$SITE"
  setup; echo 'bogus_key=1' >>"$CONF"
  err_case config_unknown_key 3 CONFIG_INVALID site.toml empty "$P" --config "$CONF" --site-config "$SITE"
  setup; echo 'compose_project=toolaah' >>"$CONF"; echo 'compose_project=other' >>"$CONF"
  err_case config_duplicate_key 3 CONFIG_INVALID site.toml empty "$P" --config "$CONF" --site-config "$SITE"
  setup; sed -i '/^readyz_url=/d' "$CONF"
  err_case config_missing_required 3 CONFIG_INVALID site.toml empty "$P" --config "$CONF" --site-config "$SITE"
  setup; echo 'compose_project=toolaah;rm' >>"$CONF"
  err_case config_metachar 3 CONFIG_INVALID site.toml empty "$P" --config "$CONF" --site-config "$SITE"
  setup; sed -i 's/^poll_interval_s=1$/poll_interval_s=1x/' "$CONF"
  err_case config_bad_number 3 CONFIG_INVALID site.toml empty "$P" --config "$CONF" --site-config "$SITE"
  setup; echo 'fence_cmd=docker  stop pg' >>"$CONF"
  err_case config_fence_cmd_spaces 3 CONFIG_INVALID site.toml empty "$P" --config "$CONF" --site-config "$SITE"

  setup; sed -i 's/^role = "standby"$/role = "wa"/' "$SITE"; cp "$SITE" "$C/site-wa.toml"
  run_promote "$P" --config "$CONF" --site-config "$SITE"
  check "role_wa: exit 3 (got $rc)" rc_is 3
  check "role_wa: reason" has_err 'code=3 reason=CONFIG_INVALID$'
  check "role_wa: no command run" log_empty
  check "role_wa: site.toml unchanged" cmp -s "$SITE" "$C/site-wa.toml"
  setup; sed -i '/^role = /d' "$SITE"; cp "$SITE" "$C/site-norole.toml"
  run_promote "$P" --config "$CONF" --site-config "$SITE"
  check "role_missing: exit 3 (got $rc)" rc_is 3
  check "role_missing: no command run" log_empty
  check "role_missing: site.toml unchanged" cmp -s "$SITE" "$C/site-norole.toml"
  setup; sed -i 's/^site = /role = "primary"\nsite = /' "$SITE"; cp "$SITE" "$C/site-two.toml"
  run_promote "$P" --config "$CONF" --site-config "$SITE"
  check "role_twice: exit 3 (got $rc)" rc_is 3
  check "role_twice: no command run" log_empty
  check "role_twice: site.toml unchanged" cmp -s "$SITE" "$C/site-two.toml"
  setup; err_case site_missing 3 CONFIG_INVALID site.toml empty "$P" --config "$CONF" --site-config "$C/site/missing.toml"

  setup "${happy[@]}"; err_case declined 4 OPERATOR_DECLINED site.toml empty $'no\n' --config "$CONF" --site-config "$SITE"
  setup "${happy[@]}"; err_case eof 4 OPERATOR_DECLINED site.toml empty '' --config "$CONF" --site-config "$SITE"
  setup "${happy[@]}"; err_case lowercase 4 OPERATOR_DECLINED site.toml empty $'promote\n' --config "$CONF" --site-config "$SITE"

  setup pg_isready=0 recovery=t,f
  err_case fence_not_confirmed 10 FENCE_NOT_CONFIRMED site.toml '^docker ' "$P" --config "$CONF" --site-config "$SITE"
  check "fence_not_confirmed: fence_cmd tried" log_has '^ssh '
  setup pg_isready=0,1 recovery=t,f
  err_case fence_rejecting 10 FENCE_NOT_CONFIRMED site.toml '^docker ' "$P" --config "$CONF" --site-config "$SITE"

  setup pg_isready=0,2 recovery=t pg_ctl=1
  err_case promote_failed 20 PROMOTE_FAILED site.toml ' up -d |^curl ' "$P" --config "$CONF" --site-config "$SITE"
  setup pg_isready=0,2 recovery=fail
  err_case status_query_failed 20 PROMOTE_FAILED site.toml 'pg_ctl| up -d |^curl ' "$P" --config "$CONF" --site-config "$SITE"
  setup pg_isready=0,2 recovery=t
  err_case still_in_recovery 21 STILL_IN_RECOVERY site.toml ' up -d |^curl ' "$P" --config "$CONF" --site-config "$SITE"

  setup "${happy[@]}"
  chmod a-w "$C/site"
  err_case site_not_writable 30 SITE_CONFIG_WRITE_FAILED site.toml ' up -d |^curl ' "$P" --config "$CONF" --site-config "$SITE"
  chmod u+w "$C/site"

  setup "${happy[@]}" up=1
  err_case core_up_failed 31 CORE_UP_FAILED site-primary.toml '^curl ' "$P" --config "$CONF" --site-config "$SITE"
  setup "${happy[@]}" curl=7
  err_case core_not_ready 32 CORE_NOT_READY site-primary.toml - "$P" --config "$CONF" --site-config "$SITE"

  finish promote_errors_typed_zero_writes
}

t_rerun() {
  setup pg_isready=2 recovery=f
  cp "$fixtures/site-primary.toml" "$SITE"
  local before
  before=$(stat -c '%i %Y' "$SITE")
  run_default
  check "exit 0 (got $rc)" rc_is 0
  check "no fence_cmd" log_lacks '^ssh '
  check "no pg_ctl promote" log_lacks 'pg_ctl'
  check "site.toml not rewritten" test "$(stat -c '%i %Y' "$SITE")" = "$before"
  check "site.toml still primary" site_is site-primary.toml
  check "fence skipped line" has_out '^fence: already fenced, skipped$'
  check "promote skipped line" has_out '^promote: already primary, skipped$'
  check "site-config skipped line" has_out '^site-config: already primary, skipped$'
  check "compose up still run" log_has ' up -d toolaah-core$'
  finish promote_rerun_skips_done_steps
}

t_noenv() {
  local marker
  setup "${happy[@]}"
  marker="$C/pwned"
  echo "compose_project=\$(touch $marker)" >>"$CONF"
  run_promote $'PROMOTE\n' --config "$CONF" --site-config "$SITE"
  check "\$(...) value: exit 3 (got $rc)" rc_is 3
  check "\$(...) value: marker not created" test ! -e "$marker"
  setup "${happy[@]}"
  marker="$C/pwned"
  echo "fence_cmd=docker stop x; touch $marker" >>"$CONF"
  run_promote $'PROMOTE\n' --config "$CONF" --site-config "$SITE"
  check "; value: exit 3 (got $rc)" rc_is 3
  check "; value: marker not created" test ! -e "$marker"
  check "; value: no command run" log_empty
  check "no source/eval/dot of a file in promote.sh" \
    bash -c "! grep -nE '(^|[^A-Za-z_])(eval|source)([^A-Za-z_]|\$)|(^|[;&|[:space:]])\\.[[:space:]]+[^[:space:]]' '$script'"
  check "no bash -c in promote.sh" bash -c "! grep -n 'bash -c' '$script'"
  check "no env var read for config" bash -c "! grep -nE '\\\$\\{?(TOOLAAH|PROMOTE|PG[A-Z]*)' '$script'"
  finish promote_reads_no_env_and_never_sources_config
}

if [[ ! -f $script ]]; then
  echo "missing $script"
fi
t_happy
t_mock
t_errors
t_rerun
t_noenv
exit "$failed"
