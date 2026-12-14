#!/usr/bin/env bash
# CR-143 evidence run: the new wire_wa_mount (live DB on, every case run, none may skip), the
# unchanged wire_wa (4 pass, 9 ignored, as on origin/main), clippy, and the acceptance greps.
#
# Run: bash evidence/CR-143/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-143/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-143/run.sh windows <worktree>
# The DB URL is read from the untracked ~/.config/toolaah/test-pg-url (the file factory/checks.sh
# reads) and never printed; every output line is masked for postgres:// URLs.
set -uo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
URL_FILE=${URL_FILE:-"$HOME/.config/toolaah/test-pg-url"}
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

if cargo nextest --version >/dev/null 2>&1; then
  NEXTEST=1
else
  NEXTEST=0
fi

failed=0
LINES='^\s+(PASS|FAIL|SKIP|Starting|Summary)|panicked|SKIP db|^\s+(left|right):|assertion|^error|^test |test result|Finished'
# Runs "$@"; the exit code, then the matching lines (masked).
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$LINES" | mask
}

# `cargo nextest run` with the args, or the `cargo test` fallback.
tests() {
  local target=$1 ignored=$2
  if [ "$NEXTEST" = 1 ]; then
    if [ "$ignored" = all ]; then
      run cargo nextest run --locked -p toolaah-core-bin --test "$target" --run-ignored all
    else
      run cargo nextest run --locked -p toolaah-core-bin --test "$target"
    fi
  elif [ "$ignored" = all ]; then
    run cargo test --locked -p toolaah-core-bin --test "$target" -- --include-ignored
  else
    run cargo test --locked -p toolaah-core-bin --test "$target"
  fi
}

if [ -r "$URL_FILE" ]; then
  TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
  export TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1
  echo
  echo "## wire_wa_mount, live DB (TOOLAAH_TEST_DB_URL=postgres://*** from $URL_FILE, TOOLAAH_REQUIRE_PG=1)"
  tests wire_wa_mount all
  unset TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG
else
  echo "no $URL_FILE: live DB run not possible"
  failed=1
fi

echo
echo "## wire_wa unchanged (AC5: 4 pass, 9 ignored, as on origin/main)"
tests wire_wa default

echo
echo "## clippy"
run cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings

echo
echo "## acceptance greps"
echo "\$ grep -nE '^toolaah-wa-flow|^toolaah-wa-parse|^hyper' crates/toolaah-core-bin/Cargo.toml"
grep -nE '^toolaah-wa-flow|^toolaah-wa-parse|^hyper' crates/toolaah-core-bin/Cargo.toml
echo "\$ git diff origin/main...HEAD -- crates/toolaah-core-bin/Cargo.toml Cargo.lock"
git diff origin/main...HEAD -- crates/toolaah-core-bin/Cargo.toml Cargo.lock
echo "\$ head -1 crates/toolaah-core-bin/src/wire/wa_flow.rs"
head -1 crates/toolaah-core-bin/src/wire/wa_flow.rs
echo "\$ grep -nE 'set_wa_flow|MemStore|tokio::time::(sleep|timeout)|Instant::now|unsafe' crates/toolaah-core-bin/src/wire/wa_flow.rs (no output = none)"
grep -nE 'set_wa_flow|MemStore|tokio::time::(sleep|timeout)|Instant::now|unsafe' crates/toolaah-core-bin/src/wire/wa_flow.rs && failed=1
echo "\$ grep -n sleep_until crates/toolaah-core-bin/src/wire/wa_flow.rs"
grep -n sleep_until crates/toolaah-core-bin/src/wire/wa_flow.rs || failed=1
echo "\$ grep -nE 'fn set_ai_adapter_url|fn ai_adapter_url' crates/toolaah-core-bin/src/state.rs"
grep -nE 'fn set_ai_adapter_url|fn ai_adapter_url' crates/toolaah-core-bin/src/state.rs || failed=1
echo "\$ grep -nE '^(async )?fn' crates/toolaah-core-bin/tests/wire_wa_mount.rs"
grep -nE '^(async )?fn' crates/toolaah-core-bin/tests/wire_wa_mount.rs
# AC11's secret grep; the pattern is split so this file does not match itself.
SECRET="pass""word=|://[^/@ ]*:[^/@ ]*@"
echo "\$ grep -rniE <AC11 secret pattern> evidence/CR-143/ (no output = none found)"
grep -rniE "$SECRET" evidence/CR-143/ && failed=1
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(Cargo\.lock|crates/toolaah-core-bin/(Cargo\.toml|src/state\.rs|src/wire/wa_flow\.rs|tests/wire_wa_mount\.rs)|evidence/CR-143/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
