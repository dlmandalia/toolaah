# toolaah issues W0, W2, W3

See INDEX.md for DAG/critical path.

|id|wave|deps|owned_paths (first +n; full list in issue meta)|est h|
|---|---|---|---|---|
|U0.0|0|U0.1,U0.2,U0.3,U0.4,..(10)|`waves/W0/**`|1|
|U0.1|0|-|`contracts/errors.toml` +4|1.5|
|U0.2|0|U0.1|`contracts/openapi/paths/stock.yaml` +6|1.5|
|U0.3|0|U0.1|`contracts/openapi/paths/wa.yaml` +6|1.5|
|U0.4|0|-|`contracts/sql/000[0-9]_*.sql` +1|1.5|
|U0.5|0|U0.4|`contracts/sql/001[0-9]_*.sql` +2|1.5|
|U0.6|0|-|`contracts/schemas/**` +1|1.5|
|U0.7|0|U0.1,U0.2,U0.3|`contracts/ports/**` +1|2|
|U0.8|0|-|`contracts/types/**` +3|2|
|U0.9|0|-|`Cargo.toml` +64|2|
|U0.10|0|U0.1,U0.2,U0.3,U0.4,..(9)|`crates/toolaah-api/src/gen/**` +5|1.5|
|U2.00|2|U2.01,U2.02,U2.03,U2..(23)|`waves/W2/**`|1|
|U2.01|2|U1.0|`crates/toolaah-core-bin/src/main.rs` +6|1.5|
|U2.02|2|U2.01|`crates/toolaah-core-bin/src/workers/outbox.rs` +9|1.5|
|U2.03|2|U2.01|`crates/toolaah-core-bin/src/config.rs` +3|1.5|
|U2.04|2|U2.01|`crates/toolaah-core-bin/src/wire/trades.rs` +2|1.5|
|U2.05|2|U2.01|`crates/toolaah-core-bin/src/wire/stock_alloc.rs` +2|1.5|
|U2.06|2|U2.01|`crates/toolaah-core-bin/src/wire/docs.rs` +2|1.5|
|U2.07|2|U2.01|`crates/toolaah-core-bin/src/wire/admin.rs` +2|1.5|
|U2.08|2|U2.01,U2.02|`crates/toolaah-core-bin/src/wire/wa.rs` +2|1.5|
|U2.09|2|U2.01,U2.02|`crates/toolaah-core-bin/src/wire/read.rs` +2|1.5|
|U2.10|2|U2.04|`toolaah-ui/src/api/client.ts` +3|1.5|
|U2.11|2|U2.09|`toolaah-ui/src/api/sse.ts` +2|1.5|
|U2.12|2|U2.08|`toolaah-wa-bridge/src/live/**` +3|1.5|
|U2.13|2|U2.08|`ops/smoke/ai-chain.sh` +3|1.5|
|U2.14|2|U2.01,U2.02,U2.03|`deploy/compose.yaml` +6|1.5|
|U2.15|2|U2.14|`deploy/site/vps/**` +2|1.5|
|U2.16|2|U2.07|`crates/toolaah-sheet/src/bin/sheet_dry_run.rs` +3|1.5|
|U2.17|2|U1.0|`crates/toolaah-alloc-engine/benches/solve_100.rs` +2|1.5|
|U2.18|2|U2.14|`crates/toolaah-metrics/src/bin/bench_rss.rs` +2|1.5|
|U2.19|2|U1.0|`ops/model-check/**` +1|1.5|
|U2.20|2|U1.0|`ops/ci-runner/**` +2|1.5|
|U2.21|2|U1.0|`tests/golden/booking/**` +2|1.5|
|U2.22|2|U2.21|`tests/e2e/replay/**` +1|1.5|
|U2.24|2|U2.15|`ops/backup-run/**` +1|1.5|
|U3.00|3|U3.01,U3.02,U3.02a,U..(28)|`waves/W3/**` +1|1|
|U3.01|3|U2.00|`tests/e2e/report/**` +1|1.5|
|U3.02|3|U3.02a,U3.02b,U3.02c|(umbrella, none)|0|
|U3.02a|3|U2.00|`tests/e2e/latency/lib/**` +3|1.5|
|U3.02b|3|U2.00|`tests/e2e/latency/ai/**` +2|1|
|U3.02c|3|U2.00|`tests/e2e/latency/ui/**` +2|1.5|
|U3.03|3|U2.00|`tests/e2e/ui/**` +1|1.5|
|U3.04|3|U2.00|`defects/sweep-1-30.md` +2|1|
|U3.05|3|U2.00|`defects/sweep-31-60.md` +2|1|
|U3.06|3|U2.00|`defects/sweep-61-90.md` +2|1|
|U3.07|3|U2.00|`defects/sweep-91-123-nfr.md` +2|1|
|U3.08|3|U2.00|`evidence/xos-linux/**` +1|1.5|
|U3.09|3|U2.00|`evidence/xos-win/**` +1|1.5|
|U3.10|3|U2.00|`evidence/drill-promote/**` +3|1|
|U3.11|3|U2.00|`evidence/g7-c1/**` +2|1.5|
|U3.12|3|U3.12a,U3.12b,U3.12c,U3.12d|(umbrella, none)|0|
|U3.12a|3|U2.00,U3.02a|`evidence/g7-c2a/**` +2|2|
|U3.12b|3|U2.00,U3.02a|`evidence/g7-c2b/**` +2|1|
|U3.12c|3|U2.00,U3.02a|`evidence/g7-c2c/**` +2|2|
|U3.12d|3|U2.00,U3.02a|`evidence/g7-c2d/**` +2|2|
|U3.13|3|U2.00|`evidence/g7-c3/**` +2|1.5|
|U3.14|3|U2.00|`evidence/g7-c4/**` +2|1.5|
|U3.15|3|U2.00|`evidence/g7-c5/**` +2|1.5|
|U3.16|3|U3.04,U3.05,U3.06,U3.07|`evidence/U3.16/**`|1.5|
|U3.17|3|U3.04,U3.05,U3.06,U3.07|`evidence/U3.17/**`|1.5|
|U3.18|3|U3.04,U3.05,U3.06,U3.07|`evidence/U3.18/**`|1.5|
|U3.19|3|U3.04,U3.05,U3.06,U3.07|`evidence/U3.19/**`|1.5|
|U3.20|3|U3.04,U3.05,U3.06,U3.07|`evidence/U3.20/**`|1.5|
|U3.21|3|U2.00,U2.24|`evidence/restore-drill/**` +1|1|
