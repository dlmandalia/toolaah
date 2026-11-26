---
name: kitchen-model-check
description: Use when a design touches replication, failover, locking, ledger consistency or any distributed protocol where a wrong ordering loses data. Write a small model, prove the safety property, and ship a broken variant the checker must catch.
---
# Protocol model check
Only for designs where an ordering bug could lose or double-count data (stock, money, replicated state).

- Write a small model of the protocol (TLA+, Alloy, stateright, or a property-based test with a fake clock/network).
- Safety property = "always" (never two primaries in one epoch, never negative stock, no lost ledger entry).
- Pin tool versions and commit the lockfile.
- Each model ships a broken variant. The checker MUST fail on it, so we know the property bites.
- Run correct (exit 0) and broken (exit non-zero, counterexample printed). Attach both outputs as evidence.
- A model FAIL is a design defect: stop and fix the design.
