#!/usr/bin/env bash
# U2.51 evidence: the four commands of spec requirement 32, from the job worktree.
set -u
cd "$1" || exit 1
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
echo "uname: $(uname -srm)"
echo "rustc: $(rustc --version)"
rc=0
for cmd in \
  "cargo check --workspace --locked" \
  "cargo test -p toolaah-outbox --locked -- query_escalate" \
  "cargo test -p toolaah-asks --locked -- query_escalate" \
  "cargo test -p toolaah-settings --locked -- dest_jid"; do
  echo
  echo "\$ $cmd"
  $cmd 2>&1 | grep -vE '^\s+(Compiling|Checking|Blocking|Fresh) '
  st=${PIPESTATUS[0]}
  echo "exit=$st"
  [ "$st" -eq 0 ] || rc=1
done
echo
echo "overall exit=$rc"
exit $rc
