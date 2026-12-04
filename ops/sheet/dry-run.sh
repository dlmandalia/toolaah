#!/usr/bin/env bash
# M27 sheet import dry run (U2.16; 04-lld/02-w2-ops.md §1). Read-only: no DB writes.
#
#   bash ops/sheet/dry-run.sh --config <site toml> --input <export csv> [--out <report csv>]
#
# With no arguments it passes --config tests/site/primary.toml. Exits with the
# binary's code: 0 run complete, 2 usage or I/O error, 3 DB validation unavailable.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
if [[ $# -eq 0 ]]; then
  set -- --config tests/site/primary.toml
fi
exec cargo run -p toolaah-sheet --bin sheet_dry_run -- "$@"
