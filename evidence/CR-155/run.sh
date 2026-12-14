#!/usr/bin/env bash
# CR-155 evidence run: the read-only greps and git commands quoted in defects.md. No build, no DB,
# no file is written. Every command is echoed with a leading "$ ", then its output and exit code
# (rg exits 1 on no match, which is the evidence for the "no output" rows).
#
# Run from the worktree root: bash evidence/CR-155/run.sh > evidence/CR-155/run.log 2>&1
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

# Sorted by path so the output order is the same on every run.
rg() { command rg --sort path "$@"; }

# Runs the one command string $1 as written; the log shows it verbatim.
run() {
  echo "\$ $1"
  eval "$1"
  echo "exit: $?"
  echo
}

echo "# base"
run 'git rev-parse --short origin/main'

echo "# WaFlow unset (CR-143 row a)"
run 'rg -n "impl .*ApplyDeal for" crates'
run 'rg -n "pub trait ApplyDeal" crates/toolaah-wa-flow/src/inbound_flow/mod.rs'
run 'rg -n "WaFlow. stays unset" crates/toolaah-core-bin/src/wire/wa_flow.rs'
run 'rg -n "wa_flow.is_none" crates/toolaah-core-bin/tests/wire_wa_mount.rs'
run 'rg -n "fn bridge_seams_router_token_file_bearer_then_3004|WaFlow unset" crates/toolaah-core-bin/tests/bridge_seams.rs'

echo "# a. no commodity source for a WA deal"
run 'rg -n "never sets" crates/toolaah-wa-parse/src/booking/mod.rs'
run 'rg -n "commodity|qty" crates/toolaah-wa-parse/src/booking/mod.rs'
run 'rg -n "pub (counterparty_id|commodity_id|qty|pricing_type|trade_type): " contracts/ports/src/dto.rs'
run 'rg -n "pub (commodity|qty|peti|party_raw|party_match): " contracts/ports/src/dto.rs'
run 'rg -n "fn commodity\(" contracts/ports/src/service.rs'
run 'rg -n "SYS SHALL use the entered silver peti" 02-prd-channels.md'

echo "# b. no party resolution in prod"
run 'rg -n "AliasMatcher::default|set_alias_matcher\(" crates --glob "!**/tests/**"'
run 'rg -n "derive\(Debug, Default\)|pub struct ExactAliasMatcher|by_alias: HashMap" crates/toolaah-party/src/numbers_alias/matcher.rs'
run 'rg -n "counterparty missing" crates/toolaah-trade/src/create/mod.rs'

echo "# c. no Intent -> TradeCreate rules"
run 'rg -n "TradeCreate::new\(" crates --glob "!**/tests/**"'
run 'rg -n "\bIntent\b" crates/toolaah-trade/src'
run 'rg -n "pricing_type|trade_type|PricingType" crates/toolaah-wa-flow/src crates/toolaah-wa-parse/src'
run 'rg -l "delivery_hint|unsure_fields" 04-lld'
run 'rg -n "intent.commodity.is_some" crates/toolaah-wa-flow/src/reply_edit/mod.rs'

echo "# d. trade event image and txn order through the port Tx"
run 'rg -n "pub trait Tx|async fn (commit|execute|fetch_i64)|^    (I64|Text|Bool)\(" contracts/ports/src/service.rs'
run 'rg -n "pub struct PgTx|    tx: Transaction" crates/toolaah-db/src/db/tx.rs'
run 'rg -n "async fn finish|pub\(super\) async fn insert|self.begin\(\)|written\(|self.finish\(|event.after|tx.commit\(\)" crates/toolaah-trade/src/pg/write.rs'
run 'rg -n "to_jsonb" crates/toolaah-trade/src/pg'
run 'rg -n "Param::Bool\(result" crates/toolaah-idem/src/idem/msg_claim.rs'
run 'grep -n -x -E "msg_claim|trade|outbox|ledger_head" contracts/sql/lock_order.txt'
run 'rg -n "^5\. Write txn" 04-lld/00-walkthrough.md'

echo "# scope: nothing outside evidence/CR-155 changed"
run 'git diff --name-only origin/main...HEAD -- . ":!evidence/CR-155"'
