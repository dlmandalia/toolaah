# CR-174 W3 mock fixtures (U3.02b W2/W3, G7 deferral 17-12)

Served only by the one-off W3 adapter (`toolaah-cr174-w3-adapter`, host port 18084) that
`evidence/CR-174/run.sh` starts in the scratch project `toolaah-cr174` with
`--mock-fixtures /etc/toolaah/cr174-fixtures`. The committed `tests/ai-fixtures/**` and
`compose.test.yml` are not changed. Written by the holdout-writer role (ADR-024).

Layout and key recipe are the ones in `tests/ai-fixtures/README.md`:
`<job>/<key>.json` = `{outcome, json, delay_ms}`, and
`key = lowercase hex(sha256(job + "\n" + prompt_ver + "\n" + canonical_input))`.
Here `job` = `wa_intent` and `prompt_ver` = `p1`. The `json` object is a copy of GC-04a's
(`tests/ai-fixtures/wa_intent/94dde480a27bf26f839337c4f072569fb588c3040c7601a18360fbe57d606077.json`).

| key | input | outcome | delay_ms | case |
|---|---|---|---|---|
| `cd1a3dceafa0f13200d837fbcd2b725801b523ec79f8ea8e873c3d9d3528b28c` | `{"text":"CR-174 W3 delay 30s"}` | `ok` | 30000 | W3 slow provider (30 s) |
| `10d2ba701de25cca3c1b79edd616b25730b26aeaeb88b53ad5305adf5b2628cf` | `{"text":"CR-174 W3 hang"}` | `ok` | 4294967295 | W3 hang (u32 max, about 49.7 days) |

Recompute each key:

```bash
printf '%s\n%s\n%s' wa_intent p1 '{"text":"CR-174 W3 delay 30s"}' | sha256sum
# cd1a3dceafa0f13200d837fbcd2b725801b523ec79f8ea8e873c3d9d3528b28c
printf '%s\n%s\n%s' wa_intent p1 '{"text":"CR-174 W3 hang"}' | sha256sum
# 10d2ba701de25cca3c1b79edd616b25730b26aeaeb88b53ad5305adf5b2628cf
```

`mock:timeout` is not used for the hang: it answers at once with no delay. Both fixtures say
`ok` with a delay far past the request's `cloud_window_ms` (5450), so the adapter must end each
call as `timeout` at the window deadline.
