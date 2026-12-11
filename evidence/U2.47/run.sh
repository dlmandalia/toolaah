#!/usr/bin/env bash
# U2.47 evidence: the four commands of spec requirement 22, from the job worktree.
set -u
cd "$1" || exit 1
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cargo-target/368}"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
echo "uname: $(uname -srm)"
echo "rustc: $(rustc --version)"
rc=0
for cmd in \
  "cargo test -p toolaah-outbox -- booking_post" \
  "cargo test -p toolaah-trade -- booking_post_hook" \
  "cargo test -p toolaah-notify -- held_alert" \
  "cargo check -p toolaah-outbox --features postgres"; do
  echo
  echo "\$ $cmd"
  $cmd 2>&1
  st=$?
  echo "exit=$st"
  [ "$st" -eq 0 ] || rc=1
done
echo
echo "overall exit=$rc"
exit $rc
