# src/fake: test-build HTTP listener (CR-123)

`test_listener.ts` is the bridge's test-stack listener from 03-hld-test.md §2 and §4. It drives
the `FakeClock` in `src/clock.ts`, so the e2e harness can set and advance bridge time.

## Test build only

- `startTestListener({ role, clock, queueWritable, host, port })` starts only when `role` is
  exactly `test`. Any other role rejects with `TestListenerRoleError` (`code: 'ROLE_NOT_TEST'`)
  before a server is created, so no socket is opened and the clock is not touched.
- `createTestRoutes({ role, clock, queueWritable })` returns the same routes as one
  `(req, res) => Promise<void>` handler (CR-154). It throws `TestListenerRoleError` for any role
  but `test`. `startTestListener` uses it.
- Outside `src/fake/`, only `src/main.ts` imports this folder. `npm run build` keeps
  `dist/fake/` and `dist/main.js`; `npm run build:prod` deletes both `dist/fake` and
  `dist/main.js`, so the prod output has neither the listener, the route nor an entry point that
  starts them. `test/fake/prod_build.test.ts` checks that.

## Entry point

`src/main.ts` (CR-126) compiles to `dist/main.js`, the `ENTRYPOINT` of the test image
`deploy/images/test/toolaah-wa-bridge.Dockerfile`, which passes `--role test` as `CMD`. It runs
only in the test image. Config is by flags only; it reads no environment variables.

| Flag | Default |
|---|---|
| `--role <value>` | required; the listener starts only for `test` |
| `--host <addr>` | `0.0.0.0` |
| `--port <0-65535>` | `8080` |
| `--queue-dir <path>` | `/var/lib/toolaah/waqueue`; `/healthz` is 200 while it is writable |
| `--core-url <url>` | none; with the next two, starts the src/serve runtime (CR-154) |
| `--token-file <path>` | none; the bridge bearer file, read by `startLive`, never printed |
| `--gowa-url <url>` | none; the GOWA base URL |

- With none of the three live flags only the listener runs (no `/webhook`). With all three,
  `startServe` (src/serve/README.md) serves `POST /webhook` and runs `startLive` on the same
  `FakeClock`, with `createTestRoutes` as its fallback for every other path, so the routes below
  and the role check are unchanged. With only some of them it exits 2.

- On start it prints `toolaah-wa-bridge test listener on <host>:<port>` (the bound port).
- An unknown flag, a missing value, a bad port, no `--role`, a role other than `test` or a
  start failure of the runtime (`start failed: <kind>[ <code|key>]`) prints
  `toolaah-wa-bridge: <message>` on stderr and exits 2 without opening a socket.
- SIGTERM or SIGINT closes the listener and exits 0.
- It imports with `.js` specifiers because `dist/` is what runs. `test/fake/main.test.ts` runs
  the compiled output.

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

- `deploy/images/toolaah-wa-bridge/Dockerfile` choosing `build:prod` for the prod image and
  `build` for the test image.
