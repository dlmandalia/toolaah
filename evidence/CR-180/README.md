# CR-180 (D-660): U3.02a real-clock driver drives the CR-177 file path; live n = 200 code + 200 file

## Run (the evidence run: run 2)
- Commit: `0991cfe8d3db87943a77d6f6c127eee5a5dc8252` on `factory/420-cr-180-d-660` (base `origin/main` `fba9bef1`). The worktree was clean (`worktree changes: 0 paths`).
- Host: `prediator`, WSL2 Ubuntu 24.04.4 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-17T18:25:09Z.
- Command: `bash evidence/CR-180/run.sh <worktree> > evidence/CR-180/run.log 2>&1` (here `CR180_OUT` pointed at this folder). `run.log` is the unedited output. The script:
  - re-execs under `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr180`, and the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr180 -f compose.test.yml --profile full up -d --wait` (exit 0).
- **Seed, over `docker compose exec -T toolaah-postgres psql` on `toolaah-cr180` only:**
  - `tests/e2e/notes/seed.sql`: legal entity `U322 LKS` and one issuer;
  - golden party `PAREKH BROTHERS RAJKOT` (code `GC-PAREKH-BROTHERS-RAJKOT`, role `client`, aliases `parekh brothers` and `parekh brothers rajkot`, from `tests/golden/booking/seed.toml`);
  - `tests/e2e/notes/default_issuer.sql` (`default_issuer` = `"1"`).
  - A setting was added, so core, bridge and AI adapter were restarted and waited healthy. After the restart, core no longer logs `DoService unset` or `Asks unset`.
- **Probe**, one sample per path in the driver's payload shape:
  - code `2 peti with GST price 179999 Parekh brothers Rajkot` got `👀` then `👍`, claim DONE 200, 1 trade;
  - file got `File read: packing list, 3 bars. Checks passed.`, claim DONE 200.
- **Live test:** `U302A_COMMIT=0991cfe8... U302A_IMAGE_DIGESTS=<4 running image ids> U302A_SUMMARY_OUT=evidence/CR-180/summary.json cargo test -p toolaah-e2e code_file::live -- --ignored --test-threads=1 --nocapture`, exit 0, 209 s. Load average was 2.80 before and 1.95 after.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `down -v` of `toolaah-cr180` only (`down exit: 0`). `git checkout -- compose.test.yml` then ran from the trap. `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr180 ps -a` listed no container. No unmasked Postgres URL appears in any file here.

## Results (run 2, `run.log`, `summary.json`)
t0 is the stub webhook `t0` and t7 is the `received_at` of the send that targets that message id and is not the 👀. Real clock only.

| Path | n | incomplete | wrong_path | p50 | p95 | p99 (indicative, n < 1,000) | max | gate |
|---|---|---|---|---|---|---|---|---|
| code | 200 | 0 | 0 | 495 ms | 508 ms | 510 ms | 512 ms | pass (p95 <= 6 s, every reply < 60 s) |
| file | 200 | 0 | 0 | 484 ms | 498 ms | 789 ms | 2,272 ms | pass (p95 <= 15 s, every reply < 60 s) |

`summary.json`: `pass: true`, `commit` `0991cfe8d3db87943a77d6f6c127eee5a5dc8252`, 4 image digests.

**Reply breakdown** (`/test/sends`, 603 sends):

| Path | Samples with a send | Reply |
|---|---|---|
| code | 200 of 200 | 200 x `👍` reaction (a booking) |
| file | 200 of 200 | 200 x text `File read: packing list, 3 bars. Checks passed.` |

Claims after the run: 400 `LAT...` claims, all `DONE` with HTTP 200. Trades: 201 `source = 'wa'` trades (200 code samples plus the probe).

**Result: PASS.**

## Run 1 (kept in `run1/`, not the evidence run)
- Commit `e9baf61d`, same script except for the restart check, 2026-12-17T18:10:23Z.
- The code body was GC-01d with only the price stepped (`2 peti with GST price <180301+seq> ...`). The probe (2 peti) booked. Every one of the 200 code samples then got the 409 duplicate hold, text "This looks like a repeat of an earlier trade. Please confirm before it is saved.", because the NFR-25 key is party, commodity, qty, premium and trade day (`04-lld/00-contracts-db-domain.md`, `trade_dup_key_uq`), not price.
- File was 200 of 200 `File read: ...`. The numbers were: code n 200, p50 495, p95 509, max 1,359 ms; file n 200, p50 484, p95 645, max 1,573 ms, `pass: true`.
- That run measured a hold reply, not a booking, so it does not meet R5. The body was changed to step the peti count as well (`<3+seq> peti ...`, commit `0991cfe8`) and the run was made once more.
- Run 1 also had a script bug: it read the `default_issuer` result from the wrong output line, so it printed "already set: no restart" though the row was added, and core was not restarted. The probe booked anyway. Run 2 reads the `-q` `returning` value and restarted.
- The numbers were not tuned: run 1 also passed both gates. The re-run changed what the code path measures. It was not done to turn a fail green.
