#!/usr/bin/env bash
# CR-097: full test run (07-test-plan.md section 4). PowerShell twin: tools/test-all.ps1.
#
# Usage: bash tools/test-all.sh [--out <dir>] [--job-id <id>]
#   --out     output dir for linux.log and summary.json (default target/test-all)
#   --job-id  job id passed to the holdout helper (default $FACTORY_JOB_ID, else test-all)
#
# Steps, in order; every step runs even after an earlier one failed:
#   coverage       cargo llvm-cov nextest --workspace --profile ci --no-report
#   pg             ignored postgres-only tests (filter: tools/test-all.toml pg_filter), only when
#                  TOOLAAH_TEST_PG_URL (else TOOLAAH_TEST_DB_URL) is set
#   coverage-gate  cargo llvm-cov report --lcov ... --fail-under-lines 80 (merges both passes)
#   cov-hot        tools/cov-hot --lcov target/llvm-cov/lcov.info --min 100
#   ui             npm ci --prefer-offline && npm test in toolaah-ui/
#   holdout        factory/bin/hidden-gate <repo root> <job-id>
#   summary        <out>/summary.json and a short table
# Exit 0 only if no step failed. TOOLAAH_REQUIRE_PG=1 makes a missing URL or a skipped pg test
# fail the pg step. The postgres URL is never printed: captured output shows it as <pg-url>.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

OUT=target/test-all
JOB_ID="${FACTORY_JOB_ID:-test-all}"
while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="${2:?--out needs a directory}"; shift 2 ;;
    --job-id) JOB_ID="${2:?--job-id needs an id}"; shift 2 ;;
    *) echo "usage: tools/test-all.sh [--out <dir>] [--job-id <id>]" >&2; exit 2 ;;
  esac
done
mkdir -p "$OUT" && OUT="$(cd "$OUT" && pwd)" || exit 2

PG_URL="${TOOLAAH_TEST_PG_URL:-}"
[ -n "$PG_URL" ] || PG_URL="${TOOLAAH_TEST_DB_URL:-}"
# Both passes see the same URL under both names (as factory/checks.sh exports them), so the
# default-run pg tests that read TOOLAAH_TEST_DB_URL do not skip.
[ -z "$PG_URL" ] || export TOOLAAH_TEST_PG_URL="$PG_URL" TOOLAAH_TEST_DB_URL="$PG_URL"

# Replace the URL, the URL without its scheme, and its password (when longer than the scheme)
# with <pg-url>.
redact() {
  local rest="${PG_URL#*://}" scheme="${PG_URL%%://*}" pass=""
  case "$rest" in *@*) pass="${rest%%@*}"; case "$pass" in *:*) pass="${pass#*:}" ;; *) pass="" ;; esac ;; esac
  [ "${#pass}" -gt "${#scheme}" ] || pass=""
  R1="$PG_URL" R2="$rest" R3="$pass" awk '
    BEGIN { n = 0; for (k = 1; k <= 3; k++) { v = ENVIRON["R" k]; if (v != "") r[++n] = v } }
    { for (k = 1; k <= n; k++) while ((i = index($0, r[k])) > 0)
        $0 = substr($0, 1, i - 1) "<pg-url>" substr($0, i + length(r[k]))
      print; fflush() }'
}

LCOV=target/llvm-cov/lcov.info
JUNIT_DIR=target/nextest/ci
HIDDEN_GATE=factory/bin/hidden-gate
SCRATCH="$(mktemp -d)"
trap 'rm -rf "$SCRATCH"' EXIT

NAMES=()
STATUSES=()
record() { NAMES+=("$1"); STATUSES+=("$2"); echo "-- $1: $2"; }
banner() { echo; echo "== $1"; }

# cargo-llvm-cov runs nextest in its own target dir (CARGO_LLVM_COV_TARGET_DIR, else
# <cargo target dir>/llvm-cov-target); copy the ci JUnit from there to target/nextest/ci.
COV_TARGET="${CARGO_LLVM_COV_TARGET_DIR:-$(cargo metadata --no-deps --format-version 1 2>/dev/null |
  python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')/llvm-cov-target}"
COV_JUNIT="$COV_TARGET/nextest/ci/junit.xml"
collect_junit() {
  if [ ! -f "$COV_JUNIT" ]; then
    echo "no JUnit written by this pass"
    return 1
  fi
  mkdir -p "$JUNIT_DIR"
  cp "$COV_JUNIT" "$JUNIT_DIR/junit.xml"
}

main() {
  echo "run: linux"
  echo "date: $(date -u +%FT%TZ)"
  echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
  echo "toolchain: $(cargo --version)"
  echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current))"
  echo "job-id: $JOB_ID"
  if [ -n "$PG_URL" ]; then echo "pg-url: set"; else echo "pg-url: unset"; fi
  echo "require-pg: ${TOOLAAH_REQUIRE_PG:-0}"

  local rc pg_state
  rm -f "$JUNIT_DIR/junit.xml" "$JUNIT_DIR/junit-pg.xml" "$COV_JUNIT"

  banner "coverage: cargo llvm-cov nextest --workspace --profile ci --no-report"
  cargo llvm-cov clean --workspace
  cargo llvm-cov nextest --workspace --profile ci --no-report --success-output final \
    2>&1 | tee "$SCRATCH/coverage.out"
  rc=${PIPESTATUS[0]}
  collect_junit || rc=1
  if [ "$rc" -eq 0 ]; then record coverage pass; else record coverage fail; fi

  local filter
  filter="$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["pg_filter"])' tools/test-all.toml)"
  if [ -z "$PG_URL" ]; then
    banner "pg: no TOOLAAH_TEST_PG_URL / TOOLAAH_TEST_DB_URL"
    if [ "${TOOLAAH_REQUIRE_PG:-}" = "1" ]; then
      echo "TOOLAAH_REQUIRE_PG=1 and no postgres URL is set"
      pg_state=required-missing
      record pg fail
    else
      pg_state=skipped
      record pg skipped
    fi
  else
    banner "pg: cargo llvm-cov nextest --workspace --profile ci --no-report --features toolaah-outbox/pg-tests --run-ignored only -E <tools/test-all.toml pg_filter>"
    pg_state=ran
    local default_junit="$SCRATCH/junit-default.xml"
    [ ! -f "$JUNIT_DIR/junit.xml" ] || cp "$JUNIT_DIR/junit.xml" "$default_junit"
    rm -f "$COV_JUNIT"
    if [ -z "$filter" ]; then
      echo "tools/test-all.toml has no pg_filter"
      rc=1
    else
      cargo llvm-cov nextest --workspace --profile ci --no-report --success-output final \
        --features toolaah-outbox/pg-tests --run-ignored only -E "$filter" \
        2>&1 | tee "$SCRATCH/pg.out"
      rc=${PIPESTATUS[0]}
      if collect_junit; then mv "$JUNIT_DIR/junit.xml" "$JUNIT_DIR/junit-pg.xml"; else rc=1; fi
    fi
    [ ! -f "$default_junit" ] || cp "$default_junit" "$JUNIT_DIR/junit.xml"
    if [ "${TOOLAAH_REQUIRE_PG:-}" = "1" ]; then
      local skips
      skips="$(cat "$SCRATCH"/*.out 2>/dev/null | grep -c 'SKIP pg')"
      echo "TOOLAAH_REQUIRE_PG=1: skipped-pg lines in test output: $skips"
      [ "$skips" -eq 0 ] || rc=1
    fi
    if [ "$rc" -eq 0 ]; then record pg pass; else record pg fail; fi
  fi

  banner "coverage-gate: cargo llvm-cov report --lcov --output-path $LCOV --fail-under-lines 80"
  rm -f "$LCOV"
  mkdir -p "$(dirname "$LCOV")"
  if cargo llvm-cov report --lcov --output-path "$LCOV" --fail-under-lines 80; then
    record coverage-gate pass
  else
    record coverage-gate fail
  fi
  local line_pct=null
  if [ -f "$LCOV" ]; then
    line_pct="$(awk -F: '$1=="LF"{lf+=$2} $1=="LH"{lh+=$2} END{if (lf) printf "%.2f", 100*lh/lf; else print "null"}' "$LCOV")"
    echo "line coverage: $line_pct%"
  fi

  banner "cov-hot: tools/cov-hot --lcov $LCOV --min 100"
  : > "$SCRATCH/cov-hot.out"
  if [ ! -f "$LCOV" ]; then
    echo "no $LCOV (coverage-gate wrote none)"
    record cov-hot fail
  elif tools/cov-hot --lcov "$LCOV" --min 100 | tee "$SCRATCH/cov-hot.out"; [ "${PIPESTATUS[0]}" -eq 0 ]; then
    record cov-hot pass
  else
    record cov-hot fail
  fi

  banner "ui: npm ci --prefer-offline && npm test (toolaah-ui)"
  if (cd toolaah-ui && npm ci --prefer-offline && npm test); then record ui pass; else record ui fail; fi

  banner "holdout: $HIDDEN_GATE <repo root> $JOB_ID"
  if [ ! -x "$HIDDEN_GATE" ]; then
    echo "holdout helper missing or not executable"
    record holdout fail
  elif "$HIDDEN_GATE" "$ROOT" "$JOB_ID"; then
    record holdout pass
  else
    record holdout fail
  fi

  banner "summary: $OUT/summary.json"
  local exit_code=0 s
  for s in "${STATUSES[@]}"; do [ "$s" != fail ] || exit_code=1; done
  STEPS="$(paste -d= <(printf '%s\n' "${NAMES[@]}") <(printf '%s\n' "${STATUSES[@]}"))" \
    RUN=linux COMMIT="$(git rev-parse --short HEAD)" LINE_PCT="$line_pct" PG_STATE="$pg_state" \
    EXIT_CODE="$exit_code" COV_HOT="$SCRATCH/cov-hot.out" SUMMARY="$OUT/summary.json" python3 - <<'PY'
import json, os
steps = [dict(zip(("name", "status"), l.split("=", 1))) for l in os.environ["STEPS"].splitlines()]
below = []
with open(os.environ["COV_HOT"], encoding="utf-8") as f:
    for line in f:
        cols = line.rstrip("\n").split("\t")
        if len(cols) == 4 and cols[3].startswith("BELOW"):
            below.append({"name": cols[0], "crate": cols[1], "percent": float(cols[2])})
pct = os.environ["LINE_PCT"]
summary = {
    "run": os.environ["RUN"],
    "commit": os.environ["COMMIT"],
    "steps": steps,
    "line_coverage_percent": None if pct == "null" else float(pct),
    "hot_paths_below": below,
    "pg": os.environ["PG_STATE"],
    "exit": int(os.environ["EXIT_CODE"]),
}
with open(os.environ["SUMMARY"], "w", encoding="utf-8") as f:
    json.dump(summary, f, indent=2)
    f.write("\n")
for s in steps:
    print(f"  {s['name']:<14} {s['status']}")
print(f"  line coverage  {pct}%")
print(f"  hot paths below 100%: {len(below)}")
print(f"  exit           {summary['exit']}")
PY
  return "$exit_code"
}

main 2>&1 | redact | tee "$OUT/linux.log"
exit "${PIPESTATUS[0]}"
