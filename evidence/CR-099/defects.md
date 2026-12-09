# CR-099 defects and drift for the merger

Slice 1 of issue #691: `GET /v1/status` serves the core process `rss_bytes` (`VmRSS` from
`/proc/self/status`, read at request time, Linux only). Items below are outside this job's
owned paths or scope, so they are recorded here and not fixed.

## 1. Live `bench_rss` run pending

- What: no `bench.log`. A short `bash ops/bench/common/run.sh --target 127.0.0.1:8080
  --duration-s 60` needs a booted core, and a prod core-bin exits 4 at boot: `Read` (M26) and
  `Metrics` (M35) are unset (`crates/toolaah-core-bin/src/wire/read.rs`;
  `evidence/U2.00q/remaining.md` row "`Read` (M26), `Metrics` (M35)"; asserted by
  `wire_read_in_wire_all` in `crates/toolaah-core-bin/tests/wire_read.rs`). #617 / PR #672 did
  not set the `Read` slot and no Db-backed `StatusStore` exists.
- Covered instead by `crates/toolaah-core-bin/tests/status_rss.rs`, which starts the real app
  (`spawn_app`) with a `MockRead` and reads `/v1/status` over TCP: `rss_bytes > 0` on Linux.
  The `bench_rss` parser test reads the same response shape.
- Owner: the follow-up CR that wires `Read` in core-bin; then run the command above and attach
  the output (`rss: samples=<n> missing=0`).

## 2. Hops / NFR-1 still not measured

- `GET /v1/status/hops`, the in-process t0..t7 histograms and `Metrics` wiring are left for the
  follow-up CR (intake rescope). `bench_rss` still prints `hops t0..t7: not available` and NFR-1
  is `not measured` (`ops/bench/common/README.md`).

## 3. No native Windows reading

- On non-Linux targets `process_rss_bytes()` is `None` and `/v1/status` leaves `rss_bytes` out.
  A native reading needs a new dependency (`windows-sys` or similar), which the spec rules out.
  `bench_rss --cgroup-file` stays the alternative source.

## Doc drift (files this job does not own)

- `evidence/U2.18/defects.md` item 1 ("`GET /status` has no RSS field") is now closed by this
  branch: `contracts/openapi/paths/read.yaml` `/status` 200 has the optional `rss_bytes`
  (int64, minimum 0) and core serves it.
- `04-lld/00-contracts-api.md` §4, the `/dashboard, /status, /pending, /events` row, has no
  `rss_bytes`; it should note that `/status` adds the optional `rss_bytes` (CR-099).
