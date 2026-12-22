# CR-203 live pending-delivery e2e (D-683, G7 F-3)

## Command

```
bash evidence/CR-201/run.sh
```

Run from the job worktree on commit `572ff8cc` (branch `factory/445-cr-203-d-683`, rebased on
`origin/main` `588f8679`, which has #963 / CR-204: the FR-74 normalised `party_contact.number`
and migration 0231), on scratch compose project `toolaah-cr201` (never `toolaah-test`). The
script writes into `evidence/CR-201/` (hard-coded); `e2e.log`, `toolaah-core.log`,
`postgres-errors.log` and `summary.json` were copied here and `evidence/CR-201/` was then
restored with `git checkout -- evidence/CR-201`. `summary.json` says `"unit": "CR-201"` because it
came from that script's `summary.py`.

The only `toolaah-test` text in `e2e.log` is the script's temporary `name:` edit of
`compose.test.yml` to `toolaah-cr201`. The end of `e2e.log` shows `down -v` for `toolaah-cr201`,
a clean `compose.test.yml`, and an empty `docker compose -p toolaah-cr201 ps -a`.

## Totals

| total | passed | failed | quorum_lost | unexpected_503_504 |
|------:|-------:|-------:|------------:|-------------------:|
| 12    | 12     | 0      | 0           | 0                  |

`cargo test -p toolaah-e2e pending_delivery:: -- --ignored --test-threads=1` ended with
`test result: ok. 12 passed; 0 failed` and `result: PASS`.

## History

- Before CR-203 (CR-201 rerun in issue #960): 3/12. The 9 WA tests got no reply in 20 s.
- CR-203 round 1 (`7b6703ef`, base `f9174146`): 7/12. The 5 failures were all senders saved as
  party contacts through `POST /v1/parties/{id}/contacts` as `+919…`, while `resolve_actor` looks
  up `919…`: 2027 in a plain chat or DM, the all-parties scope in `lks_group` (R11b).
- CR-203 round 2 (this run): 12/12 after the rebase onto CR-204, which stores the normalised
  number. R11b (own number in `lks_group` sees only its own party) now passes.

## Logs

- `postgres-errors.log`: the replication `START_REPLICATION` lines, and two expected
  `canceling statement due to statement timeout` lines on the report query, both during
  `timeout_3007_on_http_and_wa` (3007, expected).
- `toolaah-core.log`: the 10 start-up lines and no runtime error. No
  `pending-delivery WA reply not written` line was logged.
