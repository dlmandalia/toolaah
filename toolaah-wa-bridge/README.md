# toolaah-wa-bridge (W0 skeleton, CR-002)

Compile-clean TypeScript stub so `npm test`, `npm run lint` and `npm run build`
are green. `lint` is `tsc --noEmit` (no ESLint yet).

This package was in U0.9's `owned_paths` but did not land on `main`. CR-002
adds only a skeleton: no GOWA webhook, no queue, no business logic.

**Owners (04-lld/02-shared-files.md, 03-hld-modules.md M31):**
- Scaffold / package root: U0.9 (M00), completed here by CR-002
- Live path / queue: M31 units (U1.83+ / U2.12)
- `src/gen/`: M00 codegen (U0.10) — never hand-edit
- `src/live/index.ts`: slot stub from U0.9 §2
- `src/outbox_send/booking_send_hook.ts`: CR-031 (U1.85); `src/send_log/`: U2.49

## outbox_send hooks

- `query_escalate` rows go only through `src/outbox_send/query_escalate_send_hook.ts`
  (CR-033): `ATTEMPTING` is logged before the one GOWA call and `ACCEPTED(+wa_msg_id)`
  before `/ack`. It never resends; GOWA errors and restarts after `ATTEMPTING` report
  `/unknown`, and `run()` replays open keys once before the first poll.
- The SendLog key for this kind is `query_escalate:<outbox id>` (`att` = `attempt_no`).
  Replay ignores every other key, e.g. `booking_post:*`.
- With no `SendLog` loaded the row fails closed: no GOWA call, a typed per-item error.
- The log is loaded at run time from `src/send_log` (U2.49), which must export
  `openSendLog()` returning the `SendLog`. Until it lands the loader returns `undefined`.
