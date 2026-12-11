# U3.22 hidden-gate (FR-124..128)

No `hidden-gate` check ran on PR #771. Head commit when checked: `ed87a46cbebfa25aa1ab2e07b08cb1dd5573ce52` (11-12-2026).

- `.github/workflows/` on this branch has `ci-win-selfhosted.yml`, `ci.yml`, `factory-checks.yml` and `ui-fidelity.yml`. None of them is a `hidden-gate` workflow.
- Every check that GitHub did queue failed without starting. The annotation on `rust (ubuntu-latest)` reads: "The job was not started because recent account payments have failed or your spending limit needs to be increased. Please check the 'Billing & plans' section in your settings"

So there are no hidden-test summary lines (test id, FR id, PASS/FAIL) for FR-124..128 to copy. `toolaah-holdout` was not read.

`gh pr checks 771`:

```text
factory-checks	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48807720873/job/150062507198	
rust (ubuntu-latest)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48807720654/job/150062508114	
rust (windows-latest)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48807720654/job/150062508282	
rust-pg (ubuntu-latest, postgres:16)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48807720654/job/150062508214	
rust-pg-all (ubuntu-latest, postgres:16)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48807720654/job/150062508076	
ui-fidelity	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48807720729/job/150062508082	
```
