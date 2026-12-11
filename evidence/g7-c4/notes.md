# U3.14 notes: live C4 run is an operator follow-up

- **No live run at build time.** No stack with gowa-stub, the real ai-adapter
  (U1.75) and cloud credentials was reachable from the build. The committed
  `summary.json` comes from the default (fakes) run: `source: "fakes"`,
  `pass: false`, all six gates true on the all-pass fake scenario. The logs
  show `test.sh` and the default `run.sh` on Linux and from Windows PowerShell
  through `wsl`.
- **To run it live:** copy `ops/bench/c4/bench.conf.example` to
  `ops/bench/c4/bench.conf` (or point `TOOLAAH_C4_CONF` at a copy), set
  `stub_url`, `pg_dsn` (a read-only role is enough), `chat_jid`, `sender`,
  `images`, and the slow-case and RSS commands, then
  `bash ops/bench/c4/run.sh --live`. Commit the live `summary.json`, the run
  log as `linux.log` / `windows.log`, and any `defects/D-56x.md` it writes.
- **Expected gap: permits not verifiable from `ai_attempt`.**
  `contracts/sql/0013_setting_metric.sql` has no start time per attempt, so
  without an `attempts_cmd` that prints `start_ms` the live run reports
  `permits_verifiable: false`, does not pass the permit gate and files a
  D-56x for M35 (`ai_attempt` start time). The bench never estimates starts.
- **Slow case is host-specific.** The chain caps end the AI step by t0 + 17.85 s,
  so the 45 s holding reply needs `slow_on_cmd` / `slow_off_cmd` that hold a
  message in `IN_PROGRESS` past 45 s on a test stack. Without them
  `holding_exercised` is `false` and `holding_45s` is not passed.
- **Qwen is off for go-live (ADR-025).** With no local step in the chain the
  live `peak_local` is 0, which passes the local permit gate (<= 1); the slow
  and busy messages fall through to the WA group ask. The bench never dials
  toolaah-qwen or 127.0.0.1:18091.
- **Payload shape.** Webhooks use the GOWA shape `mapGowaPayload` expects
  (`evidence/U1.83/gowa-payload.md`); the claim key is the message id. Holding
  replies are told apart by `outbox.kind = 'holding'` with the same text,
  assuming the holding payload carries `claim_key` and `text` as in
  `00-contracts-api.md` line 17.
