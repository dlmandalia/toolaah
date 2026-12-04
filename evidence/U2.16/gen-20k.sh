#!/usr/bin/env bash
# Writes a 20,000-row sheet export (the M27 budget size, 04-lld/01-budgets-edge.md) to $1.
set -euo pipefail
{
  echo 'row_key,booking_ref,legal_entity,party,commodity,side,qty,rate,date,old_excess'
  for ((i = 1; i <= 20000; i++)); do
    echo "Trades!$((i + 1)),B$i,Toolaah Ltd,Party $((i % 97)),Gold,buy,$((i % 50 + 1)).5,$((i % 900 + 100)).25,2026-04-01,"
  done
} > "$1"
