# CR-171 evidence: test-stack ai-adapter runs `mock` from `tests/ai-fixtures`

Issue #888 (D-651). Code commit under test: `ceaa3d3026dc511bea3353c2f324aa1fa3629c37`
(branch `factory/411-cr-171-d-651`, base `54c6dd89`). Host: PC, WSL2 (Linux), Docker.

## Case

- Golden case **GC-04a** (`tests/golden/booking/gc-04a.json`, `path: cloud`).
- Body: `1 peti 163700 -200 Usha`.
- Fixture key (`job` `wa_intent`, `prompt_ver` `p1`, `input` `{"text": <body>}`):
  `94dde480a27bf26f839337c4f072569fb588c3040c7601a18360fbe57d606077`
  (`tests/ai-fixtures/wa_intent/<key>.json`, `outcome: ok`, `delay_ms: 800`).
- Chain step used: `[{"provider":"mock","cap_ms":null}]`.

## Live run (scratch project `toolaah-cr171`)

From the worktree:

```bash
bash tests/stack-secrets.sh
bash deploy/images/test/build.sh
# temporary, not committed: name: toolaah-cr171, and the two lines publishing
# 127.0.0.1:55432 removed from toolaah-postgres
docker compose -f compose.test.yml --profile full up -d --wait          # exit 0, all healthy
curl -sS -H 'Content-Type: application/json' --data-binary @request.json \
  http://127.0.0.1:18081/v1/extract                                      # HTTP 200
docker compose -f compose.test.yml --profile full logs --no-color toolaah-ai-adapter > adapter.log
docker compose -f compose.test.yml --profile full down -v                # exit 0
git checkout -- compose.test.yml
```

The whole sequence ran inside `flock /home/dipen/.toolaah-factory/live-u322.lock`.
The shared `toolaah-test` project was not touched. Image `toolaah-ai-adapter:test`
was `sha256:fcee548c3244b084df9f26acc08c9031b7a05bf421f578eaee5a70784aa99966`,
built from the commit above.

Request: [`request.json`](request.json). The adapter answered HTTP 200 with
[`response.json`](response.json): `status: "ok"`, `provider: "mock"`,
`model: "mock"`, `attempts: [{"provider":"mock","outcome":"ok","ms":800}]`, and a
`json` object equal to the fixture's `json` (checked with a Python `==` on the
parsed objects: `True`).

[`adapter.log`](adapter.log) is the `toolaah-ai-adapter` part of the compose logs.
It is empty: with `--mock-fixtures` the binary builds no Codex or Claude provider
and spawns no warm-up, so it prints nothing. `grep -ciE 'warm-up|codex|claude|not signed in' adapter.log`
prints `0`. For contrast, the same debug binary run locally without the flag (and
an empty `PATH`) prints `claude:haiku warm-up: ...` and `openai:gpt-6-luna warm-up: ...`
to stderr; with the flag it prints nothing.

Core was not used for the call: `crates/toolaah-wa-flow/src/inbound_flow/mod.rs`
says the AI fallback is not implemented yet, so on this base core never sends a
`wa_intent` extract. The request goes straight to the adapter's `/v1/extract`.

## Tests

`cargo test -p toolaah-ai-adapter`: all pass. Output: [`cargo-test.txt`](cargo-test.txt).

- `tests/mock_switch.rs` (binary level, `PATH` = empty dir): (a) without the flag
  `mock`, `mock:ok` and ` MOCK:limit ` get 422 VALIDATION with the
  `check_chain_role` detail; (b) with the flag, GC-04a gets `ok` with the
  fixture's `json`; (c) a missing key gives `exhausted` / `invalid`; (d)
  `mock:limit` gives `exhausted` / `limit`; (e) `openai:gpt-6-luna`,
  `claude:haiku` and `local` are `unknown provider`; (f) a missing fixture root
  is exit 2 with one stderr line; (g) stderr has no `warm-up`. Plus the usage
  errors for a repeated or valueless flag.
- `tests/mock/main.rs`: `mock_chain_bridge` (the six steps, cloud kind, ok and each
  failure outcome mapped) and `mock_chain_role_in_adapter` (refused by default,
  served `with_test_role(true)`).

## Follow-up (out of scope here)

Once core's AI fallback lands, the test seed should set Settings
`ai.chain.wa_intent` to `[{"provider":"mock","cap_ms":null}]` so a WA message on
the cloud path reaches the mock through core. The seed (`tests/site/seed.sql`) is
a `tests/**` file, which this CR may not change.
