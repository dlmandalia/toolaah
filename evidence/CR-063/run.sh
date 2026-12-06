#!/usr/bin/env bash
# CR-063 evidence run: acceptance criteria 1-6 (migration layout, 0218 greps, the exclusion const, the
# extra_short_settlement text tests, the cr063_ Postgres tests) and the toolaah-delivery suites.
#
# Run: bash evidence/CR-063/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-063/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-063/run.sh windows <worktree>
#
# Needs the compose.test.yml `db` profile up (docker compose -f compose.test.yml --profile db up -d).
# TOOLAAH_TEST_DB_URL names the migration owner role, the superuser (cr063_note_proof_as_toolaah_app
# uses SET ROLE toolaah_app); its password is read from the git-ignored secret file into PGPASSWORD and
# never printed.
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRET=${CR063_PG_SECRET:-/mnt/c/toolaah/tests/.secrets/pg_super_password}
MIG=contracts/sql/0218_extra_short_settlement_q2_net.sql
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"

PGPASSWORD="$(tr -d '\r\n' < "$SECRET")"
export PGPASSWORD
export TOOLAAH_TEST_DB_URL=postgres://postgres@127.0.0.1:55432/toolaah_test
echo "TOOLAAH_TEST_DB_URL=$TOOLAAH_TEST_DB_URL (compose.test.yml --profile db; PGPASSWORD from tests/.secrets, not shown)"

echo
echo "\$ ls contracts/sql/ | grep -E '^021[2-9]'"
ls contracts/sql/ | grep -E '^021[2-9]'
echo
echo "\$ git diff origin/main --stat -- contracts/sql/"
git diff origin/main --stat -- contracts/sql/
echo
echo "\$ grep -c \"CREATE OR REPLACE FUNCTION event_extra_short_settlement_guard()\" $MIG"
grep -c "CREATE OR REPLACE FUNCTION event_extra_short_settlement_guard()" "$MIG"
echo "\$ grep -E \"CREATE TRIGGER|DROP TRIGGER|CREATE INDEX\" $MIG"
grep -E "CREATE TRIGGER|DROP TRIGGER|CREATE INDEX" "$MIG" || echo "(no output)"
echo "\$ grep -n \"net_kind = 'NET_EXTRA'\" $MIG; grep -n \"status = 'ISSUED'\" $MIG"
grep -n "net_kind = 'NET_EXTRA'" "$MIG"
grep -n "status = 'ISSUED'" "$MIG"
echo
echo "\$ grep -n \"ASK_EXPIRY_EXCLUDE_CARRY_SETTLE: &str\" crates/toolaah-delivery/src/carry_settle_ask/hook.rs"
grep -n "ASK_EXPIRY_EXCLUDE_CARRY_SETTLE: &str" crates/toolaah-delivery/src/carry_settle_ask/hook.rs

filter() { grep -E '^(test |running [1-9])|SKIP|^error|FAILED' | grep -v ' 0 passed; 0 failed' || true; }

echo
echo "\$ cargo test --locked -p toolaah-delivery --test carry_settle_ask carry_settle_ask_expiry_exclusion_const_exact"
cargo test --locked -p toolaah-delivery --test carry_settle_ask carry_settle_ask_expiry_exclusion_const_exact 2>&1 | filter
echo
echo "\$ cargo test --locked -p toolaah-delivery -- extra_short_settlement"
cargo test --locked -p toolaah-delivery -- extra_short_settlement 2>&1 | filter
echo
echo "\$ cargo test --locked -p toolaah-delivery --features postgres -- cr063_ --nocapture"
rc=0
out=$(cargo test --locked -p toolaah-delivery --features postgres -- cr063_ --nocapture 2>&1) || rc=$?
filter <<<"$out"
grep -A3 'panicked' <<<"$out" || true
echo "SKIP lines: $(grep -c 'SKIP db' <<<"$out" || true)"
echo "exit=$rc"
echo
echo "\$ cargo test --locked -p toolaah-delivery --features postgres"
rc2=0
out=$(cargo test --locked -p toolaah-delivery --features postgres -- --nocapture 2>&1) || rc2=$?
grep -E '^(test result|running [1-9])|Running|SKIP|FAILED' <<<"$out"
grep -A3 'panicked' <<<"$out" || true
echo "SKIP lines: $(grep -c 'SKIP db' <<<"$out" || true)"
echo "exit=$rc2"
# No `exit`: under `wsl -- bash -l` the exit builtin runs ~/.bash_logout (clear_console, exit 1).
(( rc == 0 && rc2 == 0 ))
