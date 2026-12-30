#!/usr/bin/env bash
# M27 sheet import (CR-208; packaging/IMPORT.md). Runs sheet_import with --apply: one transaction
# that commits only when no row is rejected and every count and kg total reconciles. A re-run on
# the same files commits nothing new. The report is <prefix>.md and <prefix>.json.
#
#   bash ops/sheet/import.sh --config <site.toml> [--parties <csv>] [--contacts <csv>] \
#     [--vaults <csv>] [--bookings <csv>] --report <path prefix>
#
# Arguments pass through unchanged; there is no default config. A site other than `test` also
# needs the operator's own confirm-prod flag (packaging/IMPORT.md); this script never adds it.
# Exits with the binary's code: 0 committed, 2 usage, config, password-file or input error (or a
# production apply without that flag), 3 database error, 4 rows rejected, 5 reconciliation
# mismatch.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
exec cargo run -p toolaah-sheet --features postgres --bin sheet_import -- "$@" --apply
