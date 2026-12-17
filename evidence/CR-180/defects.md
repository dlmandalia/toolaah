# CR-180 defects and findings (U3.02a real-clock run, code and file)

Evidence run: `run.log` in this folder (run 2). It is one run of `run.sh` on scratch project `toolaah-cr180`, 2026-12-17, Linux (WSL2, Ubuntu 24.04.4), checkout `0991cfe8`. Real clock only; no fake clock was set or moved.

## Result: PASS (Linux only)

| Path | Result |
|---|---|
| code | n 200, incomplete 0, p50 495 ms, p95 508 ms, p99 510 ms (indicative), max 512 ms. All 200 got a `👍` booking. |
| file | n 200, incomplete 0, p50 484 ms, p95 498 ms, p99 789 ms (indicative), max 2,272 ms. All 200 got `File read: packing list, 3 bars. Checks passed.` |

`summary.json` `pass: true`. The code samples measured a real booking (201 WA trades written, counting the probe), not the CR-172 422 refusal.

## Defects and gaps

| # | What | Owner |
|---|---|---|
| 1 | **`windows.log` is still missing.** `U3_02a_evidence_summary_json_complete` needs `evidence/U3.02a/windows.log` from a real Windows run. No placeholder is written. The `#[ignore]` stays until the operator runs this on Windows. | operator |
| 2 | **t1..t6 are still not measured.** No per-message hop stamps exist on the stack. Only t0 (stub webhook) and t7 (stub `received_at` of the reply) are set, and per-hop histograms are empty. | M35 product issue |
| 3 | **The code path needs a seed that is not in the stack seed.** `tests/site/seed.sql` (protected, out of scope) has no `legal_entity`, party, alias, issuer or `default_issuer`. Without the run script's psql seed, the GC-01d body gets the 422 refusal (CR-172 row 2). Any other live code-path run must apply the same seed. Moving it into the stack seed would be a separate change. | M36 test stack |
| 4 | **GC-01d stepped only in price is a duplicate.** The NFR-25 key (party, commodity, qty, premium, trade day) leaves out price, so run 1's bodies were all held as repeats (409). The driver now steps the peti count (3..202). This is the designed behaviour, not a product bug, but the golden-case README and the CR-172 body note assumed price alone made bodies distinct. | M36 latency suite (done here); for information |
| 5 | **Run 1 restart check was wrong.** It read the wrong psql output line, so core was not restarted after `default_issuer` was added. The probe booked regardless. Fixed in run 2. | CR-180 (fixed) |
| 6 | **The file path reuses one PDF.** Every file sample sends `statics/media/packing_list.pdf`. Content-addressed storage dedups the asset after the first upload, so later samples skip new storage writes. xlsx and image files are not driven (out of scope). | M36, for information |
| 7 | **Little service logging.** The core log has 16 lines and the bridge log 3. The stub and AI adapter logs have 1 and 0 lines. The services log only at startup, so the logs show no per-message trace. | for information |
