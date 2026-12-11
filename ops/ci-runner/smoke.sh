#!/usr/bin/env bash
# U2.20 check (windows_self_hosted_ci_smoke): static check of the Windows self-hosted CI workflow,
# the runner register script and the test compose memory limits (04-lld/02-w2-ops.md §5).
#
# Usage: bash ops/ci-runner/smoke.sh [workflow-path] [register-path] [limits-path]
#   defaults: .github/workflows/ci-win-selfhosted.yml ops/ci-runner/register.ps1
#             ops/ci-runner/compose.test.limits.yml
# Needs only bash, grep, sed and awk; no runner, network or Docker. Runs on Linux and Git Bash.
# Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WF=${1:-$ROOT/.github/workflows/ci-win-selfhosted.yml}
REG=${2:-$ROOT/ops/ci-runner/register.ps1}
LIM=${3:-$ROOT/ops/ci-runner/compose.test.limits.yml}

GUARD_TIME='guard: outside 10:00-19:00 IST'
GUARD_READYZ='guard: prod readyz healthy'
LIMITS_FILE='ops/ci-runner/compose.test.limits.yml'
SERVICES="toolaah-postgres toolaah-postgres-standby toolaah-core toolaah-ai-adapter toolaah-wa-bridge toolaah-gowa-stub"

# Read a file with CRLF stripped (Git Bash checkouts may have CRLF); a missing file reads as empty.
slurp() { if [[ -f $1 ]]; then sed 's/\r$//' "$1"; fi; }
wf=$(slurp "$WF")
reg=$(slurp "$REG")
lim=$(slurp "$LIM")

# Steps of the (single) job as "<index>\t<line>"; the "- " of each item starts a new index.
steps=$(printf '%s\n' "$wf" | awk '
  !on && /^[[:space:]]*steps:[[:space:]]*$/ { on = 1; ii = -1; next }
  on {
    if ($0 ~ /^[[:space:]]*(#.*)?$/) next
    match($0, /^ */); ind = RLENGTH
    if (ii < 0) { if ($0 !~ /^ *- /) { on = 0; next } ii = ind }
    if (ind < ii || (ind == ii && $0 !~ /^ *- /)) { on = 0; next }
    if (ind == ii) n++
    print n "\t" $0
  }')
step_count() { printf '%s\n' "$steps" | awk -F'\t' 'NF > 1 { n = $1 } END { print n + 0 }'; }
step_text() { printf '%s\n' "$steps" | awk -F'\t' -v n="$1" '$1 == n { sub(/^[^\t]*\t/, ""); print }'; }
step_name() {
  step_text "$1" | grep -m1 -E '^[ -]*name:' | sed -E "s/^[ -]*name:[[:space:]]*//; s/^[\"']//; s/[\"'][[:space:]]*$//" || true
}
# Indices of steps whose text matches an ERE.
steps_matching() {
  local i
  for ((i = 1; i <= $(step_count); i++)); do
    if step_text "$i" | grep -qE -- "$1"; then echo "$i"; fi
  done
}
# Child keys of a top-level YAML key (block form only).
top_children() {
  printf '%s\n' "$wf" | awk -v k="$1" '
    $0 ~ "^" k ":[[:space:]]*$" { on = 1; next }
    on && /^[^[:space:]#]/ { on = 0 }
    on && /^  [^[:space:]#]/ { sub(/^  /, ""); sub(/[[:space:]]+$/, ""); print }'
}

fails=0
check() {
  local name=$1
  shift
  if "$@"; then echo "PASS $name"; else echo "FAIL $name"; fails=$((fails + 1)); fi
}

runs_on() { printf '%s\n' "$wf" | grep -qE '^[[:space:]]+runs-on:[[:space:]]*\[[[:space:]]*self-hosted[[:space:]]*,[[:space:]]*win-pc[[:space:]]*\][[:space:]]*$'; }

concurrency_serial() {
  printf '%s\n' "$wf" | grep -qE '^concurrency:[[:space:]]*$' &&
    [[ $(top_children concurrency | grep -cE '^cancel-in-progress:[[:space:]]*false$') -eq 1 ]]
}

triggers_only_schedule_dispatch() {
  local keys
  keys=$(top_children on | grep -vE '^-' | sed -E 's/:.*$//' | sort | tr '\n' ' ')
  [[ $keys == "schedule workflow_dispatch " ]] &&
    ! printf '%s\n' "$wf" | grep -qE '^[[:space:]]*(pull_request|pull_request_target|push)[[:space:]]*:' &&
    ! printf '%s\n' "$wf" | grep -qE '^on:[[:space:]]*[^[:space:]#]'
}

permissions_read_only() {
  [[ $(printf '%s\n' "$wf" | grep -cE '^[[:space:]]*permissions:') -eq 1 ]] &&
    [[ $(top_children permissions | tr '\n' '|') == "contents: read|" ]]
}

timeout_30() { printf '%s\n' "$wf" | grep -qE '^[[:space:]]+timeout-minutes:[[:space:]]*30[[:space:]]*$'; }

guards_first() {
  local co
  co=$(steps_matching 'uses:[[:space:]]*actions/checkout@' | head -n1)
  [[ $(step_name 1) == "$GUARD_TIME" && $(step_name 2) == "$GUARD_READYZ" && -n $co && $co -gt 2 ]] &&
    [[ -z $(steps_matching '(cargo|npm|docker) ' | awk '$1 <= 2') ]]
}

nextest_jobs() {
  local s
  s=$(steps_matching 'cargo nextest run')
  [[ -n $s ]] || return 1
  for i in $s; do
    step_text "$i" | grep -E 'cargo nextest run' | grep -E -- '--build-jobs 4( |$)' | grep -qE -- '(^| )-j 4( |$)' || return 1
  done
}

# Every step that runs cargo, npm or docker compose sets BelowNormal before the first such command.
below_normal() {
  local s i
  s=$(steps_matching '(^|[^-[:alnum:]_])(cargo|npm|docker compose) ')
  [[ -n $s ]] || return 1
  for i in $s; do
    step_text "$i" | awk '
      /^[[:space:]-]*name:/ { next }
      /BelowNormal/ && !cmd { bn = 1 }
      /(^|[^-[:alnum:]_])(cargo|npm|docker compose) / && !/BelowNormal/ { cmd = 1 }
      END { exit !bn }' || return 1
  done
}

compose_project_and_limits() {
  local lines
  lines=$(printf '%s\n' "$wf" | grep -E 'docker compose') || return 1
  printf '%s\n' "$lines" | grep -qE 'docker compose .* up( |$)' || return 1
  printf '%s\n' "$lines" | grep -qE 'docker compose .* down( |$)' || return 1
  while IFS= read -r l; do
    [[ $(printf '%s\n' "$l" | grep -oE -- '(-p|--project-name)[ =][^ ]+' | sort -u | tr '\n' '|') == "-p toolaah-test|" ]] || return 1
    printf '%s\n' "$l" | grep -qF -- "-f $LIMITS_FILE" || return 1
  done <<<"$lines"
}

down_always() {
  local s n
  s=$(steps_matching 'docker compose .* down( |$)')
  n=$(step_count)
  [[ -n $s && $s == "$n" ]] || return 1
  step_text "$s" | grep -qE '^[[:space:]-]*if:[[:space:]]*always\(\)[[:space:]]*$' &&
    step_text "$s" | grep -E 'docker compose .* down( |$)' | grep -qE -- '(^| )-v( |$)'
}

# Each service block under services: holds only mem_limit, and all six services are present.
limits_all_services() {
  local svc got
  got=$(printf '%s\n' "$lim" | awk '
    /^services:[[:space:]]*$/ { on = 1; next }
    on && /^[^[:space:]#]/ { on = 0 }
    !on || /^[[:space:]]*(#.*)?$/ { next }
    /^  [^[:space:]#][^:]*:[[:space:]]*$/ { s = $1; sub(/:$/, "", s); print s " svc"; next }
    /^    mem_limit:[[:space:]]*[0-9]+[kmg]?[[:space:]]*$/ { print s " mem"; next }
    { print s " other" }')
  printf '%s\n' "$lim" | grep -qE '^[[:space:]]*(environment|env_file|ports|image|build):' && return 1
  printf '%s\n' "$got" | grep -qE ' other$' && return 1
  [[ $(printf '%s\n' "$got" | grep -c ' svc$') -eq 6 ]] || return 1
  for svc in $SERVICES; do
    printf '%s\n' "$got" | grep -qx "$svc svc" || return 1
    [[ $(printf '%s\n' "$got" | grep -cx "$svc mem") -eq 1 ]] || return 1
  done
}

checkout_no_credentials() {
  local s
  s=$(steps_matching 'uses:[[:space:]]*actions/checkout@v4')
  [[ -n $s ]] || return 1
  for i in $s; do
    step_text "$i" | grep -qE '^[[:space:]]+persist-credentials:[[:space:]]*false[[:space:]]*$' || return 1
  done
}

register_script() {
  [[ -n $reg ]] &&
    printf '%s\n' "$reg" | grep -qF 'win-pc' &&
    printf '%s\n' "$reg" | grep -qF -- '--runasservice' &&
    printf '%s\n' "$reg" | grep -qF -- '-AsSecureString' &&
    printf '%s\n' "$reg" | grep -qF 'Administrators' &&
    printf '%s\n' "$reg" | grep -qF 'Get-FileHash' &&
    printf '%s\n' "$reg" | grep -qiF 'SHA256' &&
    ! printf '%s\n' "$reg" | grep -qiF 'Start-Transcript'
}

no_secrets() {
  local f
  for f in "$wf" "$reg"; do
    [[ -n $f ]] || return 1
    printf '%s\n' "$f" | grep -qE 'secrets\.|ghp_|github_pat_|gho_' && return 1
    printf '%s\n' "$f" | grep -qiE "(password|passwd|pwd|token|secret)[\"']?[[:space:]]*[:=][[:space:]]*[\"'][^\"'\$({[:space:]]+[\"']" && return 1
  done
  return 0
}

check runs_on_self_hosted_win_pc runs_on
check concurrency_cancel_in_progress_false concurrency_serial
check triggers_only_schedule_and_workflow_dispatch triggers_only_schedule_dispatch
check permissions_contents_read_only permissions_read_only
check timeout_minutes_30 timeout_30
check guards_first_before_checkout guards_first
check nextest_build_jobs_4_and_j_4 nextest_jobs
check below_normal_before_cargo_npm_docker below_normal
check compose_project_toolaah_test_with_limits compose_project_and_limits
check compose_down_if_always_with_volumes down_always
check limits_mem_limit_on_all_six_services limits_all_services
check checkout_persist_credentials_false checkout_no_credentials
check register_ps1_runner_service_and_secret_handling register_script
check no_secrets_or_token_literals no_secrets

if [[ $fails -eq 0 ]]; then
  echo "windows_self_hosted_ci_smoke: PASS"
else
  echo "windows_self_hosted_ci_smoke: FAIL"
  exit 1
fi
