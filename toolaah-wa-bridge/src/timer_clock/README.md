# timer_clock (U1.86, M31)

Holding timer for queued WhatsApp messages (FR-11, FR-76).

- **Clock rule.** Only `src/clock.ts` reads system time or uses host timers.
  This unit takes a `Clock` as a parameter; tests use `FakeClock`. Same port as
  `contracts/clock/README.md`.
- **Due rule.** A holding reply is due at **t1 + 45 s**, where t1 is the fsync
  time stored with the queue entry (not arm time, not t0). `start()` re-arms
  every pending entry from its stored t1 after a restart; an entry already past
  due fires at once, one already marked never fires. The timer keeps no state on
  disk. It writes `markHoldingDue` before calling `onHoldingDue`, so each entry
  fires at most once; a failed write reports `STORE_WRITE_FAILED` and the entry
  stays eligible for the next `start()`.
- **Boundary.** The unit only reports "due" and never calls core. Sending the
  holding reply is U1.85; whether core or the bridge sends it is U2.12 wiring,
  which can `cancel(msgId)`. See `04-lld/00-claim-state.md`.
