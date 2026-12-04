# U2.17 defects (M11 solve bench gate misses)

First checked 2026-12-04 against `origin/main` `d1cfeb7` (U1.20, U1.21 and U1.22
merged). Re-checked 2026-12-04 after merging `origin/main` with CR-041 (#437/#441).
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

## D3: largest trade size the 1 s cap must cover (open question)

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

### D3a: the solver rejects any input over 100 bars (open, blocking)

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
