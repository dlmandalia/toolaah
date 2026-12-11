# U3.07 notes for Lakshmana and the doc owner

- **Input source (ADR-043, feedback 11-12):** the sweep reads the operator's
  local `factory/bin/hidden-gate` summary lines in
  `/home/dipen/hidden-gate-out/main-427c4c87.txt` for origin/main `427c4c87`,
  not a GitHub Actions run. The spec (requirements 1, 2 and 8) still says "CI
  hidden-gate summary" and `tools/test-all.*` output; the ruling replaces both.
  `tools/test-all.sh` and `tools/test-all.ps1` were not run because they read
  the holdout. `summary.json` `image_digests` is `[]` for that reason.
- **Commit under test vs main head:** origin/main moved on to `db0de41b` while
  this unit ran. The job branch was fast-forwarded to `427c4c87` only, so the
  base matches the summary file.
- **Fail rate looks environmental:** 2634 of 2678 summary tests FAIL (44
  PASS), and the run also printed `hidden-gate: N/A no holdout tests for
  main-427c4c87`. Many failing ids are process checks (owned paths, clippy,
  evidence logs) rather than product behaviour. The defects record the
  summary as given; Lakshmana may want a clean operator rerun before fix units
  U3.16-20 are assigned, and may mark defects `wontfix` or regroup them.
- **No one-line message:** the summary lines are `test id / tags / PASS|FAIL`
  with no message. Each defect's `symptom` names the first failing test and the
  FAIL/PASS counts instead, and says the line carries no message.
- **Tag to requirement mapping:** a summary test maps to a requirement when its
  tag list holds `FR-nn` / `NFR-nn`, or the acceptance id `AT-FR-nn-x` /
  `AT-NFR-nn-x`. Other tags (`contract:...`, `spec:...`, `FR-31..FR-60`) are
  ignored. The AT tags add rows but change no requirement's PASS/FAIL outcome.
  A test id that repeats with the same status for one requirement gets one row.
- **FAIL rows of requirements that PASS:** NFR-8, NFR-10 and NFR-18 each have a
  PASS row and some FAIL rows. Spec requirement 6 says no defect for a
  requirement with a PASS, so their FAIL rows carry `-` in the D-nnn column,
  not a defect id (requirement 4 would otherwise want one).
- **Owners:** `owner_module` and `files` come from the FR / NFR column of
  `03-hld-modules.md` §2. Where several modules list one requirement, all are
  named; `hot_path: yes` when any of them is in `04-lld/03-w3.md` §1 rule 1.
- **Severity rule used:** S1 for gate, money, numbering, locking or idempotency
  requirements (FR-94, FR-99, FR-120, NFR-1, 2, 4, 16, 17, 19, 20, 24, 25),
  S3 for NO-TEST (none in this run), S2 otherwise. Lakshmana may regrade.
