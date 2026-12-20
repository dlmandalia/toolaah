# U3.02c: real-clock latency, UI save, re-allot and dashboard (pass)

The passing U3.02c run comes from CR-186 (D-666). This folder holds only copies of that run's output. For the full run description, the seed, the create re-allot handling, the outbox check and the service logs, see `evidence/CR-186/`.

- Commit: `dc8d59252e867a209dab641f29245d126366eecc` on `factory/426-cr-186-d-666` (base `origin/main` `40839e95`).
- Run: 2026-12-20T19:21:40Z, `bash evidence/CR-186/run.sh 2>&1 | tee evidence/CR-186/run.log`. Scratch project `toolaah-cr186`, core on the real `SystemClock` (`TOOLAAH_TEST_REAL_CLOCK=1`), 440 seeded free 30 kg silver bars, re-allot triggered by the product (CR-185). The driver writes nothing to the DB.
- Image digests (`docker image inspect` of the running containers):
  - `toolaah-ai-adapter:test` `sha256:fcee548c3244b084df9f26acc08c9031b7a05bf421f578eaee5a70784aa99966`
  - `toolaah-core:test` `sha256:1f7133c557affb5112b5cf8097cc759ae3daa5ad4288cd938bfb771e3f99e646`
  - `toolaah-gowa-stub:test` `sha256:75a1d273f8851829c447b4dabf855e03a92d52609cc31d74ae1ef6ec6e60ba6f`
  - `postgres:16` (primary and standby) `sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a`
  - `toolaah-wa-bridge:test` `sha256:fd1be98c856265b7bb97ac8b029a2e4b1fe758ceb850caadbd1976ceb4553491`

## Results
`summary.json` has `"pass": true`.

| flow | attempts | valid n | incomplete | p50 | p95 | p99 | max |
|---|---|---|---|---|---|---|---|
| Save | 200 | 200 | 0 | 9955 us | 12484 us | 16634 us | 29491 us |
| Dashboard | 200 | 200 | 0 | 2925 us | 4722 us | 6693 us | 13227 us |
| Re-allot | 200 | 200 | 0 | 20433 us | 24704 us | 29468 us | 37162 us |

Re-allot hop p95, pickup included: pickup 9366 us, snapshot 4538 us, solve 215 us, alloc txn 7071 us, fanout 4850 us; sum 26040 us. Every re-allot sample's row was `ok`.

## Files
- `summary.json`: byte copy of `evidence/CR-186/summary.json` (`cmp` exit 0).
- `run.log`: copy of `evidence/CR-186/run.log`.
