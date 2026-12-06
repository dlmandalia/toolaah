#!/usr/bin/env bash
# CR-078 evidence run: toolaah-outbox PostgreSQL tests are opt-in (`pg-tests`) and run in require mode.
#
# Run: bash evidence/CR-078/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-078/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-078/run.sh windows <worktree>
#
# linux runs (a), (b), (c) and (d); windows runs (a) only (there is no Windows PG job).
# (b) starts a throwaway trust-auth postgres:16 container on 127.0.0.1:$CR078_PG_PORT (no password).
# (d) runs the factory/checks.sh pg-tests step against the local test PG (URL from the untracked
# file; never printed).
set -uo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
PORT=${CR078_PG_PORT:-58250}
cd "$ROOT" || exit 1
unset TOOLAAH_TEST_PG_URL TOOLAAH_TEST_DB_URL

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"
rc=0

echo
echo "== (a) default workspace run, TOOLAAH_TEST_PG_URL and TOOLAAH_TEST_DB_URL unset"
echo "\$ cargo test --workspace --locked"
out=$(cargo test --workspace --locked 2>&1)
status=$?
echo "test result lines: $(grep -c '^test result: ok' <<<"$out") ok, $(grep -c '^test result: FAILED' <<<"$out") FAILED, $(grep -c panicked <<<"$out") panics"
grep -E '^test .* FAILED$|^error: test failed' <<<"$out"
echo "exit: $status"
[ "$status" -eq 0 ] || rc=1
echo "toolaah-outbox targets run:"
grep -E 'Running .*toolaah-outbox' <<<"$out"
echo "toolaah-outbox gated targets (tests/pg, raw_sql_*) in output: $(grep -cE 'toolaah-outbox/(tests/pg/|tests/raw_sql_)|toolaah-outbox/[0-9a-f]+/out/(pg|raw_sql_[a-z_]+)-' <<<"$out")"
echo "raw_sql_constraints mentions in output: $(grep -c raw_sql_constraints <<<"$out")"
echo "scaffold::at_nfr_4_a: $(grep -E 'scaffold::at_nfr_4_a' <<<"$out")"

if [ "$RUN" = linux ]; then
  echo
  echo "== (c) pg-tests on, both URL variables unset (require mode)"
  echo "\$ cargo test -p toolaah-outbox --locked --features pg-tests --test raw_sql_constraints"
  out=$(cargo test -p toolaah-outbox --locked --features pg-tests --test raw_sql_constraints 2>&1)
  status=$?
  grep -E '^test result' <<<"$out"
  grep -m1 -A1 'panicked' <<<"$out"
  echo "exit: $status (expected non-zero)"
  [ "$status" -ne 0 ] || rc=1

  echo
  echo "== (b) pg-tests on, trust-auth postgres:16 on 127.0.0.1:$PORT"
  name=cr078-pg16
  docker rm -f "$name" >/dev/null 2>&1
  docker run -d --name "$name" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
    -p "127.0.0.1:$PORT:5432" postgres:16 >/dev/null || { echo "docker run failed"; exit 1; }
  # The image restarts the server after init; wait for the post-init log line.
  for _ in $(seq 60); do docker logs "$name" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
  for _ in $(seq 60); do docker exec "$name" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
  echo "server: $(docker exec "$name" postgres --version)"
  export TOOLAAH_TEST_PG_URL="postgres://postgres@127.0.0.1:$PORT/postgres"
  export TOOLAAH_TEST_DB_URL="$TOOLAAH_TEST_PG_URL"
  echo "TOOLAAH_TEST_PG_URL=TOOLAAH_TEST_DB_URL=$TOOLAAH_TEST_PG_URL (trust, no password)"
  for cmd in "cargo test -p toolaah-outbox --locked --features pg-tests" \
    "cargo test -p toolaah-outbox --locked --features pg-tests --test raw_sql_query_escalate -- --include-ignored" \
    "cargo clippy -p toolaah-outbox --all-targets --locked --features pg-tests -- -D warnings"; do
    echo "\$ $cmd"
    out=$($cmd 2>&1)
    status=$?
    grep -E 'Running|^test result|panicked|^(warning|error)' <<<"$out" | sed -E 's/ \(.*//'
    echo "exit: $status"
    [ "$status" -eq 0 ] || rc=1
  done
  docker rm -f "$name" >/dev/null
  unset TOOLAAH_TEST_PG_URL TOOLAAH_TEST_DB_URL

  echo
  echo "== (d) factory/checks.sh pg-tests step (_pg_tests) with the local test PG"
  stub='_nfr_or_shared() { "$@"; }'
  for case in unset unreachable local; do
    case $case in
      unset) url= ;;
      unreachable) url=postgres://postgres@127.0.0.1:1/postgres ;;
      local) url="$(tr -d '\r\n' < /home/dipen/.config/toolaah/test-pg-url)" ;;
    esac
    echo "\$ _pg_tests   # TOOLAAH_TEST_PG_URL: $case"
    out=$(TOOLAAH_TEST_PG_URL="$url" bash -c "set -euo pipefail; $stub; source <(sed -n '/^_pg_tests()/,/^}/p' factory/checks.sh); _pg_tests" 2>&1)
    status=$?
    grep -E '^pg-tests:|Running|^test result|panicked' <<<"$out" | sed -E 's/ \(.*//'
    echo "exit: $status"
    if [ "$case" = local ]; then [ "$status" -eq 0 ] || rc=1; else [ "$status" -ne 0 ] || rc=1; fi
    if [ -n "$url" ] && grep -qF "$url" <<<"$out"; then echo "URL ECHOED"; rc=1; fi
  done
fi
echo
echo "result: $([ "$rc" -eq 0 ] && echo ok || echo FAILED)"
exit "$rc"
