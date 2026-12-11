#!/usr/bin/env bash
# CR-079 evidence run: the branch's factory/checks.sh runs the toolaah-outbox pg-tests in require mode.
#
# Run: bash evidence/CR-079/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-079/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-079/run.sh windows <worktree>
#
# Runs factory/checks.sh from the worktree three times and records each exit code:
#   (b) unset: no URL variables, no readable URL file -> must fail closed
#   (c) unreachable: URL on 127.0.0.1:$CR079_DEAD_PORT, where nothing listens -> must fail closed
#   (a) green: throwaway trust-auth postgres:16 on 127.0.0.1:$CR079_PG_PORT, URL from the env -> must pass
# HOME points at an empty temp dir so $HOME/.config/toolaah/test-pg-url is never read; CARGO_HOME,
# RUSTUP_HOME and the npm cache stay pinned to the real ones. Every URL is logged as <redacted>.
# Exit 0 only when (a) passed and (b) and (c) failed with the expected message.
set -uo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
# Ports above the Linux ephemeral range (32768-60999): under load docker can't bind one in it.
PORT=${CR079_PG_PORT:-61260}
DEAD_PORT=${CR079_DEAD_PORT:-61261}
cd "$ROOT" || exit 1
unset TOOLAAH_TEST_PG_URL TOOLAAH_TEST_DB_URL

export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export npm_config_cache="${npm_config_cache:-$HOME/.npm}"
FAKE_HOME=$(mktemp -d)
trap 'rm -rf "$FAKE_HOME"' EXIT

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"
echo "HOME for the runs: empty temp dir ($(ls -A "$FAKE_HOME" | wc -l) entries); URL file readable there: $([ -r "$FAKE_HOME/.config/toolaah/test-pg-url" ] && echo yes || echo no)"
rc=0

redact() { sed -E 's#postgres(ql)?://[^[:space:]"]*#<redacted>#g'; }

# checks: runs the branch's factory/checks.sh with HOME=$FAKE_HOME; sets $status, $out and $pg
# ($pg is the output from the first pg-tests: line on, i.e. the toolaah-outbox pg-tests step only;
# other crates also have tests/pg targets in the workspace run).
checks() {
  echo "\$ HOME=<empty tmp> bash factory/checks.sh"
  out=$(HOME="$FAKE_HOME" bash factory/checks.sh 2>&1)
  status=$?
  out=$(redact <<<"$out")
  local ws
  ws=$(sed -n '/^pg-tests:/q;p' <<<"$out")
  pg=$(sed -n '/^pg-tests:/,$p' <<<"$out")
  echo "workspace cargo test: $(grep -c '^test result: ok' <<<"$ws") ok, $(grep -c '^test result: FAILED' <<<"$ws") FAILED"
  grep -E '^pg-tests:' <<<"$out"
  echo "cargo test -p toolaah-outbox --features pg-tests output:"
  grep -E 'Running|^test result|panicked|^error' <<<"$pg" | grep -v '^pg-tests:' | sed -E 's/ \(.*//'
  echo "toolaah-outbox pg/raw_sql_* targets run: $(grep -cE 'Running tests/(pg|raw_sql_[a-z_]+)/' <<<"$pg")"
  grep -E '^toolaah checks passed' <<<"$out"
  echo "exit: $status"
}

echo
echo "== (b) unset: TOOLAAH_TEST_PG_URL and TOOLAAH_TEST_DB_URL unset, no URL file"
checks
if [ "$status" -eq 0 ] || ! grep -q '^pg-tests: .* is unset or empty' <<<"$out" \
  || grep -qE 'Running tests/(pg|raw_sql_)' <<<"$pg"; then rc=1; fi
echo "(b) $([ "$status" -ne 0 ] && echo 'failed closed (expected)' || echo 'PASSED (unexpected)')"

echo
echo "== (c) unreachable: URL on 127.0.0.1:$DEAD_PORT (no listener)"
if timeout 2 bash -c 'exec 3<>"/dev/tcp/$0/$1"' 127.0.0.1 "$DEAD_PORT" 2>/dev/null; then
  echo "port $DEAD_PORT has a listener; pick another CR079_DEAD_PORT"; exit 1
fi
export TOOLAAH_TEST_PG_URL="postgres://postgres@127.0.0.1:$DEAD_PORT/postgres"
echo "TOOLAAH_TEST_PG_URL=$TOOLAAH_TEST_PG_URL" | redact
checks
if [ "$status" -eq 0 ] || ! grep -q '^pg-tests: .* is unreachable' <<<"$out" \
  || grep -qE 'Running tests/(pg|raw_sql_)' <<<"$pg"; then rc=1; fi
echo "(c) $([ "$status" -ne 0 ] && echo 'failed closed (expected)' || echo 'PASSED (unexpected)')"
unset TOOLAAH_TEST_PG_URL

echo
echo "== (a) green: trust-auth postgres:16 on 127.0.0.1:$PORT, URL from the environment"
name=cr079-pg16
docker rm -f "$name" >/dev/null 2>&1
docker run -d --name "$name" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  -p "127.0.0.1:$PORT:5432" postgres:16 >/dev/null || { echo "docker run failed"; exit 1; }
# The image restarts the server after init; wait for the post-init log line.
for _ in $(seq 60); do docker logs "$name" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
for _ in $(seq 60); do docker exec "$name" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
echo "server: $(docker exec "$name" postgres --version)"
export TOOLAAH_TEST_PG_URL="postgres://postgres@127.0.0.1:$PORT/postgres"
echo "TOOLAAH_TEST_PG_URL=$TOOLAAH_TEST_PG_URL (trust, no password); TOOLAAH_TEST_DB_URL unset" | redact
checks
if [ "$status" -ne 0 ] || ! grep -q '^toolaah checks passed' <<<"$out" \
  || [ "$(grep -cE 'Running tests/(pg|raw_sql_[a-z_]+)/' <<<"$pg")" -lt 3 ]; then rc=1; fi
echo "(a) $([ "$status" -eq 0 ] && echo 'passed (expected)' || echo 'FAILED (unexpected)')"
docker rm -f "$name" >/dev/null
unset TOOLAAH_TEST_PG_URL

echo
echo "result: $([ "$rc" -eq 0 ] && echo ok || echo FAILED)"
exit "$rc"
