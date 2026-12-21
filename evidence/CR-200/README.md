# CR-200 (#946): stale gate-version guard (D1) and party_send_switch UPDATE grant (D2)

**Result: `result: ok`** ([linux.log](linux.log), [summary.json](summary.json)), run on WSL2
Ubuntu against a throwaway `postgres:16` container (`cr200-pg16-$$`, removed on exit).

## What the run proves

- **D1.** `PgHandoffStore::read_gate` re-reads the latest `outbound_gate` `ver` with no lock
  after its `FOR SHARE` wait and reads `Closed` on a mismatch. With that change, the unchanged
  `m21_handoff_bench` `gate_close_20` case has 0 failures (CR-194 had 111 of 220) and its latency
  caps still hold. `t5_t6`, `t6_release` and both `lock_order` cases also pass.
- **D2.** Migration `0228_party_send_switch_for_share_grant.sql` grants `UPDATE` on
  `party_send_switch` to `toolaah_app`. PostgreSQL needs that privilege for the `FOR SHARE` row
  lock in `SHARE_SWITCH`. The probe applies every `contracts/sql/*.sql` to its own database,
  seeds one party and switch row, and runs `SHARE_SWITCH` as `toolaah_app`. It locks 1 row with
  no `42501`, and `has_table_privilege` gives SELECT and UPDATE true, DELETE and TRUNCATE false.
  This grant is what lets a non-DO-pack handoff lock switch rows as `toolaah_app`.

## Command

```
bash evidence/CR-200/run.sh 2>&1 | tee evidence/CR-200/linux.log
```

The script runs the same bench command as `evidence/CR-194/run.sh`:

```
cargo test -p toolaah-outbox --locked --features pg-tests --test m21_handoff_bench -- --include-ignored --nocapture --test-threads=1
```

It writes `linux.log`, `summary.json` and `pg_locks.txt` here, and never touches
`evidence/CR-194/`. Set `CR200_PG_PORT` to change the host port (default 58200).

## Note

The CR-194 bench still times DO-pack rows, its workaround for D2. Changing the bench is out of
scope for CR-200, so the D2 proof is the separate `toolaah_app` probe above, not the bench.
