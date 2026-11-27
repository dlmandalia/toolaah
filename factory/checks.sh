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
  else
    _nfr_or_shared cargo check --workspace
    _nfr_or_shared cargo test --workspace
  fi
fi

if [[ -f toolaah-ui/package.json ]]; then
  (
    cd toolaah-ui
    npm ci --prefer-offline
    npm test
    npm run build
  )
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
