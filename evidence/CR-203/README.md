# CR-203 live pending-delivery e2e (D-683, G7 F-3)

## Command

```
bash evidence/CR-201/run.sh
```

Run from the job worktree on commit `7b6703ef` (branch `factory/445-cr-203-d-683`, base
`origin/main` `f9174146`), on scratch compose project `toolaah-cr201` (never `toolaah-test`).
The script writes into `evidence/CR-201/` (hard-coded); `e2e.log`, `toolaah-core.log`,
`postgres-errors.log` and `summary.json` were copied here and `evidence/CR-201/` was then
restored with `git checkout -- evidence/CR-201/`. `summary.json` says `"unit": "CR-201"` because it
came from that script's `summary.py`.

The end of `e2e.log` shows `down -v` for `toolaah-cr201`, a clean `compose.test.yml`, and an empty
`docker compose -p toolaah-cr201 ps -a`.

## Totals

| total | passed | failed | quorum_lost | unexpected_503_504 |
|------:|-------:|-------:|------------:|-------------------:|
| 12    | 7      | 5      | 0           | 0                  |

Before this change (CR-201 rerun in issue #960) the 9 WA tests all failed with
`no WA reply in <jid> to "<text>" within 20 s`. Now every WA command gets a reply: help, report,
refusal and the LKS all-parties report all reach the GOWA stub.

Passed: `r10_wa_number_of_two_parties_is_2027`, `r11_wa_unknown_number_in_lks_group_gets_all_parties`,
`r11_wa_unknown_number_outside_lks_group_is_2027`, `r15_wa_free_text_gets_help_not_400`,
`r7_date_param_in_header_and_body_are_400_2026`, `r7_date_params_in_query_are_400_2026`,
`r8_party_params_are_400_2026_with_no_b_data`.

## The 5 failures: one cause outside the owned paths

| test | log line (`e2e.log`) |
|---|---|
| `prd_fixture_end_to_end` | `PRD WA A: want a report, got "Sorry, this number cannot get the pending-delivery report. Please contact LKS."` |
| `r9_wa_own_number_gets_own_party_only` | `R9 A's number: want a report, got "Sorry, this number cannot get ..."` |
| `r15_wa_each_accepted_token_gets_a_report` | `pending delivery: want a report, got "Sorry, this number cannot get ..."` |
| `timeout_3007_on_http_and_wa` | `WA under lock: want the retry text, got "Sorry, this number cannot get ..."` |
| `r11b_wa_own_number_in_lks_group_gets_own_party_only` | `R11b A in lks_group: ... must not be shown: "Pending delivery ..."` (the all-parties report) |

Each one sends from a number that the suite saved as a party contact. The party lookup finds no
party for it: in a plain chat or DM that is 2027 (the refusal), and in an `lks_group` chat it is
the all-parties scope (R11b). The timeout test's WA leg is refused before it reaches the lock.

Cause: the two sides of `party_contact.number` use different formats.

- The suite adds the contact through `POST /v1/parties/{id}/contacts` with `+919…`
  (`fresh_number()`). `toolaah_party::contacts::ContactsCore::add`
  (`crates/toolaah-party/src/contacts/contacts_core.rs:30`) stores the number trimmed but
  otherwise as given, so the row holds `+919…`.
- `toolaah_party::jid_lookup::resolve_actor` turns the sender jid `919…@s.whatsapp.net` into
  `919…` with `normalize_jid` / FR-74 `normalize_number` (no `+`), and runs
  `SELECT DISTINCT party_id FROM party_contact WHERE number = $1`. That matches no row.

`postgres-errors.log` has only the replication `START_REPLICATION` lines and one expected
`canceling statement due to statement timeout` (the timeout test's HTTP leg, 3007). `toolaah-core.log`
has the 10 start-up lines and no runtime error. No `pending-delivery WA reply not written` line was
logged.

The fix is in `crates/toolaah-party` (store the FR-74 normalised number on contact add, or
normalise both sides the same way), which is outside this issue's owned paths. Per the spec it is
not changed here, and the resolver (who sees which party) is left as it is. It needs a follow-up
issue.
