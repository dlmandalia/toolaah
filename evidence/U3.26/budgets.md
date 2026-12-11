# U3.26 G7 budgets (04-lld/06-delta-v032-budgets.md §3)

| G7 cap | budget | this unit |
|---|---|---|
| t5->t6 handoff | p99 <= 50 ms | not measured |
| t6->release (gated, incl. 2 ms acquire) | p99 <= 55 ms | not measured |
| gate close with 20 handoffs in flight | p99 <= 100 ms | not measured |

None of the three caps is measured in this unit. The ADR-024 ruling of 28 Nov limits U3.26 to
checking numbers from the existing bench hook, and `04-lld/00-bench-hooks.md` holds no M21 handoff
numbers. There is no fan-out bench here and no p99 figure to compare.

G7 sign-off stays withheld until those numbers exist and the C-N1/U0.13 real-DB lock test is green.
This file makes no claim that any G7 cap is met.

What this unit does cover from the §3 list, without timings: the N1 "outbox-then-claim" variant
fails in `ops/model-check-outbound` (P6), the G2 skew case (`evidence/U3.26/g16.log`), and the
C-V14, option A and FR-135 Clock cases in `crates/toolaah-outbox/tests/gate_races/`.
