# src/fake: test-build HTTP listener (CR-123)

`test_listener.ts` is the bridge's test-stack listener from 03-hld-test.md §2 and §4. It drives
the `FakeClock` in `src/clock.ts`, so the e2e harness can set and advance bridge time.

## Test build only

- `startTestListener({ role, clock, queueWritable, host, port })` starts only when `role` is
  exactly `test`. Any other role rejects with `TestListenerRoleError` (`code: 'ROLE_NOT_TEST'`)
  before a server is created, so no socket is opened and the clock is not touched.
- Nothing outside `src/fake/` imports this folder. `npm run build` keeps `dist/fake/`;
  `npm run build:prod` deletes `dist/fake`, so the prod output has neither the listener nor the
  route. `test/fake/prod_build.test.ts` checks that.

## Routes

| Request | Answer |
|---|---|
| `GET /healthz` | 200 (no body) when `queueWritable()` returns or resolves `true`; 503 `{"error":"queue_not_writable"}` when it is `false`, throws or rejects |
| `POST /v1/test/clock` `{"set": "<RFC 3339 UTC>"}` | `clock.set(ms)`, then 204 (no body) |
| `POST /v1/test/clock` `{"advance_ms": <int>}` | `await clock.advance(ms)`, then 204 (no body) |
| any other `POST /v1/test/clock` body | 400 `{"error":"<reason>"}`; the clock is unchanged |
| wrong method on `/healthz` or `/v1/test/clock` | 405 `{"error":"method_not_allowed"}` with `Allow` |
| any other path | 404 `{"error":"not_found"}` |

Clock body rules:

- The body is at most 4096 bytes, strict UTF-8 and JSON: a plain object with exactly one key.
- `set` matches `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?Z$` and is a real instant
  (`2026-02-30T00:00:00Z` is refused). Only `Z` is accepted, not `+00:00`. Sub-millisecond
  digits are truncated. It moves wall time only, and may move it backwards.
- `advance_ms` is a JSON integer from 0 to `Number.MAX_SAFE_INTEGER`. It moves wall and
  monotonic time and wakes due sleepers before the 204.
- Clock requests run one at a time, in arrival order. A 400 body never echoes the request.

## Follow-up (not done here)

- An entry point (e.g. `src/main.ts`) that starts this listener on `:8080` in the test image,
  with the real queue-writable probe.
- `deploy/images/toolaah-wa-bridge/Dockerfile` choosing `build:prod` for the prod image and
  `build` for the test image.
