#!/usr/bin/env bash
# Fake U3.02b local path driver for ops/bench/c2/c/run.sh. Logs its argv to
# ../calls.log, prints the case fixture ../lines.tsv and exits with the number
# in ../exit (0 when that file is absent).
root=$(cd "$(dirname "$0")/.." && pwd)
printf 'driver%s\n' "$(printf ' %s' "$@")" >>"$root/calls.log"
[[ -f $root/lines.tsv ]] && cat "$root/lines.tsv"
code=0
[[ -f $root/exit ]] && code=$(<"$root/exit")
exit "$code"
