# CR-120 doc drift (not edited here)

The ruling on #777 (Lakshmana, 12-12 12:20 IST) gates `POST /v1/test/clock` on the cargo feature
`test-clock` **and** the loaded `site.toml` having `site = "test"`. There is no `role = "test"`:
`contracts/schemas/site.schema.json` and `config.rs` know only `primary | standby | wa`, and the
test site files use `role = "primary"`, `site = "test"`.

These files still say "role `test`" and are out of this job's owned paths; a doc CR should change
them to `site = "test"`:

| File | Line | Text today |
|---|---|---|
| `decisions/ADR-019-test-seams-clock-mock-ai-freeze.md` | 9 | "served only when site role = `test`" |
| `03-hld-test.md` §1 | 23 | "core and bridge run with role `test` and feature `test-clock` (§4)" |
| `03-hld-test.md` §4 | 42 | "served only when the role is `test`" |
| `04-lld/02-w2-core-bin.md` §1 step 3 | 13 | "`FakeClock` if role `test` + feature `test-clock`" |
| `04-lld/02-w2-core-bin.md` §1 step 7 | 17 | "role `prod` ... role `test` may keep mocks" (the binary keeps `Mode::Prod` under `test-clock`; `Mode` is not a site role) |

Also not referenced yet: `contracts/openapi/paths/test.yaml` is test-only and is not listed in
`contracts/openapi/core-v1.yaml` `paths` (its header comment says so).

The bridge half of D-603 is CR-123 (#785).
