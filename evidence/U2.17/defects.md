# U2.17 defects (M11 solve bench gate misses)

Checked 2026-12-04 against `origin/main` `d1cfeb7` (U1.20, U1.21 and U1.22 merged).
Spec requirement 13: gate misses and API gaps are recorded here and sent back to
the merger. The bench gates are not lowered and no solver code is changed here.

## D1: no public `solve` entry point in `toolaah-alloc-engine` (open, blocking)

04-lld/01-budgets-pure M11 names `solve(input) -> plan`, with the caller passing
a `&Bump` and a cancel `AtomicBool`. On `main` the crate exposes only the three
steps:

- `pins::split_pins(&SolveInput) -> Result<PinSplit, SolveErr>` (U1.22)
- `fifo::fifo_order(&[SolveTrade]) -> Vec<SolveTrade>` (U1.20)
- `least_excess::least_excess(Qty, &[SolveBar], &AtomicBool, &Bump) -> Result<LeastExcess, SolveErr>` (U1.21)

There is no `impl AllocEngine` and no function that chains them, so neither
branch of spec requirement 2 applies. `red.log` is the compile failure of
`toolaah_alloc_engine::solve`. The bench's `solve` chains the three public steps
in the M11 order (pins, then FIFO, then least excess per trade on the bars still
free) so the gates can run; it should be replaced by the crate entry point.

Fix (owner: merger / M11): add a public `solve(&SolveInput, &AtomicBool, &Bump)
-> Result<Plan, SolveErr>` (and the `AllocEngine` impl over it) in a unit that
owns `crates/toolaah-alloc-engine/src/**`.

## D2: 11 heap blocks per solve, gate is <= 1 (open, blocking)

dhat pass on the seeded 100-bar input (8 priced trades), after 10 warm-up
solves, 100 counted solves: `allocs_per_iter=11` on every solve, so the gate
line `GATE bench_alloc_engine_solve/100 ... FAIL` (see `linux.log`). Split by
step, measured with a temporary dhat probe around each call:

| step | heap blocks per solve |
|---|---|
| `split_pins` (`kept`, `free_bars`, `open_trades` Vecs and their growth) | 8 |
| `fifo_order` (filtered `Vec` and its growth) | 2 |
| `least_excess`, 8 calls (Bump-backed tables) | 0 |
| returned `Plan.lines` | 1 |

The search itself does not allocate (U1.21 meets its part). The pins and FIFO
steps return owned `Vec`s from the global heap instead of using the caller's
Bump, which breaks "tables pre-sized; zero alloc in search loop" for a whole
solve (04-lld/02-w2-ops §2: dhat count per iteration after warm-up).

Fix (owner: M11, U1.20 / U1.22 follow-up): give `split_pins` and `fifo_order`
Bump-backed (or caller-provided, pre-sized) outputs, so one solve adds only the
`Plan.lines` buffer.

## D3: least-excess search grows as C(bars, bars per trade) (open, not blocking)

`least_excess` is an exact depth-first search that stops early only on a
zero-excess cover of minimum size. With realistic bars (30 kg +- 0.5 kg at
0.1 g resolution) an exact zero is rare, so it walks every cover. The seeded
100-bar input asks for 1-4 bars per trade and passes the time gates, with
little room on p50: `linux.log` has p50 15.7 / p99 20.1 / p99.9 29.7 ms against
20 / 600 / 1,000 ms, and criterion's mean was 23.4 ms with other factory jobs
running on the PC. Exploratory runs of the same bench with up to 2 / 3 / 4 / 5
bars per trade gave 100-bar p99.9 of 6.3 / 2.7 / 19.6 / 50.5 ms, rising with
C(100, k). A first draft of the input (0.5-3 kg bars, trades up to a third of
the total bar weight, so tens of bars each) hit the 1 s cancel (`Deadline`) in
the smoke, in both the debug and the optimised build. The
budget row does not fix a trade size, so this is noted, not failed. Owner: M11
(U1.21), with the product owner deciding the largest trade the 1 s cap must
cover.
