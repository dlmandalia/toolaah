#!/usr/bin/env bash

# NFR-timed ATs (factory/nfr-timed.md): cargo takes a shared perf.lock so a
# timing test holding the exclusive lock never races a compile. A cargo test
# whose filter matches nfr_timed / nfr_perf / AT-NFR- goes through run-nfr-timed
# (exclusive, single-threaded, quiet slot). Budgets are never loosened.
FACTORY_ROOT="$(cd "$(dirname "$0")" && pwd)"
_nfr_or_shared() {
  local nfr=0 a
  for a in "$@"; do
    case "$a" in
      *nfr_timed*|*nfr-timed*|*nfr_perf*|*nfr-perf*|*AT-NFR-*) nfr=1 ;;
    esac
  done
  if [ "$nfr" -eq 1 ] && [ -x "$FACTORY_ROOT/bin/run-nfr-timed" ]; then
    "$FACTORY_ROOT/bin/run-nfr-timed" -- "$@"
  elif [ -x "$FACTORY_ROOT/bin/with-perf-lock" ]; then
    "$FACTORY_ROOT/bin/with-perf-lock" shared -- "$@"
  else
    "$@"
  fi
}
# toolaah factory checks. Exit 0 only when the branch is fit to review.
# The gate runs this from the main checkout with the job worktree as cwd.
# Keep it fast, deterministic and non-interactive: no watch modes, no prompts,
# nothing that rewrites files (no --fix, no --update-snapshots).
#
# W0 exit (03-hld-waves.md): cargo check + npm run build green on stubs.
# Access is tailnet-only; this phase has no login/auth checks.
set -euo pipefail

# CR-079: toolaah-outbox pg-tests in require mode, run after the workspace tests.
# URL: $HOME/.config/toolaah/test-pg-url if readable, else TOOLAAH_TEST_PG_URL,
# else TOOLAAH_TEST_DB_URL. Fail when it is unset/empty or its host:port does not
# accept a connection; never echo the URL. Both variables get the same value.
_pg_tests_preflight() {
  local url="${TOOLAAH_TEST_PG_URL:-}"
  if [ -r "$HOME/.config/toolaah/test-pg-url" ]; then
    url="$(tr -d '\r\n' < "$HOME/.config/toolaah/test-pg-url")"
  fi
  [ -n "$url" ] || url="${TOOLAAH_TEST_DB_URL:-}"
  if [ -z "$url" ]; then
    echo "pg-tests: TOOLAAH_TEST_PG_URL (and TOOLAAH_TEST_DB_URL) is unset or empty" >&2
    return 1
  fi
  local hp="${url#*://}"
  hp="${hp##*@}"; hp="${hp%%/*}"; hp="${hp%%\?*}"
  local host="${hp%%:*}" port=5432
  [[ "$hp" == *:* ]] && port="${hp##*:}"
  if ! timeout 5 bash -c 'exec 3<>"/dev/tcp/$0/$1"' "$host" "$port" 2>/dev/null; then
    echo "pg-tests: PostgreSQL at TOOLAAH_TEST_PG_URL is unreachable" >&2
    return 1
  fi
  echo "pg-tests: PostgreSQL reachable"
  export TOOLAAH_TEST_PG_URL="$url" TOOLAAH_TEST_DB_URL="$url"
}

echo "toolaah checks in $PWD"

# Per-job temp dir (03:45): e2e snapshots std::env::temp_dir(), so concurrent
# jobs must not share /tmp (AT-NFR / U1.82 leak into toolaah-e2e).
if [ -z "${TMPDIR:-}" ]; then
  _id="${FACTORY_JOB_ID:-shared}"
  TMPDIR="${HOME}/.toolaah-factory/tmp/${_id}"
  mkdir -p "$TMPDIR"
  export TMPDIR
fi


if [[ -f Cargo.toml ]]; then
  if [[ -f Cargo.lock ]]; then
    _nfr_or_shared cargo check --workspace --locked
    _nfr_or_shared cargo test --workspace --locked
    _pg_tests_preflight
    _nfr_or_shared cargo test -p toolaah-outbox --locked --features pg-tests
  else
    _nfr_or_shared cargo check --workspace
    _nfr_or_shared cargo test --workspace
    _pg_tests_preflight
    _nfr_or_shared cargo test -p toolaah-outbox --features pg-tests
  fi
fi

if [[ -f toolaah-ui/package.json ]]; then
  # 2026-12-03 (Lakshmana): vitest's 60 s worker START_TIMEOUT is blown by 9p (/mnt/c) I/O
  # under load (jobs 071/100/104/111). Run the UI step from an ext4 mirror of the same tree
  # (node_modules/dist excluded); fall back to in-place if the mirror cannot be made.
  _ui_dir="$PWD/toolaah-ui"
  case "$PWD" in
    /mnt/*)
      _m="${HOME}/.toolaah-factory/ui-mirror/${FACTORY_JOB_ID:-shared}"
      rm -rf "$_m"; mkdir -p "$_m"
      if (cd "$PWD/toolaah-ui" && tar --exclude=./node_modules --exclude=./dist -cf - .) | (cd "$_m" && tar -xf -); then
        _ui_dir="$_m"
      fi
      ;;
  esac
  (
    cd "$_ui_dir"
    npm ci --prefer-offline
    npm test
    npm run build
  )
  case "$_ui_dir" in "${HOME}/.toolaah-factory/ui-mirror/"*) rm -rf "$_ui_dir" ;; esac
elif [[ -f package.json ]] && grep -q '"name"[[:space:]]*:[[:space:]]*"toolaah-ui"' package.json 2>/dev/null; then
  npm ci --prefer-offline
  npm test
  npm run build
fi

# Before the W0 scaffold exists, there is nothing to build. Pass so the
# factory can be installed on an empty main; U0.9 must make the commands above green.
if [[ ! -f Cargo.toml && ! -f toolaah-ui/package.json ]]; then
  echo "toolaah: no Cargo.toml or toolaah-ui yet (pre-scaffold). checks.sh OK."
fi

echo "toolaah checks passed"
