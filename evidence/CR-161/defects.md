# CR-161 defects

Seen in the live U3.22 run (`u322.log`, project `toolaah-cr161`). None of them is in the CR-161
owned paths, so none was fixed here. No holdout test was edited.

| # | Test | What happens | Why it is not CR-161 | Owner / link |
|---|------|--------------|----------------------|--------------|
| 1 | `notes::sc15::at_fr_124_c` (second half) | The allot half now passes: `POST /v1/allotments/run` is refused, and `no_writes("explicit allot before the due day", ..)` passes, because the test only reaches `ctx.core.vault()` after both. It then fails on `core GET /v1/vaults -> 404`, before the DO / pack-list request. | `/v1/vaults` is not mounted in `toolaah-api` / `toolaah-core-bin` (`app.rs`). That route and the DO / pack-list path are out of scope (spec "Out of scope", "Assumptions"). The test itself looks right. | Known: issue #458 (U2.07 defect 4), `evidence/U2.07/defects.md` row 4, `evidence/CR-141/defects.md` row 3 |
| 2 | `notes::sc16::at_fr_126_a` to `_d` | `settle_prem ask Some("Q-00n") ... not seen after 60 polls` | The FR-126 qty-cut settle-premium ask path (M20 / wa-flow), not the allot run. Not touched by this branch. | Not triaged here; for the U3.22 owner |
| 3 | `notes::sc17::at_fr_128_a`, `_b` | `bridge answered the inbound webhook with Some(400)` | The FR-128 inbound webhook path through the WA bridge, not the allot run. Not touched by this branch. | Not triaged here; for the U3.22 owner |
