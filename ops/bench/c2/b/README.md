# ops/bench/c2/b: G7 C2 cloud path, n >= 1,000, with a fail-closed usage gate (U3.12b, M35/M36)

`run.sh` drives n >= 1,000 WA-text messages down the cloud AI path (job A,
`wa_intent`) on the PC stack and reports t0 -> t7 latency, per-hop histograms,
the §4 claim checks and the actual plan usage (`04-lld/03-w3.md` §3 row
U3.12b, §1.3 evidence, §4, §5 budget and A25). Before anything else it writes
`evidence/g7-c2b/cost.json`, an upper-bound estimate of the plan usage, and it
sends nothing unless that estimate passes the gate and the operator passes
`--live`.

Per RULING-0720 the bench counts **usage only**: calls and tokens per step
against the plan usage limits of the two subscriptions (ChatGPT via Codex CLI,
Claude via Claude Code CLI; ADR-015). No rupee or dollar cost is computed or
written; `total_usd` and `limit_usd` in `cost.json` (and `est_cost_usd`,
`actual_cost_usd` in `summary.json`) are reserved and always `null`.

```
bash ops/bench/c2/b/run.sh [flags]          # Linux
wsl -d Ubuntu -- bash -lc "cd <worktree>; bash ops/bench/c2/b/run.sh [flags]"   # Windows
bash ops/bench/c2/b/test.sh                 # self-test, fakes only
```

Bash and python3 standard library only (`c2b.py`, run with `python3 -I`). The
bench needs no provider key: the stack's ai-adapter calls the providers with
its own per-site secret files (NFR-13). The bench reads no environment
variable by name and no secret file. The child tools get the environment
minus every `*_API_KEY` and `*_TOKEN` variable; only `psql` gets `PG*`
(libpq). Their stderr is never echoed, so no value of those variables reaches
stdout, stderr, `cost.json`, `summary.json` or `hops.json`.

## Flags

| Flag | Default | Meaning |
|---|---|---|
| `--n <int>` | `1000` | Planned messages. `--live` refuses below 1000. |
| `--plan-limits <file>` | `ops/bench/c2/b/plan-limits.json` | Plan usage limits. |
| `--evidence-dir <dir>` | `evidence/g7-c2b` | Where `cost.json`, `summary.json` and `hops.json` go. |
| `--live` | off | Operator opt-in: send the messages. Without it no call is made. |
| `--webhook-url <url>` | none | With `--live`: where the messages are POSTed (the bridge's GOWA webhook). |
| `--chat-jid <jid>` | none | With `--live`: the WA group the messages come from. |
| `--wall-cap-s <int>` | `3600` | Run cap, 1..3600 s. Sending stops when it is reached. |
| `--fake` | off | Self-test mode: `curl`, `psql` and `docker` are fakes on `PATH`; `mode: "fake"`, `pass` always false. |
| `--cost-json <file>` | none | `--fake` only: the gate reads `<file>` back instead of the `cost.json` just written. |
| `--messages <file>` | none | `--fake` only: message set instead of `golden.jsonl`. |

Exit codes: 0 dry run, or the run passed (fake mode: every gate held); 1 a
stop or a failed rule; 2 usage error (bad flag; nothing written).

## Filling `plan-limits.json`

The file ships with every limit, `window_hours`, `source` and `read_on` set
to `null`, so the default run stops with `reason: "missing"`. On the day of
the run, for each step:

| Step | `provider` | `model` | Plan |
|---|---|---|---|
| `s1` | `codex_cli` | `gpt-6-luna` | ChatGPT subscription via Codex CLI |
| `s2` | `claude_cli` | `Claude Haiku` | Claude subscription via Claude Code CLI |

1. Open the provider's official plan / usage-limit page.
2. Set `limit_calls_per_window` and `limit_tokens_per_window` (non-negative
   integers) and `window_hours` (a number > 0) from that page.
3. Set `source` to the page's `https://` URL and `read_on` to the date you
   read it (`YYYY-MM-DD`).
4. Write the exact model id the stack uses in `model` (the gate and the
   `ai_attempt` match use whatever is written there; `provider` is the
   `ai_attempt.provider` value).

Never guess a value: an unknown limit stays `null` and the bench stops.

## `cost.json` (written first, every run)

`unit`, `generated_at` (UTC), `calls` (= `--n`), `models[]` (each step as in
`plan-limits.json`), `tokens {input_per_call, input_method, margin: 1.5,
output_cap: 80, bytes{...}}`, `fall_through: "every call pays s1 and s2 (upper
bound)"`, `usage[] {step, est_calls, est_tokens, actual_calls, actual_tokens,
tokens_unknown}`, `total_usd: null`, `limit_usd: null`, `status`
(`proceed` | `stop`) and `reason` (`null` | `missing` | `over_limit`).

- `input_per_call` = ceil(1.5 x B / 3); B = bytes of
  `prompts/job_a/v1/{system.txt, schema.json, examples.jsonl, user.tmpl}` +
  the `docs/ai-prompts.md` §3 header block + 2,048 (ctx) + the longest message.
  Bytes / 3 over-counts tokens, so this stays an upper bound.
- Per step: `est_calls` = calls, `est_tokens` = calls x (`input_per_call` + 80).
- `missing` when any limit, `window_hours`, `source` or `read_on` is null,
  absent, non-numeric or badly formed (or the plan file or prompt set cannot
  be read). `over_limit` when `est_calls` or `est_tokens` exceeds a step's
  limit. Equal to the limit proceeds.
- After a live run the `actual_*` fields are filled from `ai_attempt`
  (calls and summed `tokens` per step's provider and model; `tokens_unknown`
  counts attempts with null tokens). NFR-7 is report only.

## Gate and the A25 flag

The messages are sent only when all hold: (a) `cost.json` reads back from
disk, parses and has every field; (b) its `calls` equal `--n` and its
`models` equal `plan-limits.json`; (c) `status` is `proceed` and every
`est_*` is within its limit; (d) `--live` was passed.

On any stop the bench sends nothing, starts no `curl`, `psql` or `docker`,
prints `c2b: STOP <reason>: no call made; flag Lakshmana (A25): <reason>`,
writes `flag: "flag Lakshmana (A25): <reason>"` to `summary.json` and exits 1.
Reasons: `missing`, `over_limit`, `cost_json_missing`, `cost_json_invalid`,
`cost_json_incomplete (<field>)`, `calls_mismatch`, `models_mismatch`. Tell
Lakshmana: a stop needs a person to fill or raise the limits, not a retry.
A `proceed` estimate without `--live` is a dry run: exit 0, no call,
`flag: null`.

## Live run

1. Image digests: `docker ps` for compose project `toolaah`, then
   `docker image inspect` on each running `toolaah-*` image.
2. Snapshot the `metric_latency` rows with `path = 'cloud'` (`psql` with the
   libpq `PG*` variables).
3. POST exactly `--n` messages to `--webhook-url`, one at a time, never
   retried: `{chat_id, sender_id, timestamp, message: {id, text}}` (the shape
   `toolaah-wa-bridge` maps). Texts are the `input.text` of
   `prompts/job_a/v1/golden.jsonl`, cycled; ids are unique
   (`c2b-<UTC stamp>-<pid>-<000001>`). Sending stops at the wall cap.
4. Poll every 5 s until the new cloud rows with t7 cover the accepted sends,
   75 s after the last send at most, or the cap.
5. New cloud rows = after minus before (`defects/D-542.md`: `metric_latency`
   has no message key, so **no other WA traffic may run during the bench**).
   `ai_attempt` rows are read with `claim_key like 'c2b-<stamp>-<pid>-%'`.

`summary.json` `{unit, commit, image_digests[], pass, mode, flag, numbers}`;
`numbers` has `n`, `p50_ms`, `p95_ms`, `p99_ms` (t0 -> t7, nearest-rank),
`p99_indicative` (true below n = 1,000), `wall_s`, `runner_max_rss_mb`,
`est_cost_usd` and `actual_cost_usd` (null), `actual_tokens`, `sent`,
`send_failed`, `usage`, `providers[] {provider, model, attempts}`, `checks`
and `failures`. `hops.json` has n, p50/p95/p99, max and a fixed-bucket
histogram for each hop t0_t1 .. t6_t7 and for t0_t7; t1_t2 and t6_t7 cross
hosts (00-contracts-db-ledger §2) and are flagged `cross_host`.

`pass` is true only with `mode: "live"` and none of these failures: a failed
send; the wall cap (1 h) reached; n < 1,000 cloud rows with t0 and t7; a reply
> 60 s after t0 or a row with no t7; a `claim_key` with more than one `ok`
attempt; any `local_qwen` attempt (Qwen is off by default, ADR-025); runner
peak RSS (self or children) > 512 MB; unreadable image digests or commit.

## Operator's live-run steps

Not before U2.00 (PC stack) and U3.02a have merged.

1. Bring the PC stack up (compose project `toolaah`) with no other WA traffic.
2. Fill `plan-limits.json` (above) and commit it.
3. Dry run, Linux: `bash ops/bench/c2/b/run.sh`. It must exit 0 and
   `evidence/g7-c2b/cost.json` must show `"status": "proceed"`. A stop prints
   the A25 flag: tell Lakshmana and stop there.
4. Live run, Linux (WSL shell), with `PG*` set for the stack's DB:
   `bash ops/bench/c2/b/run.sh --live --webhook-url <bridge webhook URL> --chat-jid <group jid> | tee evidence/g7-c2b/linux.log`
5. Live run, Windows: `wsl -d Ubuntu -- bash -lc "cd <worktree>; bash ops/bench/c2/b/run.sh --live --webhook-url <url> --chat-jid <jid>"`,
   output saved as `evidence/g7-c2b/windows.log`. Each live run uses plan
   usage: check `cost.json` again before the second one.
6. The live logs, `cost.json`, `summary.json` and `hops.json` replace the
   dry-run files committed by the factory in `evidence/g7-c2b/`.

## Self-test

`bash ops/bench/c2/b/test.sh` runs every case against `fakes/{curl, psql,
docker}` (they log every call to the case's `calls.log`, and any key, token or
`PG*` variable they were handed). No stack, network, key or plan usage. One
`PASS`/`FAIL` line per case, non-zero exit on any failure. Cases:
`U3_12b_cost_estimate_arithmetic`, `U3_12b_gate_proceed_at_limit`,
`U3_12b_gate_stop_over_limit`, `U3_12b_gate_stop_missing_plan_limit`,
`U3_12b_gate_stop_missing_cost_json`, `U3_12b_gate_stop_price_no_source`,
`U3_12b_gate_stop_price_no_date` (plan-limit `source` / `read_on` under
RULING-0720), `U3_12b_no_paid_call_without_live`, `U3_12b_no_call_on_any_stop`,
`U3_12b_live_stops_at_planned_count`, `U3_12b_wall_cap`,
`U3_12b_keys_never_printed`, `AT-NFR-1-a`, `AT-NFR-7-a`, `AT-FR-13-a`,
`U3_12b_evidence_summary_json_complete`, `U3_12b_help`.
