#!/usr/bin/env bash
# CR-089 bisect (spec requirement 1): a16_shared_trade_shows_once and
# g61_5_members_pending_zero_and_fulfilled_gone at each given commit, on the server named by
# TOOLAAH_TEST_PG_URL (a PostgreSQL 16 trust cluster, crates/toolaah-read/tests/delivery_net_g7/
# README.md). Each commit is exported with `git archive` into a temp dir (no worktree, no checkout
# of the repo is touched), the two tests run there with every contracts/sql migration of that
# commit, and the dir is removed.
#
# Run: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#        bash evidence/CR-089/bisect.sh <worktree> <sha>... 2>&1 | tee evidence/CR-089/bisect.log
set -uo pipefail

wt=${1:?usage: bisect.sh <worktree> <sha>...}
shift
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2

echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm)"
echo "rustc: $(rustc --version)"
echo "from: $(git rev-parse --short HEAD) ($(git branch --show-current)), $wt"

for sha in "$@"; do
  dir=$(mktemp -d /tmp/cr089-bisect-XXXXXX)
  git archive "$sha" | tar -x -C "$dir"
  echo
  echo "## $(git log -1 --format='%h %s' "$sha")"
  echo "migrations: $(ls "$dir"/contracts/sql/*.sql | wc -l), last $(basename "$(ls "$dir"/contracts/sql/*.sql | tail -1)")"
  for t in a16_shared_trade_shows_once g61_5_members_pending_zero_and_fulfilled_gone; do
    echo
    echo "\$ cargo test -p toolaah-read --features postgres --locked --test delivery_net_g7 -- --ignored $t"
    (cd "$dir" && cargo test -p toolaah-read --features postgres --locked --test delivery_net_g7 -- --ignored "$t" 2>&1) |
      grep -E '^test |panicked|left:|right:|assertion|^test result'
    echo "exit=${PIPESTATUS[0]}"
  done
  rm -rf "$dir"
done
