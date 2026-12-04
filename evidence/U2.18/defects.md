# U2.18 defects for the merger

Gaps found while building `bench_rss` (`crates/toolaah-metrics/src/bin/bench_rss.rs`).
They are outside U2.18's `owned_paths`, so they are recorded here and not fixed.
`defects/D-<nnn>.md` numbers are handed out by Lakshmana (`04-lld/02-shared-files.md`),
so these stay in the unit's evidence dir until numbered.

The tool reads core RSS and hops through one seam, the `CoreSource` trait marked
`// SEAM (U2.18):`. When the items below are fixed, only that implementation changes.

## 1. `GET /status` has no RSS field

- Where: `contracts/openapi/paths/read.yaml` `/status` returns `{items: [object], next_cursor}`
  with untyped items and no RSS field.
- Effect: `bench_rss` assumes a JSON key `rss_bytes` (it matches the `metric_rss.rss_bytes`
  column in `contracts/sql/0013_setting_metric.sql` and the `Metrics` port in
  `contracts/ports/src/service.rs`). With no such key and no `--cgroup-file`, every RSS sample
  is missing and the RSS gate FAILs.
- Owner: contracts change by CR (Lakshmana), then M35 `toolaah-metrics` (U1.107) and
  core-bin to serve the value.

## 2. No HTTP read path for t0..t7 hop histograms

- Where: hop stamps go to `metric_latency` through the M35 flush (`Metrics` port), but no
  endpoint in `contracts/openapi` reads the per path x hop t0..t7 histograms back.
- Effect: the report prints `hops t0..t7: not available (see evidence/U2.18/defects.md)` and
  NFR-1 (AI e2e p95 <= 8 s, max < 60 s) is `not measured` and does not gate.
- Owner: contracts change by CR (Lakshmana) for a read path, then M35 `toolaah-metrics`
  (U1.107) / core-bin to serve it.

## 3. Live 30-minute run pending

- What: the W2 exit run `bash ops/bench/common/run.sh` (1800 s) against
  `docker compose -p toolaah -f deploy/compose.yaml --profile primary up -d --wait` has not
  been done. U2.18's tests and evidence use an in-process fake core only. U2.14's
  `deploy/compose.yaml` (M33) is now on main and publishes core on 8080, the tool's default
  `--target`; the live run was out of scope for this build.
- Owner: U2.18 follow-up run, scheduled by the merger once the primary profile comes up
  healthy. Items 1 and 2 decide whether its RSS and NFR-1 lines can be measured.
