# U2.17 defects (M11 solve bench gate misses)

First checked 2026-12-04 against `origin/main` `d1cfeb7` (U1.20, U1.21 and U1.22
merged). Re-checked 2026-12-04 after merging `origin/main` with CR-041 (#437/#441),
and again after rebasing on `origin/main` `d92d023` with CR-048 (#487, PR #521).
Spec requirement 13: gate misses and API gaps are recorded here and sent back to
the merger. The bench gates are not lowered and no solver code is changed here.

## D1: no public `solve` entry point in `toolaah-alloc-engine` (closed by CR-041)

On `d1cfeb7` the crate exposed only `pins::split_pins`, `fifo::fifo_order` and
`least_excess::least_excess`, with no `solve(input) -> plan` and no
`impl AllocEngine`. `red.log` is the compile failure of
`toolaah_alloc_engine::solve` from then.

CR-041 added `toolaah_alloc_engine::solve::solve(&SolveInput, &AtomicBool, &Bump)`
and `Solver: AllocEngine`. The bench now calls `solve::solve` directly, with one
reused 8 MB `Bump` per pass; its own chained stand-in is gone.

## D2: 11 heap blocks per solve, gate is <= 1 (closed by CR-041)

On `d1cfeb7` the dhat pass gave `allocs_per_iter=11` (`split_pins` 8,
`fifo_order` 2, `least_excess` 0, `Plan.lines` 1). CR-041 made pins and FIFO
Bump/ArrayVec-backed. The re-run gives
`GATE bench_alloc_engine_solve/100 ... peak_mb=8.01 allocs_per_iter=1 PASS`
(`linux.log`, `windows.log`).

## D3: largest trade size the 1 s cap must cover (answered by the D3 ruling and CR-048)

`least_excess` is an exact depth-first search that stops early only on a
zero-excess cover of minimum size, so its cost grows as C(bars, bars per
trade). Exploratory runs on `d1cfeb7` with up to 2 / 3 / 4 / 5 bars per trade
gave 100-bar p99.9 of 6.3 / 2.7 / 19.6 / 50.5 ms; trades of tens of bars hit the
1 s cancel (`Deadline`). The seeded 10 / 50 / 100-bar inputs (1-4 bars of 30 kg
per trade) pass every gate.

The question (largest trade the 1 s cap must cover) stays open with Dipen as a
product decision. The D3 sizing ruling of 2026-12-04 (Lakshmana, data Sugriva,
2x headroom over sheets 29-10..3-12) asks M11 to meet the 1 s limit up to
3,800 kg / 130 peti per booking, 3,800 kg / 120 bars per delivery, 24 open
serials or 4,200 kg per party, and 84 open bookings or 10,650 kg in total, and
asks this bench to cover the 120-bar x 24-serial case. The bench now has that
case as `bench_alloc_engine_solve/120x24`: 120 bars of 31 kg +- 0.5 kg
(<= 3,780 kg), 24 priced serials on both sides and two legal cos asking for
1-5 bars each, one `OPEN_UNPRICED` trade and one pin. Its gates are the same
p50 20 ms / p99 600 ms / p99.9 1 s and no solve error.

### D3a: the solver rejects any input over 100 bars (closed by CR-044 / CR-048)

`GATE bench_alloc_engine_solve/120x24 ... FAIL` with `solve error: TooMany(120)`
on Linux and on the Windows host. The 100-bar ceiling is the M11 budget row of
`04-lld/01-budgets-pure.md` (<= 100 bars), enforced as `MAX_ITEMS = 100` in
`src/pins/mod.rs` (`split_pins`) and `MAX_BARS = 100` in
`src/least_excess/mod.rs`. The selection bit set in `least_excess` is a `u128`
and `solve` keeps free bars in an `ArrayVec<_, 128>`, so 120 bars fit those.

Probe (temporary local edit, reverted, not committed): with both constants set
to 128, the same bench run exited 0 with
`GATE bench_alloc_engine_solve/120x24 n=1000 p50=16.187 p99=23.554 p999=33.751 ... PASS`,
and the 10 / 50 / 100 lines still passed (100: p50 13.975 ms, allocs_per_iter=1).
The search time is well inside the 1 s cap for this shape; only the bar ceiling
fails it.

Fix (owner: merger / M11, needs a human decision): the ruling's 120 bars per
delivery is above the LLD budget's 100. Either amend the M11 budget row to
cover 120 bars and raise both ceilings in a unit that owns
`crates/toolaah-alloc-engine/src/**`, or rule that the 120x24 case is out of
the M11 budget. This unit may not edit `src/**` or the LLD and does not drop the
case or loosen its gate.

Closed: CR-044 raised the ceiling to 128 bars and CR-048 (ADR-012-m11) replaced
the search with the exact bitset DP, retired `SolveErr::Deadline` and the 1 s
wall-clock cap, and amended the M11 row. The 120x24 shape now solves with no
error and no `needs_review` (`linux.log`, `windows.log`).

## D4: 120x24 misses the amended M11 row's p50 5 ms (closed by ruling 2026-12-05 05:40 IST)

The amended M11 row of `04-lld/01-budgets-pure.md` (CR-048) gives p50 5 ms,
p99 20 ms, p99.9 50 ms and 16 MB for `solve` on <= 128 bars; ADR-012-m11 item 4
gives the G7 bar p99 <= 50 ms. The bench now gates every shape on the row
(`P50_MAX` 5 ms, `P99_MAX` 20 ms, `P999_MAX` 50 ms), and a plan with
`needs_review` also fails. Release runs on the rebased branch:

| run | load (1 min) | 120x24 p50 | p99 | p99.9 |
|---|---|---|---|---|
| Linux (`linux.log`) | 42.1 | 10.129 | 23.727 | 30.410 |
| Linux, AC 7 run (`linux.log`) | (same session) | 10.113 | 17.735 | 18.903 |
| Windows host (`windows.log`) | 24.3 | 9.521 | 16.307 | 19.377 |

All three in ms, n = 1,000 after 50 warm-up. The 10 / 50 / 100 lines pass on
every run (100: p50 about 4.2 ms, p99 8.6-9.5 ms, peak_mb=9.96, allocs_per_iter=1;
the dhat pass runs on its own thread, so the DP scratch counts in the peak).

So 120x24 meets the G7 bar (p99 <= 50 ms) and the row's p99.9, misses the row's
p50 on every run by about 2x, and misses or meets the row's p99 depending on
host load. CR-048's own `least_excess_g7` bench shows the same thing for its
matching shape: `peaks_2x/ref_120x24` p50 12.278 / p99 25.020 / p99.9 27.409 ms
(load 44-68, same session); that bench gates only p99 <= 50 ms.

Fix (owner: M11 / decider, needs a human decision): either the row's p50 / p99
columns are meant for the 120x24 shape, and the DP needs to get about 2x faster
in a unit that owns `crates/toolaah-alloc-engine/src/**`; or the row's columns
should read as the G7 bar for that shape, and the row is corrected. This unit does
not edit `src/**` or the LLD and does not loosen any gate.

Ruling (Lakshmana, decider for Dipen, 2026-12-05 05:40 IST, option 2): the
ADR-012-m11 G7 bar is the hard bar for the 120x24 shape and any <= 128-bar
adversarial shape: p99 <= 50 ms in release, and p99.9 <= 50 ms from the row. p50
is recorded but not gated. The row's p50 5 / p99 20 / p99.9 50 ms stay for the
standard 10 / 50 / 100-bar seeded shapes only. The ADR and `src/**` are unchanged.

Fix (bench only): each `Shape` now has its own `Gate`. The seeded shapes use
`LLD_ROW` (5 / 20 / 50 ms) and 120x24 uses `G7` (p50 not gated, p99 50 ms,
p99.9 50 ms). Under `G7`, the 120x24 `GATE` line is followed by
`G7 gate: p99 and p99.9 <= 50.000 ms; p50 recorded, not gated`. The numbers are in
`linux.log` and `windows.log`.

## D5: the 100-bar p50 sits at the 5 ms row on the shared factory host (open, not blocking)

The `/100` line is gated on the M11 row (p50 5 / p99 20 / p99.9 50 ms). Its p99,
p99.9, peak and allocs have wide margins. Its p50 does not. Release runs on
2026-12-05, all on the same 16-CPU WSL2 host while other factory jobs were running.
The bench and solver were unchanged between runs:

| run | perf slot | `/100` p50 (ms) | result |
|---|---|---|---|
| Linux earlier 1 | shared (load 33.8) | 9.069 | FAIL |
| Linux earlier 2 | exclusive | 6.073 | FAIL |
| Linux earlier 3 | exclusive | 6.700 | FAIL |
| Linux A/B (round-3 bench file) | exclusive | 5.462 | FAIL |
| Linux earlier 4 | exclusive | 4.217 | PASS |
| Linux AC 7 run | exclusive | 4.056 | (negative check) |
| Linux final (`linux.log`) | exclusive | 3.717 | PASS |
| Windows host 1 | exclusive | 5.089 | FAIL |
| Windows host 2 | exclusive | 5.016 | FAIL |
| Windows host 3 | exclusive | 5.724 | FAIL |
| Windows host, quiet re-run (`windows.log`, ruling 12:45) | exclusive, load1 7.23, no pressure | 3.971 | PASS |

Round 3 measured 4.19 ms on Linux and 4.27 ms on the Windows host. The A/B run
shows this round's gate split did not cause the slower runs: the unchanged
round-3 bench was as slow at that time. In the same runs, criterion's `/10`
(about 60 µs on a quiet host) took 130-210 µs, so the host was slow, not the solver.
The "exclusive" slot (`FACTORY_NFR_TIMED=1`, factory/nfr-timed.md) holds off only
cargo that goes through the shim. Other jobs' test binaries, Python, Docker and
the Windows side still run, and the 1-minute load stayed between 4 and 15.

Effect: the `/100` p50 result depends on what else the host is doing, with about
0 to 25% margin on a quiet host. No gate was changed and `src/**` was not touched.
Fix (owner: M11 / decider): either a faster 100-bar path in a unit that owns
`crates/toolaah-alloc-engine/src/**`, or run the M11 bench on a quiet host
(for example, with the factory paused) when its result must be stable.

Round 5 (ruling 05-12 12:45, feedback-4): the `/100` bench was re-run on the
Windows host only once the 1-minute load was under 8 and merge-cpu-freeze
reported no pressure. It PASSed (`/100` p50 3.971 ms, exit 0) and replaces
`windows.log`. The gates and `src/**` are unchanged. D5 stays open as a note on
the host-dependent margin; it no longer blocks AC 9.
