# CR-169 defects (D-649; live run run.log)

Run: `bash evidence/CR-169/run.sh` (scratch project `toolaah-cr169`, 55432 not published, under
`flock /home/dipen/.toolaah-factory/live-u322.lock`), 2026-12-16, branch commit 15d6fc96 on
origin/main 30856558. Full notes suite: `test result: ok. 12 passed; 0 failed`.

No defects were found. Both FR-72 ATs passed on the first live run, with no assertion relaxed:

- `at_fr_72_e2e_a`: T-0001 got its one `reminder` row and one `wa_reply` "Premium pending for
  T-0001: waiting 30 min." to the LKS Bullion JID, both `DONE` (attempts 0), seen with the clocks
  held at T0 + N + 1 min (N = 30, core's default; `reminder.premium_min` is not set on the stack).
  No reminder row before T0 + N, no second one in the 5 fake minutes after, none for the priced
  trade.
- `at_fr_72_e2e_b`: with `toolaah-gowa-stub` stopped, T-0003's `wa_reply` counted failed attempts
  and was not `DONE`; after the stub started again it became `DONE` at attempts 2 (well below the
  10 that end it `DEAD`), sent once. No requeue call.

Note (not a defect): the job's lane writes only `tests/e2e/**`, so `run.sh`, `run.log`, the three
service logs and this file were produced in `factory/jobs/409-cr-169-d-649/evidence-CR-169/` and
copied unchanged to `evidence/CR-169/` on the branch by the builder session (only this note edited).
