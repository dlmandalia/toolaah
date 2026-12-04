# ADR-012-m11: Exact bitset subset-sum DP for M11 least_excess
Status: accepted
Date: 2026-12-04 (IST) · Stage: W2 (before CR-044 merge / U2.17 r3) · Product: toolaah · Decider: Lakshmana, with Indrajit's perf input (16:00 IST)
Note: This is a new decision, not a change to ADR-012 (contracts-first module split). Filename is `ADR-012-m11-bitset-dp.md` as recorded in the 16:00 ruling.

## Context
M11 `least_excess` (`04-lld/01-budgets-pure.md`) was a FIFO-then-min-excess search with a 1 s wall-clock cap (`SolveErr::Deadline`), `ArrayVec<_,128>`, and a Bump-backed B&B. CR-044 raises the bar ceiling 100 → 128 (D3 ruling: 120 bars × 24 serials per delivery, 2× headroom). Holdout and a CR-044 probe then found inputs inside the D3 limits whose exhaustive search exceeds the 1 s cap (5–6 s in release, over 60 s in debug) and returns `Deadline`. A wall-clock cutoff is not deterministic across primary and VPS, so G7 (same output on both) cannot hold. The 1 s hard cap is also too loose for the adversarial set once 128 bars are in scope.

Quantities are already exact in 1e-4 kg units (no floats, ADR-013). Open serials / delivery size are bounded by the D3 ruling: 3,800 kg / 120 bars per delivery; 24 open serials or 4,200 kg per party.

## Options
- **A. Replace `least_excess` with an exact bitset subset-sum DP over 1e-4 kg units, cap the DP at `target + max_bar` (≤ 4,200 kg → ≤ 4.2e7 bits, about 5 MB), reconstruct with a `u8` last-item array, and run tie-breaks (fewest serials, then bar id) as a second pass over the optimal-kg set. Keep B&B only if a tie-break still needs it. Drop the wall-clock cutoff; use a deterministic node/work cap; on cap return the best result plus `needs_review`, never an error. G7 bar: p99 ≤ 50 ms on the adversarial set plus 2× real peaks, same output on primary and VPS.** For: exact, deterministic, fits the D3 envelope, meets G7.
- B. Keep exhaustive B&B and raise or keep the 1 s wall-clock cap. Against: not deterministic across hosts; already misses the cap on in-envelope inputs; G7 fails.
- C. Heuristic / approximate least-excess. Against: LLD requires min excess; output would differ across runs or hosts.

## Decision
**A.** In force for M11 `least_excess` and the `solve` path that calls it:

1. **Exact DP.** `least_excess` is an exact bitset subset-sum DP over integer 1e-4 kg units. The reachable-sum bitset is capped at `target + max_bar` (D3: party cap 4,200 kg → ≤ 4.2e7 bits, about 5 MB). A `u8` last-item array reconstructs one witness set for the chosen sum.
2. **Tie-breaks.** After the optimal-kg sum is known, a second pass over that optimal-kg set applies the existing order: fewest serials, then bar id. Keep the current B&B only if that second pass still needs it; do not use B&B as the primary search.
3. **No wall-clock cutoff.** There is no `Deadline` from a 1 s timer. A deterministic node/work cap (fixed constant, same on every host) applies. If the cap trips, `solve` returns the best result found so far **plus** `needs_review` (a flag on the plan, not a `SolveErr`). It never returns an error for "took too long".
4. **G7 bar.** p99 ≤ 50 ms on the adversarial set plus 2× observed real peaks (Sugriva sizing, D3). The same input must produce the same output on the primary and the VPS.
5. **Ceilings and memory (revised 18:01 IST, Lakshmana with Indrajit; supersedes the 17:35 raise to 64 MB).** The CR-044 ceilings stay: ≤ 128 bars (`TooMany(n>128)`). **The M11 budget stays 16 MB and core stays 665 MB.** The 17:35 raise is withdrawn. The memory plan is: (a) divide every bar weight and the target by their exact runtime GCD (integer division, exact, no rounding; a GCD of 1 changes nothing); (b) size the DP to `target + max_bar` after scaling; (c) allocate the DP scratch once per worker and reuse it across solves and across the open trades of a solve (no per-call allocation; `Semaphore(1)` makes it one scratch per process); (d) if the scaled size is still over the 16 MB budget (worst case GCD = 1: bitset ≈ 5.25 MB, a `u8` last-item array would be ≈ 42 MB), do not build the `u8` array: reconstruct with a divide-and-conquer rebuild instead. That rebuild keeps bitsets only: split the bars in half, compute the reachable bitset of each half, pick the pair of half-sums that reaches the optimal sum, recurse on each half with its own half-sum. About 2x the time; still p99 ≤ 50 ms (G7). Both reconstruction paths must return the same witness set, so the output does not depend on which path ran.
6. **`SolveErr::Deadline` is retired** once this CR is on main. Callers treat `needs_review` as a review flag, not a failed solve.
7. **Contract carriage (amended 17:35 IST, CR-048 intake Q2).** `Plan` gains `needs_review: bool` (`#[serde(default)]`, false unless the work cap tripped) in `contracts/ports/src/dto.rs`. `SolveErr::Deadline` is removed from `contracts/ports/src/pure.rs`, with its match arms in `crates/toolaah-alloc` (`commit/flow.rs`, `reallot/mod.rs`) and the tests that assert it. `toolaah-alloc` passes the plan through unchanged; it does not store or surface the flag in this CR (U2.17 wire or a follow-up does).
8. **Tie-break is unchanged (amended 17:35 IST, Q4).** "Fewest serials" = fewest bars (one serial per bar); then the engine's existing deterministic order (input order; callers supply bars in FIFO / ascending bar-id order). The second pass must reproduce today's outputs exactly; tests use the old branch-and-bound as the oracle on small cases. This is not a rule change.
9. **Signatures and work cap (amended 17:35 IST).** `solve` / `least_excess` keep their current parameters (cancel flag, `Bump`) so callers and existing tests still compile; the engine never reads the cancel flag for timing and nothing arms a 1 s timer. The work cap is a fixed constant of word-operations, sized from the bench so the worst case stays inside the G7 50 ms p99; the builder records the constant and the measured p99 in `evidence/CR-048/**`.
10. **G7 worst case (added 18:01 IST).** The bench and tests include a worst-case input with GCD = 1 (no scaling possible) at the largest D3 shape, run on the divide-and-conquer path (and on the `u8` path where it fits), asserting the same output on both and p99 ≤ 50 ms. The measured figures go in `evidence/CR-048/**`.

## Consequences
- Easier: G7 can compare primary vs VPS; adversarial D3-limit inputs get an exact answer (or a flagged best-so-far) instead of a host-dependent `Deadline`.
- Memory is unchanged at 16 MB (no budget raise). The divide-and-conquer rebuild costs about 2x time on the GCD = 1 worst case.
- Harder: U2.17 (#156) cannot finish its 100-bar / 120×24 bench against the old search. It requeues behind **CR-048**, then does wire + bench only (round 3). Holdout tests that expected `Deadline` or a 1 s wall-clock fail must move to the DP + `needs_review` contract.
- Follow-up: amend `04-lld/01-budgets-pure.md` M11 row (p50/p99/p99.9, mem, alloc plan, cancel/Deadline, errors) in the same CR. CR-044 (ceiling 100 → 128) stays; this ADR does not reopen the 98.67% pins coverage ruling.

## Evidence / links
- Lakshmana, with Indrajit's perf input, 2026-12-04 16:00 IST
- D3 ruling (Lakshmana 04-12 10:45 IST): `factory/jobs/141-u2-17-m11-alloc/d3-ruling.md`; 4,200 kg / 24 serials per party; 120 bars × 24 serials per delivery
- CR-044 #469 (ceiling 128); CR-048 (this algorithm change)
- `04-lld/01-budgets-pure.md` M11; ADR-013 (no floats, 1e-4 kg units)
