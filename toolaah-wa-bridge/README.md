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

### DM send limit (#964, #966)

- `reply` and `holding` rows whose `chat_jid` ends in `@s.whatsapp.net` or `@lid` pass
  `src/outbox_send/dm_send_limit.ts` before GOWA: at most `DM_PER_RECIPIENT_MAX` (5)
  sends per jid and `DM_GLOBAL_MAX` (30) sends overall in any sliding `DM_WINDOW_MS`
  (60 s), on the injected monotonic clock. Groups and other kinds are never limited.
- Before the scope check and the count, `dmLimitKey` lowercases the jid and removes its
  `:device` suffix, so `user:5@s.whatsapp.net` and `USER@s.whatsapp.net` share one
  window. Only the limiter sees that form: GOWA, the ack and the per-chat order still use
  the original jid. An `@lid` jid and a phone-number jid for the same person are counted
  separately; the bridge has no mapping between them.
- A row over either limit is not sent, not acked and not kept pending. It comes back as
  a per-item `BUSY` (3004) error with `source: 'limit'`, and core serves it again after
  its lease.
- Only accepted sends are recorded and expired ones are dropped on every check, so the
  state holds at most `DM_GLOBAL_MAX` timestamps and recipients. It is in memory only.

## Production entry and shadow mode (CR-209)

- `dist/prod.js --config <site.toml>` is the prod image's entry point. It reads the `[wa]` table
  (`core_url`, `token_file`, `gowa_url`, `queue_dir`, `outbound_enabled`) with `smol-toml`, the
  package's only runtime dependency, runs on `SystemClock` and checks the transport at start-up.
  See src/serve/README.md.
- WhatsApp sends are off (shadow mode) unless `outbound_enabled = true`. Inbound still reaches
  core, but no outbox row, 👀 reaction or holding reply goes to GOWA. Each kept-back outbox id is
  fsynced to `<queue_dir>/shadow_suppressed.log` and is never sent, even after sends are turned
  on.
- `npm run build:prod` drops the test-only `dist/main.js` and `dist/fake`; the prod Dockerfile
  uses it (#798).
