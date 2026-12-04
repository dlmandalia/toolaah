# U3.24 settle bench (F3 / C-1, G7)

Bench body for the M38 `[[bench]] settle` that U2.37 declares in `crates/toolaah-notes/Cargo.toml`,
plus the gate that reads its output. LLD: `04-lld/05-delta-v027-budgets.md` §1, §2, §4;
`04-lld/05-delta-v027-txn.md` §2, §3, §5; `04-lld/00-bench-hooks.md` §2.

**The `gvps` profile injects G-VPS limits into in-file fakes. It is not the G7 measurement on the
real primary PC and VPS.** The bench drives the real U2.27 `Settle` confirm through the
`SettleService` port, but storage is a set of fakes that sleep for the injected latency. The
real-VPS G7 run needs a Postgres-backed settle store (see `evidence/U3.24/defects.md`).

## Run

| | Linux | Windows |
|---|---|---|
| bench + gate | `bash ops/bench/settle/run.sh [flags]` | `pwsh ops/bench/settle/run.ps1 [flags]` |
| default `--out` | `evidence/U3.24/run-linux` | `evidence\U3.24\run-windows` |
| gate only | `python3 ops/bench/settle/latency_gate.py <dir>` | `python ops\bench\settle\latency_gate.py <dir>` |
| gate tests | `python3 -m unittest ops/bench/settle/test_latency_gate.py` | `python -m unittest ops\bench\settle\test_latency_gate.py` |
| self-test | `cargo test -p toolaah-notes --features bench --bench settle` | same |

The wrappers run `cargo bench -p toolaah-notes --features bench --bench settle --locked -- --out <abs dir> [flags]`,
then the gate on that directory, and exit with the gate's exit code. They call
`ops/bench/common/latency_gate.py` instead when U2.18 ships one (same contract); until then the
settle-local `latency_gate.py` is used.

Without a `--bench` argument (`cargo test`), the bench binary runs its self-test checks instead:
`AT-FR-126-a`, `settle_bench_gate_scripts_exist` and `settle_bench_records_fields`, each printed as
`test <name> ... ok|FAILED`; it exits non-zero if any fail.

## Flags (bench mode)

| flag | default | meaning |
|---|---|---|
| `--out <dir>` | required (wrappers set it) | output directory, created if missing |
| `--profile gvps\|none` | `gvps` | `gvps`: injected G-VPS latency (below); `none`: no delay |
| `--reps N` | 10 | reps; each rep runs every config, the config order rotates per rep (interleaved) |
| `--txns-per-rep N` | 100 | settle txns per rep for `single` and `rev32` (default run: n = 1,000 per config) |
| `--rtt-p99-ms N` | 40 | nearest-rank p99 of the injected VPS RTT (G-VPS) |
| `--fsync-p99-ms N` | 10 | nearest-rank p99 of the injected VPS fsync (G-VPS) |

Exit codes: 0 the run completed, 1 the run failed (a settle returned an error), 2 bad flag (usage
on stderr).

## Profiles

`gvps` (budgets §1: local-sized step p99s; G-VPS 40 + 10 only in COMMIT wait):

- every statement the fakes run sleeps 100 µs, plus 5 µs per allocation row it touches;
- every COMMIT sleeps RTT + fsync, each drawn from a piecewise-linear quantile function with
  splitmix64 draws, seed `0x5E771E24` (one generator per run, shared by all threads);

  | u (quantile) | 0 | 0.50 | 0.90 | 0.99 | 1.00 |
  |---|---|---|---|---|---|
  | RTT, x `--rtt-p99-ms` | 0.05 | 0.15 | 0.40 | 1.00 | 1.25 |
  | fsync, x `--fsync-p99-ms` | 0.05 | 0.15 | 0.40 | 1.00 | 1.50 |

  At the defaults: RTT p50 6 ms, p99 40 ms; fsync p50 1.5 ms, p99 10 ms. Both p99s sit exactly at
  the flags; the self-test checks 100,000 draws land within 1 ms. The F17 result depends on the
  *mean* COMMIT wait (about 12 ms here), because every write in the burst queues on `ledger_head`.

`none`: no sleeps (used by the self-test for a fast run).

All injected waits are `std::thread::sleep`, so a busy host adds wake-up jitter to every field.
`under_head_ms` (2 statements, gate 5 ms) shows it first: run on a quiet host.

## What runs

- Fakes (in `benches/settle.rs`) implement `SettleStore`, `NoteStore`, `Cutter`, `Db`, `Tx`,
  `Settings` and `Clock`. They count writes per table (settlement, note, note_number, outbox,
  event, ask, allocation, ...), roll back on `Tx` drop, and stamp each step by the method called.
- Concurrent txns serialize on one shared `ledger_head` (held from RT1 until COMMIT returns) and
  one note series row (held from the series lock until COMMIT returns).
- Configs, each run in every rep:
  - `single`: GC-16 settle (35 kg, sell net 153752, buyback net 152739) over 1 allocation row;
  - `rev32`: the same settle whose qty-down covers 32 allocation rows (32 reversals);
  - `burst` (F17): 20 UI saves + 1 re-allot + 2 settles started together on 23 threads. Saves and
    the re-allot are modelled writes (BEGIN, 2 statements, then RT1 + RT2 + COMMIT under
    `ledger_head`, same COMMIT wait); the settles are real `SettleService` confirms.
- Outage configs (`outage.txt`), also checked by `AT-FR-126-a`:
  - `begin_3001_zero_writes`: `Db::tx` returns 3001 QUORUM_LOST; the confirm returns 3001, 0 writes
    in every counted table, the ask stays OPEN;
  - `commit_3006_persisted_retry` / `commit_3006_not_persisted_retry`: the first `Tx::commit`
    returns 3006 HELD after the txn did / did not persist; a retry with the same answer claim
    gives exactly 1 settlement, 1 note and 1 note_number.

## Output

`<dir>/settle.csv`, one row per `single` / `rev32` settle txn:

`rep, config, txn, pool_ms, fence_ms, trade_f6_ms, alloc_ms, series_ms, settle_cte_ms, ask_cas_ms, claim_done_ms, head_rt1_ms, head_rt2_ms, under_head_ms, under_head_rts, commit_wait_ms, head_hold_ms, series_hold_ms, txn_ms`

| field | definition (ms, 3 decimals) |
|---|---|
| `pool_ms` | `Db::tx()` start to the fence start |
| `fence_ms` | `claim_lock` start to `trade_lock` start |
| `trade_f6_ms` | `trade_lock` + `stored` + `ask_state` + F6 check, to the alloc start |
| `alloc_ms` | `Cutter::cut` (lock + set-based qty-down), to the series step start |
| `series_ms` | issuer read + series upsert/lock, to the settlement insert |
| `settle_cte_ms` | settlement + note + note_number (incl. series advance), to the ask CAS |
| `ask_cas_ms` | ask OPEN -> ANSWERED CAS, to claim DONE |
| `claim_done_ms` | claim DONE, to head RT1 start |
| `head_rt1_ms` | RT1 `ledger_head FOR UPDATE` call (incl. any wait for the head) |
| `head_rt2_ms` | RT2 events + head + outbox call |
| `under_head_ms` | `head_hold - commit_wait` |
| `under_head_rts` | statements issued under the head, RT1 to COMMIT (must be 2) |
| `commit_wait_ms` | `Tx::commit()` call to its return |
| `head_hold_ms` | RT1 start to COMMIT return |
| `series_hold_ms` | series lock start to COMMIT return |
| `txn_ms` | `Db::tx()` start to COMMIT return (queue wait before BEGIN excluded) |

A step that cannot be told apart through the ports would be written `NA` and listed in
`evidence/U3.24/defects.md`; none is today. The gated fields are never `NA`.

`<dir>/burst.csv`: `rep, kind, ms`, kind `ui_save` (start to COMMIT return), `reallot` or
`settle` (start to confirm return).

`<dir>/outage.txt`: one `PASS <name>` or `FAIL <name>: <why>` line per outage config.

## Gate (`latency_gate.py <dir>`)

Python 3, standard library only. Writes `<dir>/gate.txt` and prints it. Nearest-rank percentiles
(index = ceil(q*n), 1-based); n, p50, p95 and p99 per gated field, per config and for all configs;
a p99 with n < 1,000 is labelled `indicative` (00-bench-hooks §2) and still gates.

| gate | limit | source |
|---|---|---|
| `under_head_ms` p99, each config and all | <= 5 | budgets §1 (C-1 under-head cap), txn §3 |
| `under_head_rts` on every row | == 2 | budgets §1 / §4, txn §3 (C-1: RT1 + RT2) |
| `head_hold_ms` p99 | <= 60 | budgets §1 / §2 (M38 head hold, NFR-18) |
| `txn_ms` p99 | <= 150 | budgets §1 / §2 (M38 settle, excl. queue) |
| `series_hold_ms` p99 | <= 75 | budgets §1 / §2 (M38 series hold) |
| `rev32` present | n > 0 | budgets §4 (32-reversal worst case) |
| `ui_save` p99 (F17 burst) | <= 500 | budgets §4, 00-bench-hooks §2 |
| distinct reps | >= 10 | budgets §4, 00-bench-hooks §2 |
| every `outage.txt` line | `PASS` | budgets §4, txn §5 |

Exit codes: 0 all gates pass, 1 any gate fails, 2 usage error or a missing or unreadable input.
