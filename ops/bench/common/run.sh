#!/usr/bin/env bash
# RSS / latency bench, common tooling (U2.18, M35): 04-lld/02-w2-ops.md §3.
#
# Runs crates/toolaah-metrics/src/bin/bench_rss with every argument passed through and
# exits with its exit code: 0 gate pass, 1 gate fail, 2 usage error or stack not reachable.
# U3.11-15 (ops/bench/c<n>/**) call this script read-only with their own flags; they do not
# edit ops/bench/common/**. Flags and gate numbers: ops/bench/common/README.md.
#
# Usage: bash ops/bench/common/run.sh [--target <host:port>] [--duration-s <n>]
#          [--interval-s <n>] [--cgroup-file <path>] [--bearer-file <path>] [--help]
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
status=0
cargo run --release --locked -p toolaah-metrics --bin bench_rss -- "$@" || status=$?
exit "$status"
