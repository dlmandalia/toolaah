# ADR-019: Test seams: injectable clock, deterministic AI mock, test stack, hot-path freeze
Status: proposed (G3; reviewers Indrajit + Dipen; input Sushena 07-test-plan v0.2)
Date: 2026-11-27 (IST) · Stage: G3 · Product: toolaah · Decider: Vishwakarma

## Context
07-test-plan v0.2 needs E2E with WA and AI mocked and a fake clock, a `compose.test.yml`, and 100% coverage on hot paths "pending freeze". Many rules are time-based (21:00 digest, 30 min reminder, 45 s holding reply, leases, FY rollover for DO numbers, AI deadlines). Real time and real providers make tests slow and flaky; about 100 parallel builder sessions need the same seams from wave 0.

## Decision
- **Clock port** in `toolaah-clock` (wave 0): `now_utc`, `today_ist`, `monotonic`, `sleep_until`. `SystemClock` is built only in binary `main`; `FakeClock` in tests. CI bans direct time calls (clippy `disallowed-methods`, eslint in wa-bridge). Business SQL takes time as a parameter, never `now()`. E2E control `POST /v1/test/clock`, compiled only with feature `test-clock`, served only when site role = `test`.
- **AI mock provider** `mock` in toolaah-ai-adapter: fixture lookup by sha256(job, prompt_ver, canonical input) returning ok/timeout/limit/error/invalid with `delay_ms` on the fake clock; missing fixture = `invalid`. Refused in any non-test chain.
- **Test stack** `compose.test.yml` (repo root, owner U0.9; M36 keeps `toolaah-gowa-stub/` and e2e): Postgres 16 primary + 1 sync standby, core, ai-adapter (`[mock]`), wa-bridge, `toolaah-gowa-stub`; same images; no env vars (ADR-008/014); fixed test DB URL in `tests/site/primary.toml`; ephemeral named volumes (`down -v`); healthchecks for `up --wait`. U0.4/U0.5 apply their SQL against the published test primary.
- **Hot-path freeze:** list in `contracts/hot-paths.toml` (parser, claim, allocator, DO/PF numbers, money/tax, EOD, ledger). Contracts freeze at end of W0; code freezes at end of W2 (defect fixes with a regression test only); release freeze at the first green W3 run.
Detail: `03-hld-test.md`.

## Consequences
- Time and AI behaviour are reproducible; FR-120 fall-through and FR-11 timer tests run in milliseconds.
- Every module must take a `Clock`; a direct time call fails CI.
- Test-only endpoints and the mock provider add code that must never be live: guarded by feature flag plus site role, and checked by a G7 prod-image scan.
- Rejected: real cloud calls in CI (cost, flakiness, ToS); sleeping tests; per-module ad-hoc time mocks.
