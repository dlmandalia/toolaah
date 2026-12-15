# CR-154 evidence (D-634)

The bridge runtime serves `POST /webhook` and runs `startLive`; the test stack gives core and the
bridge a dummy `core_bridge_token`.

| File | What |
|---|---|
| `run.sh` | the stack run: `bash tests/stack-secrets.sh`, `bash deploy/images/test/build.sh`, `docker compose -p toolaah-cr154 -f compose.test.yml --profile full up -d --wait`, the checks for spec criteria 5 to 10, then `down -v` |
| `stack.log` | the real output of `bash evidence/CR-154/run.sh 2>&1 \| tee evidence/CR-154/stack.log` |
| `defects.md` | Defect 1 (`.ts` specifiers in compiled `live`/`outbox_send`), Defect 2 (GOWA payload shape) and 200 vs 202 |

Notes:

- The bridge token is made inside the stack by the one-shot `toolaah-bridge-token` (named volume
  `bridge_token_t`), not by `tests/stack-secrets.sh`: that file is under the protected `tests/**`
  path. `down -v` deletes the volume, so each run gets a new token.
- The run prints only the two HTTP status codes of the core outbox probe, never the token. The
  last check greps `evidence/CR-154/` for the token and records only the grep exit status.
- The stub is sent the mapper-shaped payload. The stub/e2e shape still gets 400 (Defect 2).
- The bridge unit tests (spec cases 7a to 7h) are in `toolaah-wa-bridge/tests/serve/` and run
  with `cd toolaah-wa-bridge && npm test`.
- `stack.log` was recorded from this branch's working tree just before the code was committed, so
  its `checkout:` line shows the base commit `d27f917f`; the bridge and compose files it ran are
  the ones in commits `c85c068d` and `41ac115e`, unchanged since.
- In that run core answered the bearer-authenticated inbound and outbox calls with 503 `BUSY`
  (code 3004), so `CR154A1` went QUEUED then HELD and the bridge logged `inbound_held`, not a
  401. What core answers past auth depends on its own wiring and is outside CR-154. In the test
  role the bridge's backoff runs on the `FakeClock`, so the retry waits until the e2e clock route
  advances time.
