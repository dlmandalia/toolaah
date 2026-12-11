# ops/bench/c4: G7 C4 AI burst of 4 (U3.14, M35/M36)

`run.sh` sends 4 AI-path WhatsApp messages at once to a stack through
`toolaah-gowa-stub`, follows each one to its reply, then runs a slow case for
the 45 s holding reply. It reads `msg_claim`, `outbox`, the attempt records and
core RSS read-only, and writes `summary.json` with the C4 gates
(`04-lld/03-w3.md` §3 row U3.14, §4, §5; `04-lld/00-bench-hooks.md` §2
"AI burst (N1)").

U3.14 owns `ops/bench/c4/**`, `evidence/g7-c4/**` and `defects/D-560..569`. The
bench changes no product code, Settings, permits or timeouts.

## Gates

| Gate | Test id | Holds when |
|---|---|---|
| `permits` | AT-FR-120-a | Peak overlap of `[start_ms, start_ms + ms)` over attempts whose outcome is not `busy`/`skipped`: cloud <= 2, local <= 1. Not passed when any counted record has no `start_ms` (`permits_verifiable: false`), when there are no counted records, or when a provider is in neither pool. |
| `fail_fast` | AT-FR-120-a | Every `queue_ms` < 5450 ms (cloud) or < 12000 ms (local), and every `busy` is followed for the same claim by a later step or a final reply (ask group). Zero `busy` is allowed (`busy_exercised: false`). |
| `reply_60s` | AT-NFR-1-a | Every burst and slow message (bridge status 2xx; never re-sent) gets exactly one final reply with `received_at - t0 < 60000 ms`. |
| `holding_45s` | AT-FR-11-a | A message whose final reply is at or after 45 s has exactly one holding reply at 45 s +- 2 s, with `Q-` and 3 digits, before the final reply. A message done before 45 s has none. Not passed when no message crosses 45 s (`holding_exercised: false`). |
| `claim_lease` | 03-w3 §4 | Every claim ends `DONE` or `ASKED`, `attempt_id = 1` and `attempts = 1`, and no attempt ends after t0 + 57850 ms (when start times exist). |
| `rss` | NFR-19 | Core RSS peak < 850 MB with at least one sample. Over 665 MB prints `FLAG Lakshmana: core RSS peak <n> MB > 665 MB` and sets `rss_flag`, without failing. |

A send is a holding reply when its text matches an `outbox` row with
`kind = 'holding'` and `payload->>'claim_key'` of that message; any other send
with `reply_message_id` = the message id is a final reply. t0 and the reply
time both come from the stub's clock. The claim key is the message id.

## Default and live mode

| Mode | How | Config | `source` | `pass` |
|---|---|---|---|---|
| Default (fakes) | `bash ops/bench/c4/run.sh` | `fixtures/fakes.conf` on a temp copy of `fakes/` with `fixtures/scenario-pass.json` | `"fakes"` | always `false` |
| Live | `--live` or `TOOLAAH_C4_LIVE=1` | `--config`, else `$TOOLAAH_C4_CONF`, else `ops/bench/c4/bench.conf`; none found: one line on stderr, exit 2, no `summary.json` | `"live"` | `true` only when every gate holds |

Default mode makes no network connection and no cloud call, and records no
image digests. Only a live run writes defect files.

Exit codes: 0 every gate holds (`pass` also needs live), 1 a gate failed or a
stub/stack call failed, 2 usage or config error (no `summary.json`).

## Config keys

`bench.conf.example` lists them all. key=value lines with `#` comments; parsed,
never sourced. An empty value takes the default; required keys have none.
Relative paths are from the repo root. `*_cmd` values are split on spaces and
run as given, without a shell. Provider credentials are never read or printed.

| Key | Default | Meaning |
|---|---|---|
| `stub_url` | required | gowa-stub base URL, e.g. `http://127.0.0.1:18083` |
| `burst_file` | required | 4 AI-path message texts, one per line (`burst.txt` is an example) |
| `chat_jid` | required | chat the messages come from |
| `sender` | required | sender JID |
| `psql_bin` | `psql` | psql binary |
| `pg_dsn` | required | Postgres DSN for read-only queries (session `default_transaction_read_only=on`) |
| `cloud_providers` | `gpt-6-luna,claude-haiku` | `ai_attempt.provider` values in the cloud pool |
| `local_providers` | `qwen` | `ai_attempt.provider` values in the local pool |
| `attempts_cmd` | none | read-only command printing attempt records (below) |
| `slow_on_cmd` | none | slows the stack so a reply crosses 45 s (below) |
| `slow_off_cmd` | none | undoes `slow_on_cmd`; required with it |
| `slow_msgs` | `1` | messages sent in the slow case |
| `rss_process` | `core` | `metric_rss.process` read when `rss_cmd` is not set |
| `rss_cmd` | none | prints core RSS bytes; sampled every 1 s during the burst and the slow case |
| `curl_bin` | `curl` | curl binary |
| `docker_bin` | `docker` | docker binary, for `image inspect` |
| `images` | none | comma list of images whose ids go into `image_digests` (live only) |
| `follow_s` | `70` | seconds to follow replies after each send |
| `defects_dir` | `defects` | where a live run writes `D-560.md`..`D-569.md` |

## Attempt records (`attempts_cmd`)

`attempts_cmd` is run as `<attempts_cmd words> <earliest burst t0, ISO> <claim key>...`
and prints one JSON object per line:

```json
{"claim_key": "C4-...-B1", "attempt_id": 1, "provider": "gpt-6-luna", "outcome": "ok", "start_ms": 10, "ms": 2400, "queue_ms": 0}
```

`start_ms` is relative to the earliest burst t0; `outcome` is one of
`ok|timeout|limit|error|invalid|skipped|busy|fenced` (`00-contracts-api.md`
line 21). Without `attempts_cmd` the bench reads `ai_attempt`, which has no
start column: `permits_verifiable` is then `false`, the permit gate is not
passed and a live run files a defect for the gap. Start times are never
estimated from timing.

## Slow case

The chain caps end the AI step by t0 + 17.85 s, so a slow provider alone never
reaches the 45 s holding reply. After the burst, the bench runs `slow_on_cmd`
(for example a stall of the adapter or the write path on a test stack), sends
`slow_msgs` messages the same way as the burst, follows them for `follow_s`,
then runs `slow_off_cmd`. A trap on EXIT/INT/TERM runs `slow_off_cmd` exactly
once if `slow_on_cmd` ran, also when the bench fails part way. Without
`slow_on_cmd` the slow case is skipped, the log says why, and
`holding_exercised` is `false`.

## Run

Linux (WSL):

```
bash ops/bench/c4/run.sh                                # default (fakes) mode
bash ops/bench/c4/run.sh --live --config ops/bench/c4/bench.conf
bash ops/bench/c4/test.sh                               # self-test
```

Windows (pwsh, through WSL):

```
Set-Location C:\toolaah-wt\U3.14
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.14; bash ops/bench/c4/run.sh"
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.14; bash ops/bench/c4/test.sh"
```

Needs bash, python3 (std only, run with `-I`), git, and for live runs curl,
psql and docker.

## test.sh

`bash ops/bench/c4/test.sh` runs the bench against `fakes/` (curl, psql,
docker, attempts, rss, slow_on, slow_off; all read the per-case
`scenario.json` and append to `calls.log`). No network, credentials, model,
docker or Postgres. It prints one `PASS <case>`/`FAIL <case>` line per case and
exits non-zero on any failure. Cases: `AT-NFR-1-a`, `AT-FR-120-a`, `AT-FR-11-a`,
`claim_lease`, `rss`, `slow_off_runs_once`, `no_live_config`,
`default_mode_fakes_only`, `U3_14_evidence_summary_json_complete` (runs
`validate_summary.py` on a fakes run and on `evidence/g7-c4/summary.json`),
`help_lists_every_key`, `c4_reads_no_keys_and_writes_no_sql`.

## summary.json

`{unit: "U3.14", commit, image_digests[], source, pass, numbers{}}` with
`numbers`: `t0_spread_ms`, `messages[]` (`msg_id`, `case`, `provider`,
`steps[{provider, outcome, ms, queue_ms}]`, `queue_ms_total`, `reply_ms`,
`final_replies`, `holding_sent`, `holding_ms`, `claim_state`, `attempt_id`),
`peak_cloud`, `peak_local`, `permits_verifiable`, `busy_count`,
`busy_exercised`, `holding_exercised`, `rss_peak_mb`, `rss_flag` and
`gates{permits, fail_fast, reply_60s, holding_45s, claim_lease, rss}`.

- `source`: `"fakes"` for default mode, `"live"` for `--live`.
- `pass`: `true` only when `source` is `"live"` and every gate is `true`.
- `busy_exercised`: at least one `busy` step happened. Not required.
- `holding_exercised`: at least one message's final reply came at or after
  45 s. Required for `holding_45s`.
- `provider`: the provider of the last `ok` step, `"ask"` when the reply came
  with no `ok` step (ask group), `null` when there was neither.
